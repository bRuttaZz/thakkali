# SPDX-License-Identifier: GPL-3.0-or-later
"""Features, training and evaluation, built from openWakeWord's own pieces. Single process throughout.

features: clips -> augment (noise, reverb, EQ, pitch) -> openWakeWord features in data/work/
train:    openWakeWord auto_train (3 sequences, rising negative weight) -> out/<name>.onnx
finetune: an existing model, trained further on your recordings with synthetic clips and ACAV replayed,
          compared with that model -> out/<name>.onnx
compare:  models side by side on the fine-tuning sets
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
POSITIVES = 100                   # positive clips per fine-tuning batch, recordings and synthetic together
torch.set_num_threads(4)


def is_test(path: Path) -> bool:
    return int(hashlib.md5(path.name.encode() + path.parent.name.encode()).hexdigest(), 16) % 100 < TEST_FRACTION * 100


def clips(kind):
    """{source: [wav, ...]} for data/clips/<kind>/<source>/."""
    return {d.name: sorted(d.glob("*.wav")) for d in sorted((WORD / "clips" / kind).glob("*")) if d.is_dir()}


def compute(files, out, batch):
    """Augments each of `files` (repeat one to augment it more) and saves their features to `out`, with each
    clip's source in out.txt. Kept when `out` was made from the same files. openWakeWord draws the noise, pitch and
    band-stop once per batch, so a small set needs batch 1 for each clip to get its own."""
    listing = out.with_suffix(".files")
    wanted = f"batch {batch}\n" + "".join(f"{f}\n" for f in sorted(files))
    if out.exists() and (not listing.exists() or listing.read_text() == wanted):
        logging.info(f"present: {out}")
        return
    out.parent.mkdir(parents=True, exist_ok=True)
    logging.info(f"{out.stem}: {len(files)} clips")
    order = list(files)
    random.shuffle(order)
    gen = augment_clips([str(f) for f in order], total_length=CLIP, batch_size=batch,
                        background_clip_paths=[str(p) for p in (DATA / "background").rglob("*.wav")],
                        RIR_paths=[str(p) for p in (DATA / "rir").glob("*.wav")])
    tmp = out.with_name(out.stem + ".partial.npy")
    compute_features_from_generator(gen, n_total=len(order), clip_duration=CLIP,
                                    output_file=str(tmp), device="cpu", ncpu=1)
    out.with_suffix(".txt").write_text("".join(f"{f.parent.name}\n" for f in order))
    listing.write_text(wanted)
    tmp.rename(out)


def features(batch):
    for kind in ("positive", "negative"):
        for split in ("train", "test"):
            files = []
            for source, wavs in clips(kind).items():
                picked = [w for w in wavs if is_test(w) == (split == "test")]
                files += picked * (REPEAT.get(source, 1) if split == "train" else 1)
            if files:
                compute(files, WORK / f"{kind}_{split}.npy", batch)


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


def wakes_per_hour(scores, threshold, patience):
    """False wakes per hour of the validation audio: runs of `patience` windows over the threshold."""
    over = (scores >= threshold).astype(int)
    hit = np.convolve(over, np.ones(patience, int), "valid") == patience
    return np.sum(np.diff(np.r_[0, hit.astype(int)]) == 1) / VALIDATION_HOURS


def acav():
    found = sorted((DATA / "features").glob("acav_*h.npy"))
    if not found:
        raise SystemExit("no data/features/acav_*h.npy: run `make fetch`")
    return str(found[-1])


def stream(files, per_class):
    """Endless training batches mixing `files` ({name: features.npy}) in `per_class` numbers; names that
    start with "positive" are labelled 1."""
    batches = mmap_batch_generator(files, n_per_class=per_class,
                                   label_transform_funcs={k: (lambda y, v=int(k.startswith("positive")): [v] * len(y))
                                                          for k in files})

    class Stream(torch.utils.data.IterableDataset):
        def __iter__(self):
            for x, y in batches:
                yield torch.from_numpy(x.astype(np.float32)), torch.from_numpy(y)
    return torch.utils.data.DataLoader(Stream(), batch_size=None)


def train(name, steps, layer, negative_weight, target_fp):
    pos, neg = np.load(WORK / "positive_test.npy"), np.load(WORK / "negative_test.npy")
    x_val = torch.from_numpy(np.vstack((pos, neg)).astype(np.float32))
    y_val = torch.from_numpy(np.hstack((np.ones(len(pos)), np.zeros(len(neg)))).astype(np.float32))

    files = {"acav": acav(), "negative": str(WORK / "negative_train.npy"), "positive": str(WORK / "positive_train.npy")}
    model = Model(n_classes=1, input_shape=(16, 96), model_type="dnn", layer_dim=layer,
                  seconds_per_example=1280 * 16 / 16000)
    best = model.auto_train(X_train=stream(files, {"acav": 1024, "negative": 50, "positive": 50}),
                            X_val=[(x_val, y_val)], false_positive_val_data=validation_batches(),
                            steps=steps, max_negative_weight=negative_weight, target_fp_per_hour=target_fp)
    OUT.mkdir(exist_ok=True)
    model.export_model(model=best, model_name=name, output_dir=str(OUT))
    logging.info(f"saved {OUT / name}.onnx")


def load(path):
    """openWakeWord's DNN holding the weights of an exported model: the ONNX file keeps PyTorch's names."""
    import onnx
    from onnx import numpy_helper
    weights = {i.name: torch.from_numpy(numpy_helper.to_array(i).copy()) for i in onnx.load(str(path)).graph.initializer}
    if "layer1.weight" not in weights:
        raise SystemExit(f"{path} is not an openWakeWord DNN model")
    model = Model(n_classes=1, input_shape=(16, 96), model_type="dnn", layer_dim=weights["layer1.weight"].shape[0],
                  n_blocks=len({k.split(".")[1] for k in weights if k.startswith("blocks.")}),
                  seconds_per_example=1280 * 16 / 16000)
    names = model.model.state_dict().keys()
    model.model.load_state_dict({k: v for k, v in weights.items() if k in names})
    return model


def predict(net, x, size=8192):
    with torch.no_grad():
        return np.concatenate([net(torch.from_numpy(np.ascontiguousarray(x[i:i + size], dtype=np.float32))).numpy().ravel()
                               for i in range(0, len(x), size)])


def prepare(replay, batch):
    """The feature sets fine-tuning trains on and models are compared on: {name: .npy}. Your recordings (sources
    in REPEAT) and `replay` synthetic clips of each kind, the same sample every time."""
    ft = WORK / "finetune"
    rng = random.Random(0)
    made = {}
    for kind in ("positive", "negative"):
        sources = clips(kind)
        new = [(s, w) for s, ws in sources.items() if s in REPEAT for w in ws]
        old = [w for s, ws in sources.items() if s not in REPEAT for w in ws]
        old = rng.sample(old, min(replay[kind], len(old)))
        for split in ("train", "test"):
            test = split == "test"
            sets = {"new": [w for s, w in new if is_test(w) == test for _ in range(1 if test else REPEAT[s])],
                    "old": [w for w in old if is_test(w) == test]}
            for age, files in sets.items():
                if files:
                    out = ft / f"{kind}_{age}_{split}.npy"
                    compute(files, out, 1 if test else batch)   # test sets are small: one noise draw per clip
                    made[f"{kind}_{age}_{split}"] = out
    if "positive_new_train" in made and "positive_new_test" not in made:   # too few takes for a held-out one
        made["positive_new_seen"] = ft / "positive_new_seen.npy"
        compute([w for s, ws in clips("positive").items() if s in REPEAT for w in ws], made["positive_new_seen"], 1)
    if "positive_new_train" not in made:
        raise SystemExit(f"no recordings in {WORD}/clips/positive/real or external: record them (make record, or "
                         "make split FILE=…), check them, move the good ones to inbox/positive/, then make import")
    return made


def report(models, made, threshold):
    """Prints `models` ({label: .onnx}) side by side on the sets from prepare()."""
    nets = {k: load(p).model.eval() for k, p in models.items()}
    w = max(9, *(len(k) + 2 for k in models))
    print(f"\nthreshold {threshold}:")
    print(f"  {'':40s}" + "".join(f"{k:>{w}s}" for k in models))
    for key, label in (("positive_new_test", "recall, your recordings (held out)"),
                       ("positive_new_seen", "recall, your recordings (all, trained)"),
                       ("positive_old_test", "recall, synthetic voices"),
                       ("negative_new_test", "false accepts, your negatives"),
                       ("negative_old_test", "false accepts, synthetic near misses")):
        if key in made:
            x = np.load(made[key])
            print(f"  {label:40s}" + "".join(f"{np.mean(predict(n, x) >= threshold):{w}.1%}" for n in nets.values())
                  + f"   ({len(x)} clips)")
    if "positive_new_seen" in made:
        print("  (none of your takes fell in the held-out 10%, so that recall includes the training takes; record more)")
    val = {k: np.concatenate([n(x).detach().numpy().ravel() for x, _ in validation_batches()]) for k, n in nets.items()}
    for patience in (1, 2, 3):
        print(f"  {f'false wakes/h, patience {patience}':40s}"
              + "".join(f"{wakes_per_hour(v, threshold, patience):{w}.2f}" for v in val.values()))

    # the scores above are for noisy, reverberant copies; the client also has to wake on the takes as recorded
    takes = [t for s, ts in clips("positive").items() if s in REPEAT for t in ts] + sorted((WORD / "test").glob("*.wav"))
    best = {k: streaming_max(p, takes) for k, p in models.items()}
    print(f"  {'takes as recorded, woke (client-style)':40s}" + "".join(f"{np.mean(b >= threshold):{w}.1%}" for b in best.values())
          + f"   ({len(takes)} files)")
    for i, t in enumerate(takes):
        scores = [b[i] for b in best.values()]
        if len({sc >= threshold for sc in scores}) > 1:   # woke for some models but not others
            print(f"    {t.name}: " + " | ".join(f"{sc:.3f}" for sc in scores))


def finetune(name, base, steps, lr, negative_weight, replay, synth_share, threshold, batch):
    """Trains `base` further on your recordings, replaying synthetic clips and the ACAV negatives so it keeps what
    it knew; synthetic positives fill `synth_share` of each batch's positives. Then compares it with `base`."""
    made = prepare(replay, batch)
    files = {"acav": acav()} | {k[:-len("_train")]: str(v) for k, v in made.items() if k.endswith("_train")}
    synthetic = round(POSITIVES * synth_share) if "positive_old" in files else 0
    if not synthetic:
        files.pop("positive_old", None)
    per_class = {k: 1024 if k == "acav" else 50 for k in files} | {"positive_new": POSITIVES - synthetic}
    if synthetic:
        per_class["positive_old"] = synthetic
    logging.info("training on: " + ", ".join(f"{k} ×{n}" for k, n in per_class.items()))
    model = load(base)
    model.train_model(X=stream(files, per_class), max_steps=steps, warmup_steps=max(1, steps // 10),
                      hold_steps=steps // 3, negative_weight_schedule=[negative_weight], val_steps=[], lr=lr)
    OUT.mkdir(exist_ok=True)
    model.export_model(model=model.model.eval(), model_name=name, output_dir=str(OUT))
    report({"base": base, "tuned": OUT / f"{name}.onnx"}, made, threshold)
    print(f"\nsaved {OUT / name}.onnx; `make install` only if it is better for you")


def compare(base, models, replay, threshold, batch):
    """`base` and `models` side by side on the fine-tuning sets, without training anything."""
    report({"base": base} | {m.stem: m for m in models}, prepare(replay, batch), threshold)


def streaming_max(model, wavs):
    """Each file's highest score, streamed through openWakeWord's own pipeline as the client runs it."""
    from openwakeword.model import Model as Detector
    detector = Detector(wakeword_models=[str(model)], inference_framework="onnx")
    scores = []
    for w in wavs:
        detector.reset()
        scores.append(max(f[Path(model).stem] for f in detector.predict_clip(str(w))))
    return np.array(scores)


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

    v = np.concatenate([scores(x.numpy()) for x, _ in validation_batches()])
    print(f"validation speech/music/noise ({VALIDATION_HOURS} h), false wakes per hour:")
    for k in (1, 2, 3):
        print(f"  patience {k}: {wakes_per_hour(v, threshold, k):.2f}")

    wavs = sorted((WORD / "test").glob("*.wav"))
    if wavs:
        detector = Detector(wakeword_models=[str(OUT / f"{name}.onnx")], inference_framework="onnx")
        print("data/test/*.wav, max score (streaming, as the client runs it):")
        for w in wavs:
            detector.reset()
            print(f"  {max(f[name] for f in detector.predict_clip(str(w))):.3f}  {w.name}")


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("step", choices=["features", "train", "finetune", "compare", "test"])
    p.add_argument("--name", default="hey_thakkali")
    p.add_argument("--steps", type=int, default=50000)
    p.add_argument("--layer", type=int, default=32)
    p.add_argument("--negative-weight", type=int, default=1500)
    p.add_argument("--target-fp", type=float, default=0.2)
    p.add_argument("--threshold", type=float, default=0.5)
    p.add_argument("--batch", type=int, default=64)
    p.add_argument("--base", type=Path, help="finetune: the model to start from; compare: the first column")
    p.add_argument("--models", type=Path, nargs="*", default=[], help="compare: models to put next to --base")
    p.add_argument("--lr", type=float, default=1e-5, help="finetune: peak learning rate")
    p.add_argument("--replay-pos", type=int, default=1000, help="finetune: synthetic positives to replay (voices)")
    p.add_argument("--replay-neg", type=int, default=2000, help="finetune: synthetic negatives to replay")
    p.add_argument("--synth-share", type=float, default=0.2, help="finetune: share of each batch's positives that are synthetic")
    a = p.parse_args()
    if a.step == "features":
        features(a.batch)
    elif a.step == "train":
        train(a.name, a.steps, a.layer, a.negative_weight, a.target_fp)
    elif a.step == "finetune":
        finetune(a.name, a.base, a.steps, a.lr, a.negative_weight, {"positive": a.replay_pos, "negative": a.replay_neg},
                 a.synth_share, a.threshold, a.batch)
    elif a.step == "compare":
        compare(a.base, a.models, {"positive": a.replay_pos, "negative": a.replay_neg}, a.threshold, a.batch)
    else:
        test(a.name, a.threshold)
