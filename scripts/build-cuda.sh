#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Build thakkalid with CUDA for this machine's arch → target/cuda/release/thakkalid.
# Downloads sherpa-onnx's GPU libraries to .cache/sherpa-gpu: JetPack 6 on arm64, CUDA 12 on x86_64.
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n '/^name = "sherpa-onnx-sys"/{n;s/version = "\(.*\)"/\1/p}' Cargo.lock)
case $V-$(uname -m) in
  2.0.3-aarch64)
    NAME=sherpa-onnx-v$V-linux-aarch64-shared-gpu-onnxruntime-1.18.1-lib
    SHA=af5cd7cad97f127a76fbe7a30b9dab0e4b9f086ecd949bf08927b26537de2cdf ;;
  2.0.3-x86_64)
    NAME=sherpa-onnx-v$V-cuda-12.x-cudnn-9.x-onnxruntime1.28.2-linux-x64-gpu
    SHA=240afaa2788151d03be43da257c90c95400f298b8bc81e6934534cb97a25b483 ;;
  *) echo "no GPU libraries listed here for sherpa-onnx $V on $(uname -m)" >&2; exit 1 ;;
esac
DIR=.cache/sherpa-gpu/$NAME
if [ ! -d "$DIR/lib" ]; then
  rm -rf "$DIR" && mkdir -p "$DIR"
  curl -fSL --retry 3 -o "$DIR.tar.bz2" "https://github.com/k2-fsa/sherpa-onnx/releases/download/v$V/$NAME.tar.bz2"
  echo "$SHA  $DIR.tar.bz2" | sha256sum -c -
  tar -xjf "$DIR.tar.bz2" -C "$DIR" --strip-components=1 --wildcards '*/lib'
  rm "$DIR.tar.bz2"
fi
DEV_DOCKER_ARGS="${DEV_DOCKER_ARGS:-} -e SHERPA_ONNX_LIB_DIR=/work/$DIR/lib -e CARGO_TARGET_DIR=/work/target/cuda" \
  scripts/dev cargo build --release --locked -p server --no-default-features --features shared "$@"
