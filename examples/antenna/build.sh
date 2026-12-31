#!/usr/bin/env bash
# Builds gen/ into lib/antenna.wasm and prints the checksum for the `extern module` declaration.
#
#   examples/antenna/build.sh            the committed module
#   examples/antenna/build.sh OUT        the same into another file
#   examples/antenna/build.sh OUT dev    unoptimized, to compare what it computes
#
# The module is an artifact with a checksum, so nothing of this machine may be in it: paths are mapped away, and the
# target directory is one of its own, which keeps these flags out of the other caches.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=${1:-examples/antenna/lib/antenna.wasm}
profile=${2:-release}
target=target/guest
# Where rust-src is installed, std's paths are those of the toolchain; elsewhere they are already /rustc/<commit>.
std=$(rustc --print sysroot)/lib/rustlib/src/rust
commit=$(rustc -vV | sed -n 's/^commit-hash: //p')
flags=("--remap-path-prefix=$PWD=/zap" "--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo" "--remap-path-prefix=$std=/rustc/$commit")
export CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; echo "${flags[*]}")
cargo build --locked --target wasm32-unknown-unknown --target-dir "$target" -p zap-example-antenna --lib \
  --profile "$profile" \
  --config 'profile.release.opt-level="s"' --config 'profile.release.lto=true' \
  --config 'profile.release.codegen-units=1' --config 'profile.release.panic="abort"' \
  --config 'profile.release.strip=true'
dir=$profile
[ "$profile" = dev ] && dir=debug
mkdir -p "$(dirname "$out")"
install -m 644 "$target/wasm32-unknown-unknown/$dir/antenna.wasm" "$out"
sha256sum "$out"
