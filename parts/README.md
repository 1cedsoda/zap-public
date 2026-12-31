# ZapSourcing

The part world behind ZapDesigner: every electrical component that exists, with symbols, footprints, 3D
models, electrical specs, prices and availability, as far as a design needs them. Identities are known ahead of
time; everything else is an optional artifact that is pulled, pushed, imported, extracted or derived on demand,
with its provenance, confidence and licence.

Status: works on some 330 parts; `docs/parts/22-designer.typ` says how the designer uses them. JLCPCB/LCSC, KiCad, LibrePCB and
`jlcparts` run through every step: sync, identity, overlap, derivation, extraction, checks, offers, licences and targets. JLCPCB's
website is not asked any more, because its terms forbid it.

## Crates

| Crate | Role |
| --- | --- |
| `zs-model` | Identities, claims, anchors, artifacts, terms: the world model as types |
| `zs-store` | Facts (an append-only log with projections, in SQLite or Postgres), the cache of what rules computed, content-addressed files |
| `zs-terms` | Licence records, propagation through lineage, permits, notices |
| `zs-identity` | Part-number normalisation, series grammars, package keys, resolver, candidates |
| `zs-sexpr` | S-expression reader and writer for KiCad files |
| `zs-connect` | Connections with capabilities: `jlcpcb` (reads recorded answers; the shop's site is never asked), `kicad`, `librepcb`, `jlcparts`, `fake`; contract suite |
| `zs-overlap` | Comparison across sources, lineage, reliability, conflict policy, reducers |
| `zs-derive` | Rules, the view that records what they read, planner with four answers, jobs |
| `zs-extract` | Datasheet pipeline: page text with boxes, extractors, gold set and accuracy harness |
| `zs-gen` | Which package of std draws an outline, and its footprint; symbols and bodies from package dimensions |
| `zs-check` | Footprint agreement, part checks |
| `zs-ir` | Neutral artifact IR that targets read and write |
| `zs-target` | Targets: KiCad (read and write, round trip), LibrePCB (read), web |
| `zs-supply` | Offers, snapshots, price and stock history |
| `zs-engine` | The rules wired together; seeds in `data/seeds/poc.toml` |
| `zs-cli` | The `zs` binary |

`web/` is the browser surface (Laravel for Rust, Inertia, React, Tailwind) in its own Cargo workspace, see
`web/README.md`.

## Running

```sh
cargo build -p zs-cli               # target/debug/zs; data in $ZS_HOME (default ~/.local/share/zapsourcing)
zs sync all                         # kicad, librepcb, jlcparts
zs sync kicad --catalogue           # every part of a maker that KiCad's library names, about 12 000
zs search "ldo 3.3v sot-23-5"
zs show C5446                       # values with status and why, conflicts, candidates, artifacts
zs need C5446 footprint && zs work  # pull an artifact on demand
zs need-all --work                  # every artifact of every part
zs demo C2858491                    # the same-day demo for a part not seen before
zs report coverage                  # also footprints, conflicts, licences (reports/*.md)
zs export C5446 --target kicad --out tmp/kicad
zs lists bom.csv                    # finds the parts of a parts list and prices it
zs alternates C5446                 # parts that can stand in, with every difference
zs card C5446                       # what was checked, against what, with which numbers
zs publish --out tmp/mirror --version poc-1   # one shard per manufacturer
zs mirror pull tmp/mirror --manufacturer "Diodes Incorporated"   # merge another installation's, a URL works too
zs mcp                              # MCP over stdio
zs migrate --from OLD --to NEW      # a new home from one of the first store (log.jsonl); OLD is only read
```

A home holds `store/` (the facts and their files: back this up), `cache/` (derived, may be deleted at any time
without asking a source again) and `upstream/` (checkouts of the offline sources).
## Data

What a source answered, a maker's document and labels made from it are not in Git, since we may not pass them on. Your own
installation makes them, below `$ZS_HOME`, `~/.cache/zapsourcing` and the ignored paths of `parts/data/.gitignore`:

| Data | Made by |
| --- | --- |
| Facts, files, offers | `zs sync kicad --catalogue`, `zs sync librepcb`; distributors with a key of yours |
| Datasheets | `zs need PART document`; the evaluation set: `zs-eval gather`, `zs-eval collect`, `zs-eval fetch` |
| Invented datasheets with exact labels | `zs-synth --repo parts build --seed 1`, `zs-synth train` |
| Labels of real datasheets | `zs-eval truth` (`data/truth/GUIDELINE.md`) |
| Baseline of the loop | `zs loop --replay --record`, `zs loop --replay --write-baseline` |

Who has them elsewhere says so once with `git config zap.data <url or folder>` and runs `tools/data.py pull`.

## The book

Source in `docs/parts/` (Typst), entry point `docs/parts/main.typ`. Start with `00-vision`, `02-world-model`, `17-model-v2` and
`22-designer`.

Build the PDF:

```sh
typst compile docs/parts/main.typ build/zapsourcing-concept.pdf
```
