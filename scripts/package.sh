#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Package target/release binaries into dist/ (each file with a .sha256):
#   thakkali-<version>-<arch>-linux.tar.gz   both binaries, licence and notices
#   thakkali-<version>-<arch>-linux          standalone client binary
#   thakkalid-<version>-<arch>-linux         standalone server binary
# With "cuda": thakkalid-<version>-<arch>-linux-<jetson|cuda12>.tar.gz, the server and its GPU libraries.
# Build first: scripts/dev cargo build --release --locked   (cuda: scripts/build-cuda.sh)
set -eu
cd "$(dirname "$0")/.."
VERSION=${1:?usage: scripts/package.sh <version> [cuda]}
SUFFIX=$VERSION-$(uname -m)-linux
NAME=thakkali-$SUFFIX
if [ "${2:-}" = cuda ]; then
  case $(uname -m) in aarch64) GPU=jetson ;; *) GPU=cuda12 ;; esac
  NAME=thakkalid-$SUFFIX-$GPU
  REL=target/cuda/release
  rm -rf "dist/$NAME" "dist/$NAME.tar.gz"
  mkdir -p "dist/$NAME/lib"
  cp $REL/thakkalid LICENSE README.md docs/licenses.md docs/third-party.md "dist/$NAME/"
  # the versioned name is what gets loaded where there is one; cargo's copies are not symlinks
  ORT=$(ls $REL/libonnxruntime.so.* 2>/dev/null || echo $REL/libonnxruntime.so)
  cp $REL/libsherpa-onnx-c-api.so $ORT $REL/libonnxruntime_providers_shared.so \
    $REL/libonnxruntime_providers_cuda.so "dist/$NAME/lib/"
  tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
  rm -rf "dist/$NAME"
  cd dist
  sha256sum "$NAME.tar.gz" > "$NAME.tar.gz.sha256"
  echo "dist/$NAME.tar.gz"
  exit
fi
rm -rf "dist/$NAME" "dist/$NAME.tar.gz"
mkdir -p "dist/$NAME"
cp target/release/thakkali target/release/thakkalid LICENSE README.md docs/licenses.md docs/third-party.md "dist/$NAME/"
tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
rm -rf "dist/$NAME"
for bin in thakkali thakkalid; do
  cp "target/release/$bin" "dist/$bin-$SUFFIX"
done
cd dist
for f in "$NAME.tar.gz" "thakkali-$SUFFIX" "thakkalid-$SUFFIX"; do
  sha256sum "$f" > "$f.sha256"
  echo "dist/$f"
done
