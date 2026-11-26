// SPDX-License-Identifier: GPL-3.0-or-later
//! A WebSocket as a pair of channels, driven by one I/O thread per connection.
//!
//! The thread alternates between flushing queued outgoing frames and reading with a short
//! timeout, which gives full duplex over a blocking socket without an async runtime.
//! The `rx` channel disconnects when the connection closes. [`close_all`] performs the
//! closing handshake on every open link, e.g. before the process exits.

use crate::{Frame, MAX_MESSAGE};
use std::io::{self, ErrorKind};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, Message, WebSocket};

const POLL: Duration = Duration::from_millis(5);
const CLOSE_WAIT: Duration = Duration::from_secs(1);

static CLOSING: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicUsize = AtomicUsize::new(0);

pub struct Link {
    pub tx: Sender<Frame>,
    pub rx: Receiver<Frame>,
}

/// Starts the closing handshake on every open link and waits (bounded) until all are closed.
pub fn close_all() {
    CLOSING.store(true, Ordering::Relaxed);
    let deadline = Instant::now() + CLOSE_WAIT + POLL * 4;
    while OPEN.load(Ordering::Relaxed) > 0 && Instant::now() < deadline {
        std::thread::sleep(POLL);
    }
}

fn config() -> Option<WebSocketConfig> {
    Some(WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)))
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

/// Server side: completes the WebSocket handshake on an accepted TCP stream.
pub fn accept(stream: TcpStream) -> io::Result<Link> {
    stream.set_nodelay(true)?;
    let ws = tungstenite::accept_with_config(stream, config()).map_err(other)?;
    Ok(spawn(ws))
}

/// Client side: `url` is `ws://host[:port][/path]`; a bare `host[:port]` is accepted too.
pub fn connect(url: &str) -> io::Result<Link> {
    let url = if url.contains("://") { url.to_string() } else { format!("ws://{url}") };
    let rest = url.strip_prefix("ws://").ok_or_else(|| other(format!("only ws:// is supported: {url}")))?;
    let host = rest.split('/').next().unwrap_or(rest);
    let addr = if host.contains(':') { host.to_string() } else { format!("{host}:{}", crate::DEFAULT_PORT) };
    let stream = TcpStream::connect(&addr)?;
    stream.set_nodelay(true)?;
    let (ws, _) = tungstenite::client::client_with_config(url.as_str(), stream, config()).map_err(other)?;
    Ok(spawn(ws))
}

fn spawn(ws: WebSocket<TcpStream>) -> Link {
    let (out_tx, out_rx) = mpsc::channel();
    let (in_tx, in_rx) = mpsc::channel();
    OPEN.fetch_add(1, Ordering::Relaxed);
    std::thread::spawn(move || {
        match pump(ws, out_rx, in_tx) {
            Ok(()) | Err(Error::ConnectionClosed | Error::AlreadyClosed) => {}
            Err(e) if peer_vanished(&e) => {}
            Err(e) => eprintln!("websocket: {e}"),
        }
        OPEN.fetch_sub(1, Ordering::Relaxed);
    });
    Link { tx: out_tx, rx: in_rx }
}

/// The peer went away without a closing handshake (killed, crashed, network lost).
/// That ends the link like a normal close; callers see `rx` disconnect.
fn peer_vanished(e: &Error) -> bool {
    match e {
        Error::Protocol(tungstenite::error::ProtocolError::ResetWithoutClosingHandshake) => true,
        Error::Io(e) => matches!(e.kind(), ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof),
        _ => false,
    }
}

fn timed_out(e: &Error) -> bool {
    matches!(e, Error::Io(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
}

fn pump(mut ws: WebSocket<TcpStream>, out: Receiver<Frame>, inc: Sender<Frame>) -> tungstenite::Result<()> {
    ws.get_ref().set_read_timeout(Some(POLL))?;
    loop {
        if CLOSING.load(Ordering::Relaxed) {
            return close(ws);
        }
        loop {
            match out.try_recv() {
                Ok(f) => ws.send(encode(f))?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return close(ws),
            }
        }
        let frame = match ws.read() {
            Ok(Message::Text(t)) => match serde_json::from_str(&t) {
                Ok(m) => Frame::Msg(m),
                Err(e) => {
                    eprintln!("websocket: bad message: {e}");
                    continue;
                }
            },
            Ok(Message::Binary(b)) => Frame::Audio(b.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]])).collect()),
            Ok(_) => continue,
            Err(e) if timed_out(&e) => continue,
            Err(e) => return Err(e),
        };
        if inc.send(frame).is_err() {
            return close(ws);
        }
    }
}

/// Sends Close and waits briefly for the peer's Close reply, as the protocol requires.
fn close(mut ws: WebSocket<TcpStream>) -> tungstenite::Result<()> {
    ws.close(None)?;
    let deadline = Instant::now() + CLOSE_WAIT;
    while Instant::now() < deadline {
        match ws.read() {
            Ok(_) => {}
            Err(e) if timed_out(&e) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn encode(f: Frame) -> Message {
    match f {
        Frame::Msg(m) => Message::text(serde_json::to_string(&m).expect("message serializes")),
        Frame::Audio(pcm) => Message::binary(pcm.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>()),
    }
}
