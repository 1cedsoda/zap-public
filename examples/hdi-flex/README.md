# hdi-flex in language 0.4

A temperature probe: an RP2040 on a dense board of six layers, its sensor at the end of a tail. The board declares two
stackups (`enum MainStack` in the header of `Main`), a context selects one of them:

| Context | Stackup | Target |
| --- | --- | --- |
| `Folded` (`default_context`) | `RigidFlex6`: 1+4+1 around a flexible core between L3 and L4; the tail is that core alone (`Flex2`), bent by 90° | `MulticbRigidFlex` |
| `Flat` | `Hdi6`: 1+4+1 on FR4, the tail is rigid | `JlcpcbHdi` |

```sh
zap check --context Folded
zap export --context Folded                                  # out/Folded/, which is not committed
zap view --3d --context Folded --fold inserted --png tail.png   # or flat, bent
zap export --context Folded --step tail.step --fold bent        # or flat, inserted
```

`zap.lock` pins the routes, the sheets and the designators of both contexts (`zap solve --context <name>`).
The drill files of `Folded` show what each kind of via becomes: `PTH` through all six layers, `PTH-3-4` through
the two of the tail, `Laser-1-2` microvias from the top. `spec/boards/hdi-flex` keeps the drill files of both contexts, and
`crates/app/zap/tests/spans.rs` compares them.

## What is not verified

The distances of vias and pads from the bend (1 mm) and between the holes of one net are estimates, the page of the fab
does not state them. Nobody has quoted or made the board.
