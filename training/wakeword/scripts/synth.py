# SPDX-License-Identifier: GPL-3.0-or-later
"""Synthetic positive and near-miss negative clips from several TTS voices.

Clips go to data/clips/<positive|negative>/<source>/NNNNNN.wav (16 kHz mono), with an index.tsv
recording the phrase and settings of each. Runs resume: existing clips count towards the target.
"""
import argparse
import json
import logging
import os
import random
import sys
from pathlib import Path

import numpy as np
import soundfile as sf
import torch
import torchaudio
import webrtcvad

PSG = Path("data/vendor/piper-sample-generator")
sys.path.insert(0, str(PSG))
import generate_samples as psg  # noqa: E402

logging.getLogger().setLevel(logging.WARNING)
torch.set_num_threads(4)
CLIPS = Path(os.environ.get("WORD_DIR", "data")) / "clips"
PHRASES = Path(os.environ.get("PHRASES", "phrases"))
SR = 16000
MAX_POSITIVE = 1.9


def phrases(name):
    lines = (line.strip() for line in open(PHRASES / name, encoding="utf-8"))
    return [line for line in lines if line and not line.startswith("#")]


def trim(pcm, frame=480, margin=3):
    """Cuts leading and trailing non-speech, keeping pauses inside the phrase."""
    vad = webrtcvad.Vad(1)
    speech = [i for i in range(0, len(pcm) - frame, frame) if vad.is_speech(pcm[i:i + frame].tobytes(), SR)]
    if not speech:
        return pcm[:0]
    return pcm[max(0, speech[0] - margin * frame):speech[-1] + (margin + 1) * frame]


def ipa(line):
    return line[1:-1] if len(line) > 2 and line[0] == line[-1] == "/" else None


class Sink:
    def __init__(self, kind, source):
        self.kind, self.dir = kind, CLIPS / kind / source
        self.dir.mkdir(parents=True, exist_ok=True)
        wavs = list(self.dir.glob("*.wav"))
        self.count = len(wavs)
        # new names continue after the highest numbered clip, so renamed or curated clips are never overwritten
        self.next = max((int(w.stem) for w in wavs if w.stem.isdigit()), default=-1) + 1
        self.index = open(self.dir / "index.tsv", "a", encoding="utf-8")

    def save(self, audio, phrase, settings):
        """audio: float array at 16 kHz. Trims silence; drops clips under 0.3 s, and positives that
        would not fit the 2 s training window."""
        pcm = trim(psg.audio_float_to_int16(np.asarray(audio, dtype=np.float32)))
        if len(pcm) < 0.3 * SR or (self.kind == "positive" and len(pcm) > MAX_POSITIVE * SR):
            return
        name = f"{self.next:06d}.wav"
        sf.write(self.dir / name, pcm, SR, subtype="PCM_16")
        self.index.write(f"{name}\t{phrase}\t{settings}\n")
        self.count += 1
        self.next += 1


def warp(audio, sr):
    """Resample to a slightly wrong rate: shifts pitch and tempo together, like a smaller or larger voice."""
    rate = round(SR * random.uniform(0.88, 1.14), -2)  # a round rate keeps the resampling kernel small
    x = torchaudio.functional.resample(torch.as_tensor(audio, dtype=torch.float32), sr, rate)
    return x.numpy(), rate / SR


def english(targets, batch):
    model = torch.load(PSG / "models" / "en_US-libritts_r-medium.pt")
    model.eval()
    config = json.load(open(PSG / "models" / "en_US-libritts_r-medium.pt.json"))
    id_map, speakers = config["phoneme_id_map"], config["num_speakers"]

    def ids(line):
        if (p := ipa(line)) is None:
            return psg.get_phonemes("en-us", config, line, False)
        out = list(id_map["^"])
        for ph in p:
            if ph in id_map:
                out += id_map[ph] + id_map["_"]
        return out + id_map["$"]

    resample = torchaudio.transforms.Resample(config["audio"]["sample_rate"], SR)
    for kind, n, file in targets:
        lines, sink = phrases(file), Sink(kind, "piper_en")
        while sink.count < n:
            texts = [random.choice(lines)] * batch     # one phrase per batch: no padding junk on short ones
            seqs = [ids(t) for t in texts]
            width = max(map(len, seqs))
            seqs = [s + [1] * (width - len(s)) for s in seqs]
            s1 = torch.randint(0, speakers, (batch,))
            s2 = torch.randint(0, speakers, (batch,))
            mix, length = random.random(), random.uniform(0.8, 1.3)
            noise, noise_w = random.uniform(0.4, 0.8), random.uniform(0.5, 0.9)   # around Piper's defaults: clearer
            with torch.no_grad():
                audio = psg.generate_audio(model, s1, s2, seqs, mix, noise, noise_w, length, None)
                audio = resample(audio.squeeze(1)).numpy()
            for t, a, x, y in zip(texts, audio, s1.tolist(), s2.tolist()):
                sink.save(a, t, f"spk={x}/{y} mix={mix:.2f} len={length:.2f} noise={noise:.2f}/{noise_w:.2f}")
            if sink.count // batch % 50 == 0:
                print(f"{kind} piper_en {sink.count}/{n}", flush=True)
        print(f"{kind} piper_en {sink.count}/{n}", flush=True)


def run(source, targets, synth):
    """One clip at a time, in this process (the TTS models are loaded once)."""
    for kind, n, file in targets:
        lines, sink = phrases(file), Sink(kind, source)
        while sink.count < n:
            line = random.choice(lines)
            audio, settings = synth(line)
            sink.save(audio, line, settings)
            if sink.count % 100 == 0:
                print(f"{kind} {source} {sink.count}/{n}", flush=True)
        print(f"{kind} {source} {sink.count}/{n}", flush=True)


def init_piper():
    from piper.voice import PiperVoice
    global VOICES
    VOICES = {v.stem.split("-")[1]: PiperVoice.load(str(v), config_path=f"{v}.json")
              for v in sorted(Path("data/models/piper").glob("ml_IN-*.onnx"))}


def synth_piper(line):
    name = random.choice(sorted(VOICES))
    voice = VOICES[name]
    p = ipa(line)
    phonemes = list(p) if p else [ph for sentence in voice.phonemize(line) for ph in sentence]
    length, noise, noise_w = random.uniform(0.8, 1.2), random.uniform(0.4, 0.8), random.uniform(0.5, 0.9)
    raw = voice.synthesize_ids_to_raw(voice.phonemes_to_ids(phonemes), length_scale=length,
                                      noise_scale=noise, noise_w=noise_w)
    audio, f = warp(np.frombuffer(raw, dtype=np.int16) / 32768.0, voice.config.sample_rate)
    return audio, f"voice={name} len={length:.2f} noise={noise:.2f}/{noise_w:.2f} warp={f:.2f}"


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("source", choices=["en", "ml"])
    p.add_argument("--pos", type=int, default=1000)
    p.add_argument("--neg", type=int, default=1000)
    p.add_argument("--batch", type=int, default=16)
    a = p.parse_args()
    lang = "en" if a.source == "en" else "ml"
    targets = [("positive", a.pos, f"positive_{lang}.txt"), ("negative", a.neg, f"negative_{lang}.txt")]
    if a.source == "en":
        english(targets, a.batch)
    elif a.source == "ml":
        init_piper()
        run("piper_ml", targets, synth_piper)
