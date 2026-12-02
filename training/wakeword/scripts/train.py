# SPDX-License-Identifier: GPL-3.0-or-later
"""Features, training and evaluation, built from openWakeWord's own pieces. Single process throughout.

features: clips -> augment (noise, reverb, EQ, pitch) -> openWakeWord features in data/work/
train:    openWakeWord auto_train (3 sequences, rising negative weight) -> out/<name>.onnx
test:     recall / false accepts per source, false wakes per hour by patience, scores for data/test/*.wav
"""
import argparse
import hashlib
import logging
import os
import random
from pathlib import Path

import numpy as np
import torch
from openwakeword.data import augment_clips, mmap_batch_generator
from openwakeword.train import Model
from openwakeword.utils import compute_features_from_generator

logging.basicConfig(level=logging.INFO, format="%(message)s")
DATA, OUT = Path("data"), Path("out")
WORD = Path(os.environ.get("WORD_DIR", "data"))   # this wake word's clips, features and test files
WORK = WORD / "work"
CLIP = 32000                      # 2 s windows -> 16 feature frames, the input the client expects
VALIDATION_HOURS = 11.3           # length of openWakeWord's validation_set_features.npy
REPEAT = {"real": 20, "external": 5}   # recordings are few and precious: augment them many times
TEST_FRACTION = 0.1
torch.set_num_threads(4)


def is_test(path: Path) -> bool:
    return int(hashlib.md5(path.name.encode() + path.parent.name.encode()).hexdigest(), 16) % 100 < TEST_FRACTION * 100


def clips(kind):
    """{source: [wav, ...]} for data/clips/<kind>/<source>/."""
    return {d.name: sorted(d.glob("*.wav")) for d in sorted((WORD / "clips" / kind).glob("*")) if d.is_dir()}


def features(batch):
    WORK.mkdir(parents=True, exist_ok=True)
    rirs = [str(p) for p in (DATA / "rir").glob("*.wav")]
    background = [str(p) for p in (DATA / "background").rglob("*.wav")]
    for kind in ("positive", "negative"):
        for split in ("train", "test"):
            out = WORK / f"{kind}_{split}.npy"
            if out.exists():
                logging.info(f"present: {out}")
                continue
            files = []
            for source, wavs in clips(kind).items():
                picked = [w for w in wavs if is_test(w) == (split == "test")]
                files += picked * (REPEAT.get(source, 1) if split == "train" else 1)
            if not files:
                continue
            random.shuffle(files)
            logging.info(f"{kind} {split}: {len(files)} clips")
            gen = augment_clips([str(f) for f in files], total_length=CLIP, batch_size=batch,
                                background_clip_paths=background, RIR_paths=rirs)
            tmp = WORK / f"{kind}_{split}.partial.npy"
            compute_features_from_generator(gen, n_total=len(files), clip_duration=CLIP,
                                            output_file=str(tmp), device="cpu", ncpu=1)
            (WORK / f"{kind}_{split}.txt").write_text("".join(f"{f.parent.name}\n" for f in files))
            tmp.rename(out)


def validation_batches(size=8192):
    """False-accept data as 16-frame windows (stride 80 ms), viewed in place rather than copied."""
    x = np.load(DATA / "features" / "validation.npy", mmap_mode="r")
    windows = np.lib.stride_tricks.sliding_window_view(x, 16, axis=0).transpose(0, 2, 1)

    class Batches:
        def __iter__(self):
            for i in range(0, len(windows), size):
                chunk = torch.from_numpy(np.ascontiguousarray(windows[i:i + size], dtype=np.float32))
                yield chunk, torch.zeros(len(chunk))
    return Batches()


def acav():
    found = sorted((DATA / "features").glob("acav_*h.npy"))
    if not found:
        raise SystemExit("no data/features/acav_*h.npy: run `make fetch`")
    return str(found[-1])


def train(name, steps, layer, negative_weight, target_fp):
    pos, neg = np.load(WORK / "positive_test.npy"), np.load(WORK / "negative_test.npy")
    x_val = torch.from_numpy(np.vstack((pos, neg)).astype(np.float32))
    y_val = torch.from_numpy(np.hstack((np.ones(len(pos)), np.zeros(len(neg)))).astype(np.float32))

    files = {"acav": acav(), "negative": str(WORK / "negative_train.npy"), "positive": str(WORK / "positive_train.npy")}
    batches = mmap_batch_generator(files, n_per_class={"acav": 1024, "negative": 50, "positive": 50},
                                   label_transform_funcs={k: (lambda y, v=int(k == "positive"): [v] * len(y))
                                                          for k in files})

    class Stream(torch.utils.data.IterableDataset):
        def __iter__(self):
            for x, y in batches:
                yield torch.from_numpy(x.astype(np.float32)), torch.from_numpy(y)

    model = Model(n_classes=1, input_shape=(16, 96), model_type="dnn", layer_dim=layer,
                  seconds_per_example=1280 * 16 / 16000)
    best = model.auto_train(X_train=torch.utils.data.DataLoader(Stream(), batch_size=None),
                            X_val=[(x_val, y_val)], false_positive_val_data=validation_batches(),
                            steps=steps, max_negative_weight=negative_weight, target_fp_per_hour=target_fp)
    OUT.mkdir(exist_ok=True)
    model.export_model(model=best, model_name=name, output_dir=str(OUT))
    logging.info(f"saved {OUT / name}.onnx")


def test(name, threshold):
    import onnxruntime as ort
    from openwakeword.model import Model as Detector
    session = ort.InferenceSession(str(OUT / f"{name}.onnx"), providers=["CPUExecutionProvider"])
    inp = session.get_inputs()[0].name

    def scores(x):  # the exported model takes one window at a time, as the client runs it
        return np.array([session.run(None, {inp: w[None].astype(np.float32)})[0].item() for w in x])

    for kind, wanted in (("positive", "recall"), ("negative", "false accepts")):
        s = scores(np.load(WORK / f"{kind}_test.npy"))
        sources = np.array((WORK / f"{kind}_test.txt").read_text().split())[:len(s)]
        hit = s >= threshold
        print(f"{kind} test, {wanted}: {hit.mean():.1%} of {len(s)}")
        for src in sorted(set(sources)):
            m = sources == src
            print(f"  {src:10s} {hit[m].mean():6.1%} of {m.sum()}")

    v = np.concatenate([scores(x.numpy()) for x, _ in validation_batches()]) >= threshold
    print(f"validation speech/music/noise ({VALIDATION_HOURS} h), false wakes per hour:")
    for k in (1, 2, 3):
        hit = np.convolve(v.astype(int), np.ones(k, int), "valid") == k
        print(f"  patience {k}: {np.sum(np.diff(np.r_[0, hit.astype(int)]) == 1) / VALIDATION_HOURS:.2f}")

    wavs = sorted((WORD / "test").glob("*.wav"))
    if wavs:
        detector = Detector(wakeword_models=[str(OUT / f"{name}.onnx")], inference_framework="onnx")
        print("data/test/*.wav, max score (streaming, as the client runs it):")
        for w in wavs:
            detector.reset()
            print(f"  {max(f[name] for f in detector.predict_clip(str(w))):.3f}  {w.name}")


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("step", choices=["features", "train", "test"])
    p.add_argument("--name", default="hey_thakkali")
    p.add_argument("--steps", type=int, default=50000)
    p.add_argument("--layer", type=int, default=32)
    p.add_argument("--negative-weight", type=int, default=1500)
    p.add_argument("--target-fp", type=float, default=0.2)
    p.add_argument("--threshold", type=float, default=0.5)
    p.add_argument("--batch", type=int, default=64)
    a = p.parse_args()
    if a.step == "features":
        features(a.batch)
    elif a.step == "train":
        train(a.name, a.steps, a.layer, a.negative_weight, a.target_fp)
    else:
        test(a.name, a.threshold)
