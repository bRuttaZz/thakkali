# SPDX-License-Identifier: GPL-3.0-or-later
# Build environment. Ubuntu 22.04 (glibc 2.35) matches JetPack 6, so binaries run on the
# Jetson and on most current Linux desktops. Works for both x86_64 and arm64.
FROM ubuntu:22.04
ENV DEBIAN_FRONTEND=noninteractive RUSTUP_HOME=/opt/rustup PATH=/opt/cargo/bin:$PATH
# Optional host replacing archive/security.ubuntu.com (amd64 only), e.g. azure.archive.ubuntu.com on GitHub runners.
ARG APT_MIRROR=
RUN if [ -n "$APT_MIRROR" ]; then sed -i -E "s#//(archive|security)\.ubuntu\.com#//$APT_MIRROR#" /etc/apt/sources.list; fi \
    && apt-get update -o Acquire::Retries=5 --error-on=any \
    && apt-get install -y --no-install-recommends -o Acquire::Retries=5 \
      ca-certificates curl build-essential cmake clang libclang-dev ninja-build pkg-config \
      libasound2-dev python3-pip bzip2 git \
    && pip3 install --no-cache-dir meson \
    && rm -rf /var/lib/apt/lists/*
RUN curl -sSf https://sh.rustup.rs | CARGO_HOME=/opt/cargo sh -s -- -y --profile minimal --default-toolchain stable \
    && chmod -R a+rwX /opt/rustup /opt/cargo
