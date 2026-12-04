// SPDX-License-Identifier: GPL-3.0-or-later
//! STT and TTS via sherpa-onnx, on the CPU.

use crate::config;
use anyhow::{Result, anyhow};
use sherpa_onnx::{
    GenerationConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineTts, OfflineTtsConfig,
};
use std::path::Path;
use std::sync::Mutex;

fn s(p: &Path) -> Option<String> {
    Some(p.to_string_lossy().into_owned())
}

/// The espeak-ng voice from a Piper model's `<model>.onnx.json`, defaulting to US English.
fn espeak_voice(model: &Path) -> String {
    let json = std::fs::read_to_string(format!("{}.json", model.display())).unwrap_or_default();
    serde_json::from_str::<serde_json::Value>(&json)
        .ok()
        .and_then(|v| v["espeak"]["voice"].as_str().map(String::from))
        .unwrap_or_else(|| "en-us".into())
}

pub struct Stt(OfflineRecognizer);

impl Stt {
    pub fn new(c: &config::Stt) -> Result<Self> {
        let mut cfg = OfflineRecognizerConfig::default();
        let m = &mut cfg.model_config;
        m.transducer.encoder = s(&c.encoder);
        m.transducer.decoder = s(&c.decoder);
        m.transducer.joiner = s(&c.joiner);
        m.tokens = s(&c.tokens);
        m.model_type = Some(c.model_type.clone());
        m.num_threads = c.threads;
        cfg.decoding_method = Some("greedy_search".into());
        OfflineRecognizer::create(&cfg).map(Self).ok_or_else(|| anyhow!("failed to load STT model"))
    }

    pub fn transcribe(&self, rate: u32, samples: &[f32]) -> String {
        if samples.len() < rate as usize / 4 {
            return String::new();
        }
        let stream = self.0.create_stream();
        stream.accept_waveform(rate as i32, samples);
        self.0.decode(&stream);
        stream.get_result().map(|r| r.text.trim().to_string()).unwrap_or_default()
    }
}

/// Piper (VITS) voice; text is phonemized with espeak-ng via piper-phonemize.
pub struct Tts {
    tts: OfflineTts,
    gen_cfg: GenerationConfig,
    voice: String,
    espeak: Mutex<()>,
}

impl Tts {
    pub fn new(c: &config::Tts) -> Result<Self> {
        let mut cfg = OfflineTtsConfig::default();
        let m = &mut cfg.model;
        m.vits.model = s(&c.model);
        m.vits.tokens = s(&c.tokens);
        m.num_threads = c.threads;
        let tts = OfflineTts::create(&cfg).ok_or_else(|| anyhow!("failed to load TTS model"))?;
        let gen_cfg = GenerationConfig { speed: c.speed, sid: c.speaker, ..Default::default() };
        let voice = if c.voice.is_empty() { espeak_voice(&c.model) } else { c.voice.clone() };
        Ok(Self { tts, gen_cfg, voice, espeak: Mutex::new(()) })
    }

    pub fn rate(&self) -> u32 {
        self.tts.sample_rate() as u32
    }

    /// The spoken text, or nothing (logged) when espeak or the voice gives no audio for it.
    pub fn synth(&self, text: &str) -> Vec<f32> {
        let phonemes = {
            let _espeak = self.espeak.lock().unwrap();
            piper_phonemize::phonemize(text, &self.voice)
                .map(|p| (0..p.num_sentences()).filter_map(|i| p.get_phonemes(i)).filter(|s| !s.is_empty()).collect::<Vec<_>>())
                .unwrap_or_default()
        };
        let samples = (!phonemes.is_empty())
            .then(|| GenerationConfig { phoneme_codepoints: Some(phonemes), ..self.gen_cfg.clone() })
            .and_then(|cfg| self.tts.generate_with_config("", &cfg, None::<fn(&[f32], f32) -> bool>))
            .map(|a| a.samples().to_vec())
            .unwrap_or_default();
        if samples.is_empty() {
            eprintln!("tts: no audio for {text:?}");
        }
        samples
    }
}
