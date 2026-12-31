# hdi-flex, every pad joined

The drill files of `examples/hdi-flex` in both of its contexts: one Excellon file per span and process, with the X2
attributes that say so. Written by `zap export --context <context>`: in `spec/boards/hdi-flex` pads of
`gnd`, `rail.vcc` and `vcore` were on no copper of their net.

Later five vias moved by 0.1 to 0.6 mm: tracks and vias keep 0.13 mm to bare pads, as IPC-2221 asks for (spec 12.10).

| File | Holes |
| --- | --- |
| `Folded/fab/hdi-flex-PTH.drl` | through all six layers of the rigid part: vias and the header |
| `Folded/fab/hdi-flex-PTH-3-4.drl` | through the two layers of the tail, which lie inside the rigid part |
| `Folded/fab/hdi-flex-Laser-1-2.drl` | microvias from the top |
| `Flat/fab/hdi-flex-PTH.drl`, `Flat/fab/hdi-flex-Laser-1-2.drl` | the same on six rigid layers of another fab |

The router places most of these vias; where, is pinned in `examples/hdi-flex/zap.lock`, so another router does not move
them. `crates/app/zap/tests/spans.rs` compares the files byte for byte.
