// SPDX-License-Identifier: GPL-3.0-or-later
mod config;
mod llm;
mod session;
mod setup;
mod speech;
mod text;

use anyhow::Result;
use clap::{Parser, Subcommand};
use config::Config;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "thakkalid", version, about = "Thakkali voice companion: server")]
struct Cli {
    /// Config file [default: ~/.config/thakkali/server.toml if it exists, else config/server.toml]
    #[arg(short, long, env = "THAKKALI_SERVER_CONFIG")]
    config: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Listen for clients (default)
    Serve,
    /// Choose and download models, then write the config, prompts and plugins (interactive)
    Setup {
        /// Working directory to set up (asked if omitted: the XDG places or a working directory)
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Model registry to use instead of the saved catalog.toml or the built-in one
        #[arg(long)]
        catalog: Option<PathBuf>,
        /// Accept all defaults without asking
        #[arg(short, long)]
        yes: bool,
    },
    /// Show which config each binary loads and every file in thakkali's folders
    Dirs,
    /// Delete ~/.config/thakkali and ~/.local/share/thakkali: configs, plugins, prompts, models, memory
    Clean {
        /// Do not ask first
        #[arg(short, long)]
        yes: bool,
    },
    /// Synthesize phrases to a WAV file, separated by --gap seconds of silence
    Say {
        #[arg(required = true)]
        text: Vec<String>,
        #[arg(short, long, default_value = "say.wav")]
        out: PathBuf,
        #[arg(long, default_value_t = 0.5)]
        gap: f32,
    },
    /// Transcribe a mono WAV file
    Transcribe { wav: PathBuf },
    /// Print the system prompt as the LLM sees it (prompt, prompt_dir, plugin prompts)
    Prompt,
    /// Run a plugin tool directly, or match an utterance against intents with --text
    Tool {
        name: Option<String>,
        #[arg(default_value = "{}")]
        args: String,
        #[arg(long)]
        text: Option<String>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Some(Cmd::Setup { dir, catalog, yes }) => return setup::run(dir, catalog, yes),
        Some(Cmd::Dirs) => return ::setup::places::list(),
        Some(Cmd::Clean { yes }) => return ::setup::places::clean(yes),
        _ => {}
    }
    let cfg = Config::load(&cli.config.unwrap_or_else(|| ::setup::places::default_config("server.toml")))?;
    match cli.cmd.unwrap_or(Cmd::Serve) {
        Cmd::Serve => serve(cfg),
        Cmd::Setup { .. } | Cmd::Dirs | Cmd::Clean { .. } => unreachable!(),
        Cmd::Say { text, out, gap } => {
            let tts = speech::Tts::new(&cfg.tts)?;
            let t = Instant::now();
            let silence = vec![0.0; (gap * tts.rate() as f32) as usize];
            let samples: Vec<f32> = text.iter().flat_map(|p| [tts.synth(p), silence.clone()]).flatten().collect();
            eprintln!("synthesized {:.2}s of audio in {:.2?}", samples.len() as f32 / tts.rate() as f32, t.elapsed());
            let spec = hound::WavSpec { channels: 1, sample_rate: tts.rate(), bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
            let mut w = hound::WavWriter::create(out, spec)?;
            proto::to_pcm(&samples).into_iter().try_for_each(|s| w.write_sample(s))?;
            Ok(w.finalize()?)
        }
        Cmd::Transcribe { wav } => {
            let stt = speech::Stt::new(&cfg.stt)?;
            let mut r = hound::WavReader::open(wav)?;
            let rate = r.spec().sample_rate;
            let pcm: Vec<i16> = r.samples::<i16>().collect::<Result<_, _>>()?;
            let t = Instant::now();
            println!("{}", stt.transcribe(rate, &proto::from_pcm(&pcm)));
            eprintln!("transcribed in {:.2?}", t.elapsed());
            Ok(())
        }
        Cmd::Prompt => {
            let plugins = script::Plugins::load(&cfg.plugins, &cfg.plugin, &cfg.base)?;
            println!("{}", session::system_prompt(&cfg, &plugins)?);
            Ok(())
        }
        Cmd::Tool { name, args, text } => {
            let plugins = script::Plugins::load(&cfg.plugins, &cfg.plugin, &cfg.base)?;
            let names = match (name, &text) {
                (Some(n), _) => vec![n],
                (None, Some(t)) => plugins.intents(t),
                (None, None) => {
                    plugins.specs().iter().for_each(|t| println!("{}: {}", t.name, t.description));
                    return Ok(());
                }
            };
            anyhow::ensure!(!names.is_empty(), "no intent matches");
            // like a turn: matching tools are tried in order until one has something to say
            for name in names {
                let out = plugins.call(&name, &serde_json::from_str(&args)?, text.as_deref())?;
                println!("{name} -> {}", serde_json::to_string_pretty(&out)?);
                if script::speak_of(&out).is_some() {
                    break;
                }
            }
            Ok(())
        }
    }
}

fn serve(cfg: Config) -> Result<()> {
    let t = Instant::now();
    let plugins = script::Plugins::load(&cfg.plugins, &cfg.plugin, &cfg.base)?;
    let muse = cfg.thoughts.as_ref().map(|t| {
        llm::Llm::new(config::Llm { temperature: t.temperature, max_tokens: t.max_tokens, ..cfg.llm.clone() })
    });
    let eng = Arc::new(session::Engines {
        stt: speech::Stt::new(&cfg.stt)?,
        tts: speech::Tts::new(&cfg.tts)?,
        llm: llm::Llm::new(cfg.llm.clone()),
        muse,
        plugins,
        cfg,
    });
    let tools: Vec<_> = eng.plugins.specs().into_iter().map(|t| t.name).collect();
    eprintln!("models loaded in {:.2?}; tools: {}", t.elapsed(), tools.join(", "));
    let listener = TcpListener::bind(&eng.cfg.listen)?;
    ctrlc::set_handler(|| {
        eprintln!("shutting down: closing client connections");
        proto::close_all();
        std::process::exit(0);
    })?;
    eprintln!("listening on {}", eng.cfg.listen);
    if eng.cfg.token.is_empty() {
        eprintln!("warning: no token set ({} or `token`); any client that can reach this port may connect", proto::SECRET_ENV);
    }
    for (id, stream) in listener.incoming().enumerate() {
        let (stream, eng) = (stream?, eng.clone());
        std::thread::spawn(move || {
            if let Err(e) = session::handle(stream, eng, id as u64) {
                eprintln!("session {id}: {e:#}");
            }
        });
    }
    Ok(())
}
