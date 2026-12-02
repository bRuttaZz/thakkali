# SPDX-License-Identifier: GPL-3.0-or-later
"""import: audio in data/inbox/<positive|negative>/ (any format ffmpeg reads: your recordings, Audacity
           exports, AI-generated files) -> one 16 kHz clip per take in data/clips/<kind>/<source>/.
           A file already short enough is kept whole; a longer one is cut into takes at pauses of 300 ms
           or more (0.5 s for the wake word). Processed files move to data/inbox/done/.
split:  split <file> <kind> <name> [prefix]: the same cutting for one long recording, into
        data/unchecked/<kind>/ so you can listen first.
prune:  moves clips that are silent or steady noise (hiss, hum) to data/rejected/<kind>/<source>/
        (move them back to restore them).
stats:  clips per kind and source."""
import os
import shutil
import subprocess
import sys
from pathlib import Path

import numpy as np
import soundfile as sf

DATA = Path(os.environ.get("WORD_DIR", "data"))
SR, FRAME = 16000, 480            # 30 ms frames
GAP = {"positive": 17, "negative": 10}   # 30 ms frames of quiet that end a take (0.5 s keeps "hey … thakkali" whole)
MARGIN = 5                        # 150 ms kept around each take
RISE = 12                         # a take is louder than the file's noise floor by this many dB
MIN_DB = -50                      # RMS loudness below this is silence
MIN_SPREAD = 10                   # dB between loud and quiet frames; below this it is steady noise, not speech
LONGEST = {"positive": 1.9, "negative": 2.0}
SHORTEST = {"positive": 0.6, "negative": 0.4}   # a lone "thakkali" or "hey" is no wake word


def decode(path):
    pcm = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-ac", "1", "-ar", str(SR), "-f", "s16le", "-"],
                         check=True, capture_output=True).stdout
    return np.frombuffer(pcm, dtype=np.int16)


def frame_db(pcm):
    frames = pcm[:len(pcm) // FRAME * FRAME].reshape(-1, FRAME) / 32768.0
    return 10 * np.log10(np.mean(frames ** 2, axis=1) + 1e-10)


def takes(pcm, gap):
    """(start sample, take) for stretches louder than the file's own noise floor, so a noisy room still
    splits cleanly."""
    db = frame_db(pcm)
    loud = list(db > max(np.percentile(db, 10) + RISE, MIN_DB)) + [False] * gap
    start, quiet = None, 0
    for i, s in enumerate(loud):
        if s:
            start, quiet = (i if start is None else start), 0
        elif start is not None:
            quiet += 1
            if quiet >= gap:
                end = i - quiet + 1
                if end - start >= 3:          # ignore clicks shorter than 90 ms
                    first = max(0, start - MARGIN) * FRAME
                    yield first, pcm[first:(end + MARGIN) * FRAME]
                start, quiet = None, 0


def clock(seconds):
    return f"{int(seconds // 60)}:{seconds % 60:04.1f}"


def cut(pcm, kind):
    """([(name suffix, clip), ...], note on what was skipped) for one file."""
    longest, shortest = LONGEST[kind], SHORTEST[kind]
    if len(pcm) < 0.3 * SR or silent_or_noise(pcm, spread=6):
        return [], "silent or only noise (mic muted, or the wrong MIC?)"
    if len(pcm) <= longest * SR:
        return [("", pcm)], ""
    clips, short, long_ = [], 0, []
    for i, (at, u) in enumerate(takes(pcm, GAP[kind])):
        if len(u) < shortest * SR:
            short += 1
        elif len(u) <= longest * SR:
            clips.append((f"-{i:03d}", u))
        elif kind == "negative":           # long chatter is still a fine negative, in 2 s pieces
            clips += [(f"-{i:03d}-{j // SR:03d}", u[j:j + 2 * SR]) for j in range(0, len(u) - SR, 2 * SR)]
        else:
            long_.append(at / SR)
    notes = [f"{short} shorter than {shortest} s"] if short else []
    if long_:
        at = ", ".join(clock(t) for t in long_[:10]) + (" ..." if len(long_) > 10 else "")
        notes.append(f"{len(long_)} longer than {longest} s, at {at} (leave a longer pause, or trim them)")
    return clips, "; ".join(notes)


def import_inbox():
    done = DATA / "inbox" / "done"
    for kind in ("positive", "negative"):
        inbox = DATA / "inbox" / kind
        inbox.mkdir(parents=True, exist_ok=True)
        for f in sorted(p for p in inbox.iterdir() if p.is_file()):
            source = "real" if f.name.startswith("rec-") else "external"
            out = DATA / "clips" / kind / source
            out.mkdir(parents=True, exist_ok=True)
            clips, note = cut(decode(f), kind)
            for suffix, u in clips:
                sf.write(out / f"{f.stem}{suffix}.wav", u, SR, subtype="PCM_16")
            print(f"{kind}/{source}: {len(clips)} clips from {f.name}" + (f"; skipped {note}" if note else ""))
            (done / kind).mkdir(parents=True, exist_ok=True)
            f.rename(done / kind / f.name)


def split(path, kind, name, prefix=""):
    """One long recording -> its takes in data/unchecked/<kind>/, to listen to before `make import`."""
    pcm = decode(path)
    clips, note = cut(pcm, kind)
    out = DATA / "unchecked" / kind
    out.mkdir(parents=True, exist_ok=True)
    stem = prefix + Path(name).stem.replace(" ", "_")
    for suffix, u in clips:
        sf.write(out / f"{stem}{suffix}.wav", u, SR, subtype="PCM_16")
    print(f"{len(clips)} clips from {name} ({clock(len(pcm) / SR)}) in {out}/" + (f"; skipped {note}" if note else ""))
    print(f"Listen, delete the bad ones, move the good ones to {DATA}/inbox/{kind}/, then: make import")


def silent_or_noise(pcm, spread=MIN_SPREAD):
    """Speech rises and falls syllable by syllable; silence is quiet and hiss or hum is flat."""
    db = frame_db(pcm)
    loudness = 10 * np.log10(np.mean(10 ** (db / 10)))
    return loudness < MIN_DB or np.percentile(db, 90) - np.percentile(db, 10) < spread


def prune():
    for kind in ("positive", "negative"):
        for d in sorted(p for p in (DATA / "clips" / kind).glob("*") if p.is_dir()):
            moved = 0
            for w in sorted(d.glob("*.wav")):
                pcm, sr = sf.read(w, dtype="int16")
                if sr != SR or len(pcm) < FRAME or silent_or_noise(pcm):
                    dest = DATA / "rejected" / kind / d.name
                    dest.mkdir(parents=True, exist_ok=True)
                    shutil.move(w, dest / w.name)
                    moved += 1
            print(f"{kind}/{d.name}: moved {moved} silent or noise-only clips to {DATA}/rejected/")


def stats():
    for kind in ("positive", "negative"):
        dirs = sorted(d for d in (DATA / "clips" / kind).glob("*") if d.is_dir())
        counts = {d.name: len(list(d.glob("*.wav"))) for d in dirs}
        print(f"{kind}: {sum(counts.values())}  " + "  ".join(f"{k}={v}" for k, v in counts.items()))


if __name__ == "__main__":
    if sys.argv[1] == "split":
        split(*sys.argv[2:])
    else:
        {"import": import_inbox, "prune": prune, "stats": stats}[sys.argv[1]]()
