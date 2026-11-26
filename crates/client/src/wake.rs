// SPDX-License-Identifier: GPL-3.0-or-later
//! openWakeWord inference (melspectrogram → speech embedding → wake word classifier) with tract.

use anyhow::Result;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use tract_onnx::prelude::*;

const CHUNK: usize = 1280;
const OVERLAP: usize = 480;
const MELS: usize = 32;
const MEL_WINDOW: usize = 76;
const FEATURES: usize = 96;
const FEATURE_WINDOW: usize = 16;

type Plan = Arc<TypedRunnableModel>;

pub struct WakeWord {
    mel: Plan,
    emb: Plan,
    clf: Plan,
    audio: Vec<f32>,
    mels: VecDeque<f32>,
    feats: VecDeque<f32>,
}

fn load(path: &Path, shape: &[usize]) -> Result<Plan> {
    Ok(tract_onnx::onnx()
        .model_for_path(path)?
        .with_input_fact(0, f32::fact(shape).into())?
        .into_optimized()?
        .into_runnable()?)
}

fn run(plan: &Plan, shape: &[usize], data: &[f32]) -> Result<Vec<f32>> {
    let input = Tensor::from_shape(shape, data)?;
    let out = plan.run(tvec!(input.into()))?;
    Ok(out[0].to_plain_array_view::<f32>()?.iter().copied().collect())
}

impl WakeWord {
    /// Buffers start pre-filled (as upstream openWakeWord does) so scores begin with the first chunk.
    pub fn new(melspectrogram: &Path, embedding: &Path, model: &Path) -> Result<Self> {
        let emb = load(embedding, &[1, MEL_WINDOW, MELS, 1])?;
        let mels = vec![1.0; MEL_WINDOW * MELS];
        let first = run(&emb, &[1, MEL_WINDOW, MELS, 1], &mels)?;
        Ok(Self {
            mel: load(melspectrogram, &[1, CHUNK + OVERLAP])?,
            emb,
            clf: load(model, &[1, FEATURE_WINDOW, FEATURES])?,
            audio: vec![0.0; OVERLAP],
            mels: mels.into(),
            feats: first.repeat(FEATURE_WINDOW).into(),
        })
    }

    /// Feeds 16 kHz samples in [-1, 1]; returns a score every 80 ms once warmed up.
    pub fn push(&mut self, samples: &[f32]) -> Result<Option<f32>> {
        self.audio.extend(samples.iter().map(|s| s * 32_768.0));
        let mut score = None;
        while self.audio.len() >= OVERLAP + CHUNK {
            let mel = run(&self.mel, &[1, CHUNK + OVERLAP], &self.audio[..OVERLAP + CHUNK])?;
            self.audio.drain(..CHUNK);
            self.mels.extend(mel.iter().map(|m| m / 10.0 + 2.0));
            let excess = self.mels.len().saturating_sub(MEL_WINDOW * MELS);
            self.mels.drain(..excess);
            if self.mels.len() < MEL_WINDOW * MELS {
                continue;
            }
            let emb = run(&self.emb, &[1, MEL_WINDOW, MELS, 1], self.mels.make_contiguous())?;
            self.feats.extend(emb);
            let excess = self.feats.len().saturating_sub(FEATURE_WINDOW * FEATURES);
            self.feats.drain(..excess);
            if self.feats.len() == FEATURE_WINDOW * FEATURES {
                score = Some(run(&self.clf, &[1, FEATURE_WINDOW, FEATURES], self.feats.make_contiguous())?[0]);
            }
        }
        Ok(score)
    }
}

