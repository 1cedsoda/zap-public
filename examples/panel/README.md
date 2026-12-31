# panel

The boards of `examples/sensor-node` on production panels. `src/contexts.zap` is all there is besides the probe; `quantity` counts panels.

| Context | What it is |
| --- | --- |
| `Series` | the node, at most six on a panel; the panel solver chooses the array; tabs with mouse bites |
| `Kit` | two nodes and two temperature probes (`src/probe.zap`) on one panel |
| `Scored` | six nodes edge to edge with V-scores, assembled by JLCPCB's standard service, since the economic one takes none |

```
zap solve panel --context Series
zap export --context Kit --fab --assembly jlcpcb
zap quote --context Series --context Kit --context Scored
```

The assembler gets a number of its own for every part: `A2-R5` is what is printed as `R5` on the second node, `B1-U1` is
`U1` on the first probe. `designators.csv` beside the exported folder has both for every part.

Each board is laid out as it is alone. `zap.lock/place`, `route` and `arrange` have the pins of `Main` and `Probe`, and
`zap.lock/panel/Panel.toml` the arrays and tabs of the three contexts.

The holes of a tab reach 0.1 mm into a board that was poured before it had them, so the ground of both boards ends 0.5 mm
from the edge. With 0.3 mm the pour lay 0.215 mm beside the holes, which `drc.hole_clearance` reports.
