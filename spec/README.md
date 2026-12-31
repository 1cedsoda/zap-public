# spec/

The language of Zap: what it means, its standard library, and the cases that hold the compiler to both.

| Path | Content |
| --- | --- |
| `spec.md` | the normative text: lexis, grammar, meaning, diagnostics with severity and span, reference formats, corpus format |
| `std/**/*.zap` | the standard library, compiled into the program; `std::m` is `std/m.zap`. Signatures, defaults and doc comments are part of the specification. A body marked `from kernel` is implemented by the compiler |
| `corpus/*.zap` | cases with inline expectations, several files per case where facets or imports need them |
| `corpus/<file>.<case>.<stage>.ref` | expected output of one stage of a case: `netlist`, `placements`, `boards`, `systems`, `wiring`, `cables`, `operating`, `contexts` or a facet |
| `projects/*.zap` | cases of several projects: dependencies, manifests, names across packages |
| `boards/` | reference outputs of real boards, compared with `tools/board_compare.py` (its README) |

Where a case and the text disagree, the text wins and the case is corrected. The reasons behind the rules are in
`docs/19-next.typ` and `docs/20-core-rebuild.typ`.

## A case in short

The normative text is section 18 of `spec.md`.

- `// --- case: name` starts a case, a project of its own; `// --- file: path` starts a further file of it.
- `//~ severity code` at the end of a line expects one diagnostic whose primary span starts on that line, `//~^` on the line
  above. Diagnostics and expectations match one to one, so a case without expectations is free of findings.
- A stage without a `.ref` file is not compared.

## What checks it

- `python3 tools/check_spec.py`: every kernel form, std fact and diagnostic code has a section and a case; corpus and std parse
  with the grammar of section 3 (`tools/spec_grammar.py`), which is written apart from the compiler's parser.
- `python3 tools/check_docs_samples.py`: the `zap` blocks in `docs/` and here parse with the same grammar.
- `crates/lang/zap-lang/tests/corpus.rs` and `crates/engine/zap-build/tests/project_corpus.rs`: the compiler gives the diagnostics
  and outputs of every case.
