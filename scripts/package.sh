#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Package target/release binaries into dist/ (each file with a .sha256):
#   thakkali-<version>-<arch>-linux.tar.gz   both binaries, licence and notices
#   thakkali-<version>-<arch>-linux          standalone client binary
#   thakkalid-<version>-<arch>-linux         standalone server binary
# Build first: scripts/dev cargo build --release --locked
set -eu
cd "$(dirname "$0")/.."
VERSION=${1:?usage: scripts/package.sh <version>}
SUFFIX=$VERSION-$(uname -m)-linux
NAME=thakkali-$SUFFIX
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
