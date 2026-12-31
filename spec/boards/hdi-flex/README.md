# hdi-flex

The drill files of `examples/hdi-flex` in both of its contexts: one Excellon file per span and process, with the X2
attributes that say so. Written by `zap export --context <context>`.

| File | Holes |
| --- | --- |
| `Folded/fab/hdi-flex-PTH.drl` | through all six layers of the rigid part: vias and the header |
| `Folded/fab/hdi-flex-PTH-3-4.drl` | through the two layers of the tail, which lie inside the rigid part |
| `Folded/fab/hdi-flex-Laser-1-2.drl` | microvias from the top |
| `Flat/fab/hdi-flex-PTH.drl`, `Flat/fab/hdi-flex-Laser-1-2.drl` | the same on six rigid layers of another fab |

The router places most of these vias; where, is pinned in `examples/hdi-flex/zap.lock`, so another router does not move
them. These are the files of the first version, which left pads open; `spec/boards/hdi-flex-2` has those of today.
