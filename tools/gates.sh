#!/usr/bin/env bash
# Every local gate in one command, in the order AGENTS.md asks for (cheap structure checks, tests, wasm
# builds, lints, formatting last), each with its full log in tmp/gates/<stage>.log. A failing stage does not
# stop the others; the summary lists them and the exit status is 1 if any failed.
#
#   tools/gates.sh                      default stages: layers strings data boards spec samples test wasm clippy deny
#                                       fmt fab twelve, and where the branch touches the parts side parts-loop parts-eval
#                                       parts-web
#   tools/gates.sh test clippy          only these stages, in the order given
#   tools/gates.sh --determinism        the default stages and tools/wasm_determinism.sh
#   tools/gates.sh --e2e                the default stages and the browser end-to-end run (zap-web/scripts/e2e.mjs)
#   tools/gates.sh --ci                 `fmt` checks instead of rewriting (as CI does)
#   tools/gates.sh -j 8                 jobs for cargo (default: cargo's)
#   tools/gates.sh library              only on request: needs docker with the image kicad/kicad:10.0, and KiCad's libraries
#   tools/gates.sh step altium          only on request: they fetch files (of manufacturers, of open projects)
#
# Stages:
#   layers        tools/check_layers.py and its unit tests, those of tools/package.py
#   strings       tools/check_strings.py (every text of the editor in English and Chinese) and its unit tests
#   data          tools/check_no_data.py: no collected data, documents or pictures of websites in the repository
#   boards        spec/boards/ against its manifests and the unit tests of tools/board_compare.py
#   spec          tools/check_spec.py (language 0.4: text, std and corpus agree)
#   samples       tools/check_docs_samples.py (the code samples of the docs parse) and its unit tests
#   test          cargo nextest run --workspace --no-fail-fast, with ngspice from tools/ngspice.sh and
#                 Open CASCADE from tools/occt.sh
#   wasm          the wasm32-unknown-unknown builds of .github/workflows/ci.yml (the lists are read from there)
#   clippy        cargo clippy --workspace --all-targets --keep-going -- -D warnings
#   deny          cargo deny check bans licenses
#   fmt           cargo fmt --all (rewrites; with --ci: --check)
#   fab           fresh exports of examples/sensor-node and hdi-flex: tools/fab_check.py reads the first, and
#                 tools/copper_check.py holds the copper of both against the netlist (skipped without uv);
#                 tools/bom_check.py holds the parts list of the first against the offers
#   twelve        tools/twelve_boards.py: the boards of examples/boards/ the whole way to the fab files, their findings
#                 held against examples/boards/known.txt (skipped without uv)
#   parts-loop    zs loop --replay --baseline: every part's answers on recorded source answers against parts/data/loop
#   parts-eval    zs-eval check: the extractors against the thresholds (skipped without the datasheets)
#   parts-web     types, scripts, clippy and tests of parts/web, a workspace of its own
#   determinism   tools/wasm_determinism.sh (native vs wasm32-wasip1)
#   step          tools/step_models.py: STEP models of manufacturers through zap model (needs the network once)
#   library       tools/library_check.py: samples of KiCad's land patterns and symbols, drawn by zap and by KiCad. After
#                 changes to the import also `uv run tools/library_check.py convert`, the whole library, for hours
#   altium        tools/altium_projects.py: open Altium projects through zap import altium (needs the network once)
#   e2e           crates/app/zap-web/scripts/e2e.mjs (needs a release zap, trunk dist, Chrome, PW_DIR)
set -uo pipefail
cd "$(dirname "$0")/.."
repo=$PWD
logs=$repo/tmp/gates
mkdir -p "$logs"
export TMPDIR=$repo/tmp

ci=0
jobs=()
stages=()
extra=()
while [ $# -gt 0 ]; do
  case $1 in
    --ci) ci=1 ;;
    --e2e) extra+=(e2e) ;;
    --determinism) extra+=(determinism) ;;
    -j) jobs=(-j "$2"); shift ;;
    -h|--help) sed -n '2,42p' "$0"; exit 0 ;;
    -*) echo "unknown flag $1"; exit 2 ;;
    *) stages+=("$1") ;;
  esac
  shift
done
if [ ${#stages[@]} -eq 0 ]; then
  stages=(layers strings data boards spec samples test wasm clippy deny fmt fab twelve)
  if why=$(python3 tools/parts_touched.py); then
    echo "   the parts side is touched: $why"
    stages+=(parts-loop parts-eval parts-web)
  fi
fi
stages+=("${extra[@]}")

# `cargo gc` (a cache-trimming wrapper) where it exists, plain cargo elsewhere.
cg() { if command -v cargo-gc >/dev/null; then cargo gc "$@"; else cargo "$@"; fi; }

# The cargo arguments after the target of the wasm32-unknown-unknown build steps of CI, one line per step.
wasm_lists() {
  python3 - <<'PY'
import re
steps, current = [], None
for line in open(".github/workflows/ci.yml"):
    if re.match(r"\s*- ", line):
        current = [line]
        steps.append(current)
    elif current is not None:
        current.append(line)
for step in steps:
    text = " ".join(line.strip() for line in step if not line.strip().startswith("#"))
    if "run:" in text and "--target wasm32-unknown-unknown" in text:
        print(text.split("--target wasm32-unknown-unknown", 1)[1].strip())
PY
}

failed=()
summary=()
run() {
  local name=$1; shift
  local start=$SECONDS status
  echo "== $name"
  "$@" >"$logs/$name.log" 2>&1
  status=$?
  local took=$((SECONDS - start))
  if [ $status -eq 0 ]; then
    summary+=("ok      ${took}s  $name")
  elif [ $status -eq 77 ]; then
    summary+=("skipped ${took}s  $name ($(tail -1 "$logs/$name.log"))")
  else
    summary+=("FAILED  ${took}s  $name  $logs/$name.log")
    failed+=("$name")
  fi
}

wasm_stage() {
  local status=0 list
  while read -r list; do
    [ -z "$list" ] && continue
    echo "+ cargo build --target wasm32-unknown-unknown $list"
    # shellcheck disable=SC2086
    # As in CI: a cargo set up to share builds may unify features over the workspace, which hands the browser the zlib-rs features of
    # Typst, and those need a C allocator that wasm32-unknown-unknown does not have.
    DEVBOX_FEATURE_UNIFICATION=0 cg build --target wasm32-unknown-unknown "${jobs[@]}" $list || status=1
  done < <(wasm_lists)
  return $status
}

fmt_stage() {
  if [ $ci -eq 1 ]; then
    cargo fmt --all --check
  else
    cargo fmt --all && git status --short -- '*.rs'
  fi
}

fab_stage() {
  command -v uv >/dev/null || { echo "no uv on PATH"; return 77; }
  # Its supply data is what was recorded, so an old answer is no finding here; an error still ends the export.
  cg run -p zap --bin zap "${jobs[@]}" -- export examples/sensor-node --fab "$logs/fab" --ipc2581 "$logs/product.xml" || return 1
  cg run -p zap --bin zap "${jobs[@]}" -- export examples/hdi-flex --fab "$logs/fab-hdi-flex" || return 1
  uv run tools/test_copper_check.py && python3 tools/test_bom_check.py || return 1
  local status=0
  uv run tools/fab_check.py "$logs/fab" || status=1
  uv run tools/ipc2581_check.py "$logs/fab" "$logs/product.xml" || status=1
  uv run tools/copper_check.py "$logs/fab" "$logs/fab-hdi-flex" || status=1
  python3 tools/bom_check.py --supply examples/sensor-node/supply "$logs/fab" || status=1
  return $status
}

twelve_stage() {
  command -v uv >/dev/null || { echo "no uv on PATH"; return 77; }
  cg build -p zap --bin zap "${jobs[@]}" || return 1
  python3 tools/twelve_boards.py
}
e2e_stage() {
  command -v node >/dev/null || { echo "no node on PATH"; return 77; }
  [ -x target/release/zap ] || { echo "no target/release/zap (cargo build --release -p zap)"; return 77; }
  [ -d crates/app/zap-web/dist ] || { echo "no crates/app/zap-web/dist (trunk build --release)"; return 77; }
  timeout 30m node crates/app/zap-web/scripts/e2e.mjs --out "$repo/tmp/gates/e2e"
}

# The stages of the parts side run in subshells: they change the directory and the home. A test or tool that forgets to name a
# home must not end up in the live store.
parts_home() { export ZS_HOME=$repo/tmp/gates/parts-home; rm -rf "$ZS_HOME"; }

parts_loop_stage() (
  parts_home
  [ -d "$HOME/.cache/zapsourcing/replay/poc" ] || { echo "no recorded answers of the sources"; return 77; }
  [ -f parts/data/loop/baseline.json ] || { echo "no baseline (tools/data.py pull)"; return 77; }
  cg build --profile loop -p zs-cli "${jobs[@]}" && (cd parts && ../target/loop/zs loop --replay --baseline)
)

parts_eval_stage() (
  parts_home
  [ -f parts/data/eval/documents.jsonl ] || { echo "no documents (tools/data.py pull)"; return 77; }
  cg build -p zs-eval "${jobs[@]}" || return 1
  target/debug/zs-eval check
  # 3: the documents may not be passed on, so a machine without them cannot measure.
  local status=$?
  [ $status -eq 3 ] && return 77
  return $status
)

parts_web_stage() (
  parts_home
  command -v npm >/dev/null || { echo "no npm on PATH"; return 77; }
  cd parts/web || return 1
  [ -d node_modules ] || npm ci || return 1
  local status=0
  npm run types:check || status=1
  # The Laravel plugin of Vite refuses to start where CI is set unless told otherwise.
  LARAVEL_BYPASS_ENV_CHECK=1 npm run test:js -- --run || status=1
  cg clippy --all-targets --keep-going "${jobs[@]}" -- -D warnings || status=1
  cg test --no-fail-fast "${jobs[@]}" || status=1
  return $status
)

step_stage() {
  ZAP_OCCT=$(tools/occt.sh) || return 1
  export ZAP_OCCT
  cg build -p zap "${jobs[@]}" && python3 tools/step_models.py
}

library_stage() {
  cg build -p zap "${jobs[@]}" && uv run tools/library_check.py render && uv run tools/library_check.py symbols
}
altium_stage() {
  command -v uv >/dev/null || { echo "no uv on PATH"; return 77; }
  ZAP_OCCT=$(tools/occt.sh) || return 1
  export ZAP_OCCT
  cg build -p zap "${jobs[@]}" && uv run tools/altium_projects.py
}

for stage in "${stages[@]}"; do
  case $stage in
    layers) run layers sh -c 'python3 tools/check_layers.py && python3 tools/test_check_layers.py && python3 tools/test_parts_touched.py && python3 tools/test_package.py' ;;
    strings) run strings sh -c 'python3 tools/check_strings.py && python3 tools/test_check_strings.py' ;;
    data) run data python3 tools/check_no_data.py ;;
    boards) run boards sh -c 'for b in spec/boards/*/; do python3 tools/board_compare.py --verify "$b" || exit 1; done; python3 tools/test_board_compare.py' ;;
    spec) run spec python3 tools/check_spec.py ;;
    samples) run samples sh -c 'python3 tools/check_docs_samples.py && python3 tools/test_check_docs_samples.py' ;;
    test)
      # The simulator tests need ngspice, the STEP import tests Open CASCADE; they fail without it and never skip.
      if engine=$(tools/ngspice.sh 2>"$logs/ngspice.log"); then
        export ZAP_NGSPICE=$engine
      else
        echo "   no simulation engine, its tests will fail: $(tail -1 "$logs/ngspice.log")"
      fi
      if engine=$(tools/occt.sh 2>"$logs/occt.log"); then
        export ZAP_OCCT=$engine
      else
        echo "   no CAD kernel, its tests will fail: $(tail -1 "$logs/occt.log")"
      fi
      run test cg nextest run --workspace --no-fail-fast "${jobs[@]}"
      ;;
    wasm) run wasm wasm_stage ;;
    clippy) run clippy cg clippy --workspace --all-targets --keep-going "${jobs[@]}" -- -D warnings ;;
    deny) run deny cargo deny check bans licenses ;;
    fmt) run fmt fmt_stage ;;
    fab) run fab fab_stage ;;
    twelve) run twelve twelve_stage ;;
    parts-loop) run parts-loop parts_loop_stage ;;
    parts-eval) run parts-eval parts_eval_stage ;;
    parts-web) run parts-web parts_web_stage ;;
    determinism) run determinism tools/wasm_determinism.sh ;;
    e2e) run e2e e2e_stage ;;
    step) run step step_stage ;;
    library) run library library_stage ;;
    altium) run altium altium_stage ;;
    *) echo "unknown stage $stage"; exit 2 ;;
  esac
done

echo
printf '%s\n' "${summary[@]}"
if [ ${#failed[@]} -gt 0 ]; then
  echo "FAILED: ${failed[*]}"
  exit 1
fi
