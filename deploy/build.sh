#!/bin/sh
# Builds what a host of sessions needs: static `zap` (with the web client in it) and `zap-control` into deploy/bin, and
# from them the image `zap-control:local`. Needs Docker, trunk and the Rust toolchain of the repository.
#
# The binaries are compiled in a container but outside of `docker build`: some dependencies are private Git
# repositories, and this way the credential for them stays with cargo on this machine and gets into no image layer.
set -eu
cd "$(dirname "$0")/.."

rust=1.100.1
jobs="${JOBS:-6}"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
out=target/musl

# Always: an older client would be built into the new server.
(cd crates/app/zap-web && trunk build --release)
cargo fetch --locked
docker build --quiet --tag zap-build:local - <<DOCKERFILE
FROM rust:$rust-alpine
RUN apk add --no-cache musl-dev gcc g++ make cmake perl linux-headers
DOCKERFILE
mkdir -p "$out" deploy/bin
compile() {
    docker run --rm --network none --user "$(id -u):$(id -g)" \
        --volume "$PWD:$PWD" --workdir "$PWD" \
        --volume "$cargo_home/registry:/cargo/registry" --volume "$cargo_home/git:/cargo/git" \
        --env CARGO_HOME=/cargo --env HOME=/tmp --env CARGO_TARGET_DIR="$PWD/$out" \
        --env RUSTUP_TOOLCHAIN="$rust" \
        zap-build:local cargo build --release --locked --offline --jobs "$jobs" "$@"
}
only="${1:-all}"
if [ "$only" != zap-control ]; then
    compile --package zap --features embed-web
    cp "$out/release/zap" deploy/bin/zap
fi
if [ "$only" != zap ]; then
    compile --package zap-control
    cp "$out/release/zap-control" deploy/bin/zap-control
    docker build --tag zap-control:local --file deploy/Dockerfile .
fi
