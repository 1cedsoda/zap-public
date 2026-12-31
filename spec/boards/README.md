# spec/boards/

Reference outputs of real boards: what a board was manufactured from (or was ready to be), kept as data so that a
change of the language, the evaluator or an exporter can be compared against it. The language corpus
(`spec/corpus/`) checks single features; these check whole designs.

| Entry | Board | Produced by |
| --- | --- | --- |
| `sensor-node/` | `examples/sensor-node`, context `Proto` | `tools/bless_board.sh` |
| `hdi-flex/` | `examples/hdi-flex`, drill files per span only | the first version |
| `hdi-flex-2/` | the same board since every pad is led to and the ground pad of the MCU has its vias, drill files only | the version of today |

An entry has the form of a project's `out/`: `<name>.netlist`, `<name>.step`, `fab/` and `findings/`, plus
`manifest.sha256` (SHA-256 of every file, `sha256sum -c` reads it) and a README that says where the files come
from. `sensor-node/` follows the example and is written again when a change is meant; the others stay as they were made.

```sh
python3 tools/board_compare.py spec/boards/<entry> path/to/out   # compare by meaning, lists every difference
python3 tools/board_compare.py --verify spec/boards/<entry>      # the entry against its manifest
python3 tools/board_compare.py --write-manifest spec/boards/<entry>   # once, for a new entry
```

What counts as equal is in the header of `tools/board_compare.py`. `tools/gates.sh boards` verifies every entry
and runs the tool's tests.
