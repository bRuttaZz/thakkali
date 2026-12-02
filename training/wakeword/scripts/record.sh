#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Record takes from the host mic (arecord, from alsa-utils) into data/unchecked/<kind>/. Nothing is imported:
# listen to them, delete the bad ones, move the good ones to data/inbox/<kind>/, then run `make import`.
# usage: [MIC=device] [SECS=3] scripts/record.sh positive|negative [count]
# MIC is an ALSA device (`arecord -L`); the default, pulse, records from PulseAudio/PipeWire's default source.
set -e
cd "$(dirname "$0")/.."
KIND=$1 N=${2:-30} SECS=${SECS:-3} MIC=${MIC:-pulse}
command -v arecord >/dev/null || { echo "needs arecord (alsa-utils)"; exit 1; }
case $KIND in
  positive) SAY="\"${WAKE:-hey thakkali}\" (vary it: near, far, soft, loud, fast, slow, sleepy, from another room)";;
  negative) SAY="anything BUT \"${WAKE:-hey thakkali}\": the word without hey, sound-alikes, names, chatter";;
  *) echo "usage: $0 positive|negative [count]"; exit 1;;
esac
if [ "$MIC" = pulse ] && command -v pactl >/dev/null && pactl get-source-mute @DEFAULT_SOURCE@ 2>/dev/null | grep -q yes; then
  echo "The default mic is muted. Unmute it (mic-mute key, or: pactl set-source-mute @DEFAULT_SOURCE@ 0) and retry."
  exit 1
fi
# Peak sample of a 16-bit WAV, with the host's python3 standard library (no packages needed).
peak() { python3 -c 'import array,sys,wave; a=array.array("h",wave.open(sys.argv[1]).readframes(10**7)); print(max(map(abs,a),default=0))' "$1" 2>/dev/null || echo ?; }

OUT=${WORD_DIR:=data}/unchecked/$KIND
mkdir -p "$OUT"
echo "Recording from $MIC into $OUT/. Say $SAY once per take, ${SECS}s each. Ctrl-C stops."
STAMP=$(date +%Y%m%d-%H%M%S)
i=1
while [ "$i" -le "$N" ]; do
  f=$OUT/rec-$STAMP-$(printf %03d "$i").wav
  printf '[%d/%d] speak now... ' "$i" "$N"
  arecord -q -D "$MIC" -f S16_LE -r 16000 -c 1 -d "$SECS" "$f"
  p=$(peak "$f")
  if [ "$p" = "?" ]; then echo "saved"
  elif [ "$p" -lt 300 ]; then echo "SILENT (peak $p): is the mic muted, or the wrong MIC?"
  elif [ "$p" -ge 32000 ]; then echo "too loud, clipped (peak $p): move back a little"
  else echo "ok (peak $p)"; fi
  i=$((i + 1))
done
echo "Done. Listen to $OUT/, delete the bad takes, move the good ones to $WORD_DIR/inbox/$KIND/, then: make import"
