# Zap

EDA as a compiler: schematic and layout are programs in a language of their own (`.zap`), stored as text in Git, compiled
headless, and edited by people with the mouse and by agents over an API, in the same live session. Everything is Rust, the
editor too: WebAssembly in the browser, native on the desktop, online and offline.

Status: under construction. The language is 0.4 and may change; there is no compatibility before 1.0. No board made with it has been
manufactured yet, so check what it writes before you order. What is built and what comes next: `docs/16-feature-gap.typ` and
`docs/17-roadmap.typ`.

| Where | What |
| --- | --- |
| `spec/` | the language: its definition (`spec.md`), the standard library, the corpus, reference boards |
| `examples/` | `divider`, the smallest board; `sensor-node`, a complete small product; `hdi-flex`, microvias and a flexible tail; `antenna`, copper from a WebAssembly module; `boards/`, twelve boards of different fields |
| `crates/` | the program; which crate may use which is in `AGENTS.md` |
| `crates/parts/`, `parts/` | ZapSourcing, the world of parts behind the designer: sources, datasheets, footprints, offers (`parts/README.md`) |
| `docs/` | how things work and why, as a book in Typst |

## Try it

```sh
cargo run -p zap -- new my-board          # a project with a guide for agents
cd my-board && zap check                  # findings of the design
zap view --board --png board.png
zap export --fab                          # files for a fab
```

The editor in the browser:

```sh
(cd crates/app/zap-web && trunk build --release)
cargo build --release -p zap --features embed-web
target/release/zap edit --web examples/divider
```

While working on the client: `trunk watch` in `crates/app/zap-web` and `zap edit --web --ui crates/app/zap-web/dist`.

The offers in the examples (price, stock) are made up. Real ones come from distributors with a key of yours: `zap supply fetch`.

## Reading on

`docs/main.typ` is the book of the designer, `docs/parts/main.typ` that of the parts side:

```sh
typst compile docs/main.typ build/zap.pdf
typst compile docs/parts/main.typ build/zapsourcing.pdf
```

Start with `00-vision`, `03-language` and `11-architecture`. The threat model of hosted sessions is `docs/hosting-security.md`.

Who wants to change something reads `CONTRIBUTING.md`.

## Licence

The language, its standard library, the examples and the documentation are under Apache-2.0, the program under the Functional Source
License, which turns into Apache-2.0 after two years. `LICENSE.md` has the paths.
