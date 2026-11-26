#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# End-to-end checks against a running LLM (scripts/llm) and server (companiond).
# Run inside the build container: scripts/dev scripts/e2e.sh
set -eu
B=${BIN:-target/release}
T=.cache/e2e
mkdir -p $T

ok() { echo "ok   $1"; }
fail() { echo "FAIL $1"; cat "$2"; exit 1; }
expect() { grep -q -- "$2" "$1" && ok "$3" || fail "$3" "$1"; }
score() { $B/companion -c $T/wd/config/client.toml detect "$1" | awk '{print $3}'; }

rm -rf $T/wd
$B/companion setup --dir $T/wd --yes > $T/setup.txt 2>&1
expect $T/setup.txt "wrote config/client.toml" "client setup downloads and writes a working directory"
$B/companiond say "Hey Jarvis." -o $T/wake.wav 2>/dev/null
$B/companiond say "Good morning, how are you doing today?" -o $T/nowake.wav 2>/dev/null
awk "BEGIN{exit !($(score $T/wake.wav) >= 0.5)}" && ok "wake word detected" || fail "wake word detected" /dev/null
awk "BEGIN{exit !($(score $T/nowake.wav) < 0.5)}" && ok "no false wake" || fail "no false wake" /dev/null

$B/companion ask "what time is it" > $T/ask-time.txt 2>&1
expect $T/ask-time.txt "get_time" "intent fast path"
$B/companion ask "What is the weather like in Paris right now?" > $T/ask-weather.txt 2>&1
expect $T/ask-weather.txt "get_weather" "LLM calls a server tool"
$B/companion ask "Please open the Rust programming language website on my computer." > $T/ask-open.txt 2>&1
expect $T/ask-open.txt "open_url (here)" "LLM calls a client tool"

$B/companiond say "Hey Jarvis, what is the weather like in Paris right now?" --gap 4 -o $T/voice.wav 2>/dev/null
$B/companion listen --input $T/voice.wav --output $T/voice-out.wav > $T/voice.txt 2>&1
expect $T/voice.txt "you> What is the weather" "voice turn transcribed"
$B/companiond transcribe $T/voice-out.wav > $T/voice-heard.txt 2>/dev/null
expect $T/voice-heard.txt "Paris" "reply audio played"

$B/companiond say "Hey Jarvis, tell me a story about a little dragon, in five sentences." \
  "Hey Jarvis, what time is it?" --gap 13 -o $T/barge.wav 2>/dev/null
$B/companion listen --input $T/barge.wav --output $T/barge-out.wav --echo 0.4 > $T/barge.txt 2>&1
[ "$(grep -c "● listening" $T/barge.txt)" = 2 ] && ok "wake word heard over own voice (AEC)" || fail "barge-in" $T/barge.txt
expect $T/barge.txt "you> What time is it" "barge-in starts a new turn"
echo "all passed"
