# tree-sitter-zap

The [tree-sitter](https://tree-sitter.github.io) grammar of Zap, language 0.4 (`spec/spec.md`, sections 2 and 3), for editors outside
this repository and for GitHub. Our own editor and the language server read `zap_syntax`.

| File | What it is |
| --- | --- |
| `grammar.js` | The grammar. The rules follow `crates/lang/zap-syntax/src/parser/grammar.rs`; nodes are named like its `SyntaxKind`s. |
| `src/scanner.c` | What needs lookahead: line ends, which `{` opens a record, unit suffixes, labels, contextual words. |
| `src/parser.c`, `src/grammar.json`, `src/node-types.json`, `src/tree_sitter/` | Generated, committed as tree-sitter users expect it. |
| `queries/` | `highlights.scm`, `indents.scm` (captures of nvim-treesitter), `folds.scm`. |

After a change of `grammar.js`, generate with tree-sitter CLI 0.27.3 (it needs no Node):

```sh
tree-sitter generate --js-runtime native
```

`tests/corpus.rs` parses every file of `spec/corpus` and `spec/std` that has no seeded syntax error, as written and
formatted in both spellings, and compares tokens and tree with those of zap-syntax. A change of the syntax
that is made in one of the two fails there.

Neovim (0.11 or newer, for ABI 15), with nvim-treesitter:

```lua
require('nvim-treesitter.parsers').zap = {
  install_info = { path = '<repository>/crates/lang/tree-sitter-zap', files = { 'src/parser.c', 'src/scanner.c' } },
}
vim.filetype.add({ extension = { zap = 'zap' } })
```
