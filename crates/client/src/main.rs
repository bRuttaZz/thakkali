// SPDX-License-Identifier: GPL-3.0-or-later
mod audio;
mod config;
mod dsp;
mod listen;
mod session;
mod setup;
mod wake;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "thakkali", version, about = "Thakkali voice companion: client")]
struct Cli {
    /// Config file [default: ~/.config/thakkali/client.toml if it exists, else config/client.toml]
    #[arg(short, long, env = "THAKKALI_CONFIG")]
    config: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the always-on voice loop
    Listen {
        /// Use a mono WAV file as the microphone instead of a device
        #[arg(long)]
        input: Option<PathBuf>,
        /// With --input: record what would be played to this WAV file
        #[arg(long, requires = "input")]
        output: Option<PathBuf>,
        /// With --input: leak the speaker into the mic at this gain (tests echo cancellation)
        #[arg(long, default_value_t = 0.0, requires = "input")]
        echo: f32,
        #[arg(short, long)]
        verbose: bool,
    },
    /// Send a text message and print the reply
    Ask {
        text: Vec<String>,
        /// Also play the spoken reply
        #[arg(short, long)]
        speak: bool,
    },
    /// Print wake word scores for a mono WAV file
    Detect { wav: PathBuf },
    /// List audio devices
    Devices,
    /// Choose a wake word, then write the config, models and plugins (interactive)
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
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Devices => return audio::list(),
        Cmd::Setup { dir, catalog, yes } => return setup::run(dir, catalog, yes),
        Cmd::Dirs => return ::setup::places::list(),
        Cmd::Clean { yes } => return ::setup::places::clean(yes),
        _ => {}
    }
    let cfg = config::Config::load(&cli.config.unwrap_or_else(|| ::setup::places::default_config("client.toml")))?;
    ctrlc::set_handler(|| {
        proto::close_all();
        std::process::exit(130);
    })?;
    let res = run(cli.cmd, &cfg);
    proto::close_all();
    res
}

fn run(cmd: Cmd, cfg: &config::Config) -> Result<()> {
    match cmd {
        Cmd::Listen { input, output, echo, verbose } => {
            let io = match &input {
                Some(i) => audio::simulate(i, output.as_deref(), echo)?,
                None => audio::open(&cfg.audio, true)?,
            };
            listen::run(&cfg, io, verbose)
        }
        Cmd::Ask { text, speak } => {
            let io = speak.then(|| audio::open(&cfg.audio, false)).transpose()?;
            let player = io.as_ref().map(|io| io.player.clone()).unwrap_or_default();
            let rate = io.as_ref().map_or(dsp::RATE, |io| io.play_rate);
            let mut s = session::Session::connect(&cfg, player.clone(), rate)?;
            s.begin(Some(text.join(" ")), speak)?;
            while !s.turn_done {
                s.poll(Duration::from_millis(100))?;
            }
            while !player.is_empty() {
                std::thread::sleep(Duration::from_millis(50));
            }
            std::thread::sleep(Duration::from_millis(300));
            Ok(())
        }
        Cmd::Detect { wav } => {
            let mut r = hound::WavReader::open(wav)?;
            let rate = r.spec().sample_rate;
            let pcm: Vec<i16> = r.samples::<i16>().collect::<Result<_, _>>()?;
            let mut samples = dsp::Resampler::new(rate, dsp::RATE).process(&proto::from_pcm(&pcm));
            samples.extend(vec![0.0; dsp::RATE as usize]);
            let mut w = wake::WakeWord::new(&cfg.wake.melspectrogram, &cfg.wake.embedding, &cfg.wake.model)?;
            let (mut best, mut run, mut longest) = ((0.0f32, 0.0f32), 0u32, 0u32);
            for (i, chunk) in samples.chunks(dsp::FRAME).enumerate() {
                if let Some(sc) = w.push(chunk)? {
                    if sc > best.0 {
                        best = (sc, i as f32 / 100.0);
                    }
                    run = if sc >= cfg.wake.threshold { run + 1 } else { 0 };
                    longest = longest.max(run);
                }
            }
            println!(
                "max score {:.3} at {:.2}s (threshold {}), {} frames in a row over it (patience {})",
                best.0, best.1, cfg.wake.threshold, longest, cfg.wake.patience
            );
            Ok(())
        }
        Cmd::Devices | Cmd::Setup { .. } | Cmd::Dirs | Cmd::Clean { .. } => unreachable!(),
    }
}
