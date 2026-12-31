# AGENTS.md (the parts side)

ZapSourcing: the world of parts behind ZapDesigner (identities, claims, artifacts, derivation, supply). Its crates are
`crates/parts/zs-*`, its data and web app lie here, its concept in `docs/parts/` (Typst, build: `typst compile
docs/parts/main.typ build/zapsourcing-concept.pdf`). The language, the part levels and the lock file belong to ZapDesigner; no
second part model is defined here. What both sides need lies in ZapDesigner's pure crates, knowledge about parts here
(`docs/parts/22-designer.typ`). The `AGENTS.md` of the repository applies; this file adds to it.

## Landing

- `tools/gates.sh` runs `parts-loop`, `parts-eval` and `parts-web` where the branch touches this side (`tools/parts_touched.py`).
- The data these stages need is not in Git: `tools/data.py pull`. Without it `parts-loop` and `parts-eval` are skipped.
- `zs` reads `data/loop` and writes `tmp/loop` below the working directory: run `zs loop` in `parts/`.
- `zs loop --replay --baseline` compares every part's answers with `data/loop/baseline.json` on recorded source
  answers. An intended change goes into `data/loop/accepted.toml` with a reason; `--write-baseline` makes a new
  baseline and the accepted entries go. If the code makes a new request, add it with `--replay --record`.
- The recorded answers (`~/.cache/zapsourcing/replay/poc`) are supplier data: never commit or copy them out.
- Error types here are plain enums; three crates use `thiserror`, no other may start. The stricter clippy rules of the workspace do
  not hold here (each crate has a `[lints]` table of its own).
## Writing the concept

- Same style as ZapDesigner: one chapter per file, a label per chapter (`<identity>`), tables for comparisons,
  `#decision`, `#open`, `#risk`, `#note` from `docs/parts/lib.typ` for what is decided, open or risky.
- Claims about third parties (terms, prices, rate limits, licences) are marked *verified* (with the date and
  the source fetched) or *unverified*. Never state an unverified term as fact.
- References to ZapDesigner's chapters name the file and section (`zapdesigner docs/05-parts.typ, "Three status
  ladders"`, which is `docs/05-parts.typ` of this repository), since cross-document labels do not resolve.
- In Typst markup put identifiers in backticks: `_`, `*`, `<name>`, `@name`, `#` and `//` have meaning.
