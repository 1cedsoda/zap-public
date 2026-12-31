# Licences

Copyright 2026 the Zap authors (github.com/1cedsoda).

The language is open, the program is source-available and becomes open after two years.

| What | Licence |
| --- | --- |
| `spec/`, `examples/`, `typst/`, `docs/`, `crates/foundation/`, `crates/lang/zap-syntax/`, `crates/lang/tree-sitter-zap/` | [Apache License 2.0](LICENSE-APACHE.txt) |
| everything else | [Functional Source License 1.1, Apache 2.0 future licence](LICENSE-FSL.md) (`FSL-1.1-ALv2`) |

Under the Functional Source License you may use, change and pass on the program for any purpose except a competing product or
service. Two years after a version was made available, that version is under the Apache License 2.0 too.

**Your designs are yours.** What a design takes from the standard library is Apache-2.0.

Files of others keep their licences, which lie beside them:

- KiCad's symbols and footprints in tests (`crates/**/tests/fixtures/kicad*`, `crates/parts/zs-target/tests/`): CC BY-SA 4.0 with
  KiCad's exception for designs, by the KiCad library contributors.
- LibrePCB's base library in tests: CC0 1.0. `eagle.dtd`: CadSoft Computer GmbH, CC BY-ND 3.0, unchanged.
- Three KiCad projects in `crates/io/zap-io/tests/fixtures/projects/`: MIT.
- Fonts: SIL Open Font License 1.1; DejaVu and New Computer Modern Math have licences of their own beside them. Icons: Lucide, ISC (`crates/ui/zap-ui/NOTICE`).
- `parts/web/`: started from the skeleton of Laravel, MIT (`parts/web/LICENSE.md`).
- `parts/data/taxonomy/mappings/etim*.toml`: contains information from the ETIM classification, Open Data Commons Attribution License.
