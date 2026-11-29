# SPDX-License-Identifier: GPL-3.0-or-later
"""Download everything training needs into data/. Each part is skipped when already present."""
import argparse
import io
import os
import shutil
import tarfile
from pathlib import Path

import numpy as np
import requests
import soundfile as sf
from huggingface_hub import hf_hub_download, snapshot_download

DATA = Path("data")
HF = "https://huggingface.co"
PSG = "https://github.com/rhasspy/piper-sample-generator"
OWW_FEATURES = f"{HF}/datasets/davidscripka/openwakeword_features/resolve/main"
ACAV_ROWS_PER_HOUR = 5625000 // 2000


def done(path: Path) -> bool:
    if path.exists():
        print(f"present: {path}")
        return True
    print(f"fetching: {path}")
    return False


def download(url: str, dest: Path, headers=None):
    tmp = dest.with_name(dest.name + ".partial")
    tmp.parent.mkdir(parents=True, exist_ok=True)
    with requests.get(url, headers=headers, stream=True, timeout=60) as r:
        r.raise_for_status()
        with open(tmp, "wb") as f:
            shutil.copyfileobj(r.raw, f, length=1 << 20)
    tmp.rename(dest)


def piper_sample_generator():
    dest = DATA / "vendor" / "piper-sample-generator"
    if done(dest):
        return
    tmp = dest.with_name("psg.partial")
    r = requests.get(f"{PSG}/archive/refs/tags/v2.0.0.tar.gz", timeout=60)
    r.raise_for_status()
    with tarfile.open(fileobj=io.BytesIO(r.content)) as t:
        t.extractall(tmp, filter="data")
    model = tmp / "piper-sample-generator-2.0.0" / "models" / "en_US-libritts_r-medium.pt"
    download(f"{PSG}/releases/download/v2.0.0/{model.name}", model)
    (tmp / "piper-sample-generator-2.0.0").rename(dest)
    tmp.rmdir()


def piper_ml_voices():
    for name in ("arjun", "meera"):
        dest = DATA / "models" / "piper" / f"ml_IN-{name}-medium.onnx"
        if done(dest):
            continue
        dest.parent.mkdir(parents=True, exist_ok=True)
        for f in (f"{dest.name}.json", dest.name):
            src = hf_hub_download("rhasspy/piper-voices", f"ml/ml_IN/{name}/medium/{f}",
                                  local_dir=DATA / "downloads" / "piper")
            Path(src).rename(dest.parent / f)


def rirs():
    dest = DATA / "rir"
    if done(dest):
        return
    tmp = DATA / "downloads" / "rir"
    snapshot_download("davidscripka/MIT_environmental_impulse_responses", repo_type="dataset",
                      local_dir=tmp, allow_patterns=["16khz/*.wav"])
    (tmp / "16khz").rename(dest)


def audioset(shards: int):
    """AudioSet clips (speech, music, household noise) as 16 kHz mono background audio."""
    import pyarrow.parquet as pq
    import torch
    import torchaudio
    dest = DATA / "background" / "audioset"
    if done(dest):
        return
    tmp = dest.with_name("audioset.partial")
    tmp.mkdir(parents=True, exist_ok=True)
    for i in range(shards):
        path = hf_hub_download("agkphysics/AudioSet", f"data/bal_train/{i:02d}.parquet",
                               repo_type="dataset", local_dir=DATA / "downloads" / "audioset")
        table = pq.read_table(path, columns=["video_id", "audio"])
        for vid, audio in zip(table["video_id"].to_pylist(), table["audio"].to_pylist()):
            try:
                x, sr = sf.read(io.BytesIO(audio["bytes"]), dtype="float32", always_2d=True)
            except Exception:
                continue
            x = torchaudio.functional.resample(torch.from_numpy(x.mean(1)), sr, 16000).numpy()
            if len(x) >= 16000:
                sf.write(tmp / f"{vid}.wav", x, 16000, subtype="PCM_16")
        os.remove(path)
    tmp.rename(dest)


def acav(hours: int):
    """A slice of the ~2000 h ACAV100M negative features (precomputed by openWakeWord), via a range request."""
    dest = DATA / "features" / f"acav_{hours}h.npy"
    if done(dest):
        return
    url = f"{OWW_FEATURES}/openwakeword_features_ACAV100M_2000_hrs_16bit.npy"
    rows = min(hours * ACAV_ROWS_PER_HOUR, 5625000)
    header = requests.get(url, headers={"Range": "bytes=0-127"}, timeout=60).content
    offset = 10 + int.from_bytes(header[8:10], "little")
    tmp = dest.with_name(dest.name + ".partial")
    tmp.parent.mkdir(parents=True, exist_ok=True)
    with open(tmp, "wb") as f:
        np.lib.format.write_array_header_1_0(
            f, {"descr": "<f2", "fortran_order": False, "shape": (rows, 16, 96)})
        end = offset + rows * 16 * 96 * 2 - 1
        with requests.get(url, headers={"Range": f"bytes={offset}-{end}"}, stream=True, timeout=60) as r:
            r.raise_for_status()
            shutil.copyfileobj(r.raw, f, length=1 << 20)
    np.load(tmp, mmap_mode="r")
    tmp.rename(dest)


def validation():
    dest = DATA / "features" / "validation.npy"
    if not done(dest):
        download(f"{OWW_FEATURES}/validation_set_features.npy", dest)


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--acav-hours", type=int, default=500)
    p.add_argument("--audioset-shards", type=int, default=1)
    p.add_argument("parts", nargs="*", default=["tts", "augment", "features"])
    a = p.parse_args()
    if "tts" in a.parts:
        piper_sample_generator()
        piper_ml_voices()
    if "augment" in a.parts:
        rirs()
        audioset(a.audioset_shards)
    if "features" in a.parts:
        validation()
        acav(a.acav_hours)
    shutil.rmtree(DATA / "downloads", ignore_errors=True)
