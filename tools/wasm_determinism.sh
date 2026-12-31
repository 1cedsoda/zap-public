#!/usr/bin/env bash
# Determinism across targets (AGENTS.md "Determinism"): the same code
# compiled natively and for wasm32-wasip1 (run under wasmtime) must give bit-identical outputs.
#
#   tools/wasm_determinism.sh            # all three stages
#   tools/wasm_determinism.sh golden     # only the native-vs-wasm hash comparison
#
# Stages (logs in tmp/wasm-determinism/):
#   unit    the unit tests of every pure crate (the wasm build list of .github/workflows/ci.yml) under wasmtime
#   corpus  the spec corpus (zap-syntax, zap-lang) under wasmtime against the committed references,
#           which the native run checks too
#   golden  the `golden` test of zap with `--listing` (netlist, diagnostics, schematic and board scenes as the protocol sends them, DRC,
#           every fab file and the zip of each example) natively and under wasmtime; the listings must match
# Simulation results are not compared: ngspice is not bit-reproducible (docs 11, "Out-of-process engines").
# Needs the wasm32-wasip1 target (added through rustup if missing) and wasmtime (installed with
# `cargo binstall wasmtime-cli`, else `cargo install --locked wasmtime-cli`, if missing).
set -uo pipefail
cd "$(dirname "$0")/.."
repo=$PWD
logs=$repo/tmp/wasm-determinism
mkdir -p "$logs"
export TMPDIR=$repo/tmp
export CARGO_TARGET_WASM32_WASIP1_RUNNER="wasmtime run --dir=$repo"
stages=("${@:-unit corpus golden}")
read -r -a stages <<<"${stages[*]}"

if ! rustup target list --installed | grep -qx wasm32-wasip1; then
  rustup target add wasm32-wasip1 >"$logs/rustup.log" 2>&1 || { echo "cannot add wasm32-wasip1 (see $logs/rustup.log)"; exit 2; }
fi
if ! command -v wasmtime >/dev/null; then
  if command -v cargo-binstall >/dev/null; then
    cargo binstall -y wasmtime-cli >"$logs/install.log" 2>&1
  else
    cargo install --locked wasmtime-cli >"$logs/install.log" 2>&1
  fi
  command -v wasmtime >/dev/null || { echo "no wasmtime (see $logs/install.log)"; exit 2; }
fi

# The pure crates: the `-p` list of the first wasm32-unknown-unknown build in CI, so there is one list.
pure=$(awk '/The pure crates must build/{on=1; next} on && /- run:/ && seen{exit} on{seen=1; print}' \
  .github/workflows/ci.yml | grep -o -- '-p zap-[a-z0-9-]*' | tr '\n' ' ')

# `cargo gc` (a cache-trimming wrapper) where it exists, plain cargo elsewhere (CI).
cg() { if command -v cargo-gc >/dev/null; then cargo gc "$@"; else cargo "$@"; fi; }
failed=()
run() {
  local name=$1; shift
  echo "== $name: $*"
  if "$@" >"$logs/$name.log" 2>&1; then
    echo "   ok ($logs/$name.log)"
  else
    echo "   FAILED ($logs/$name.log)"
    failed+=("$name")
  fi
}

for stage in "${stages[@]}"; do
  case $stage in
    unit)
      # shellcheck disable=SC2086
      run unit-build cg test --target wasm32-wasip1 $pure --lib --no-run
      # shellcheck disable=SC2086
      run unit cargo test --target wasm32-wasip1 $pure --lib --no-fail-fast -- --test-threads=1
      ;;
    corpus)
      corpus=(-p zap-syntax -p zap-lang --test corpus)
      run corpus-build cg test --target wasm32-wasip1 "${corpus[@]}" --no-run
      run corpus cargo test --target wasm32-wasip1 "${corpus[@]}" \
        --no-fail-fast -- --test-threads=1
      ;;
    golden)
      run golden-build-native cg build -p zap --test golden
      run golden-build-wasm cg build --target wasm32-wasip1 -p zap --test golden
      run golden-native sh -c "cargo test -p zap --test golden -- --listing > '$logs/golden-native.txt'"
      run golden-wasm sh -c "cargo test --target wasm32-wasip1 -p zap --test golden -- --listing > '$logs/golden-wasm.txt'"
      run golden-compare diff -u "$logs/golden-native.txt" "$logs/golden-wasm.txt"
      [ -s "$logs/golden-native.txt" ] && echo "   $(wc -l <"$logs/golden-native.txt") outputs compared"
      ;;
    *) echo "unknown stage $stage (unit, corpus, golden)"; exit 2 ;;
  esac
done

if [ ${#failed[@]} -gt 0 ]; then
  echo "FAILED: ${failed[*]}"
  exit 1
fi
echo "native and wasm32-wasip1 agree"
