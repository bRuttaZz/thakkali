#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Package target/release binaries as dist/thakkali-<version>-<arch>-linux.tar.gz (+ .sha256).
# Build first: scripts/dev cargo build --release --locked
set -eu
cd "$(dirname "$0")/.."
VERSION=${1:?usage: scripts/package.sh <version>}
NAME=thakkali-$VERSION-$(uname -m)-linux
rm -rf "dist/$NAME" "dist/$NAME.tar.gz"
mkdir -p "dist/$NAME"
cp target/release/thakkali target/release/thakkalid LICENSE README.md docs/licenses.md docs/third-party.md "dist/$NAME/"
tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
rm -rf "dist/$NAME"
cd dist && sha256sum "$NAME.tar.gz" > "$NAME.tar.gz.sha256"
echo "dist/$NAME.tar.gz"
