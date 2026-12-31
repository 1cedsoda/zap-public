# sensor-node

A small product: an RP2040 with its flash, a temperature sensor on I2C, an LED bar, USB in and a UART. Nobody has ordered it yet.
The offers in `supply/` are made up. `src/contexts.zap` says what it is made with:

| Context | What it is |
| --- | --- |
| `Default` | the design with the limits of JLCPCB's two-layer process |
| `Proto` | 10 to 30 boards, top side assembled by JLCPCB, the UART header soldered by hand; `default_context` |
| `UsbOnly` | `Proto` without the UART header |
| `Pilot` | boards by PCBWay, assembly by JLCPCB, three parts soldered by hand; each of the two has its own stock |
| `BoardsJlcpcb`, `BoardsPcbway` | 5, 50 and 500 bare boards, to compare the two fabs |
| `AllPcbway` | `UsbOnly` made and assembled by PCBWay from parts that are sent there |
| `Tester` | the test fixture of the node: `Fixture` of `std::fixture` with a needle under each net that can be touched from below |
| `OnBench` | the node on that fixture, to look at |

The three whose boards PCBWay makes are checked against `PcbwayStandard`. The copper keeps its limits, with the same wires. Two
strips of solder mask (between pads of `J2` and of `U4`) are 0.100 mm wide where PCBWay asks for 0.1016 mm, which is a warning, and
PCBWay publishes no distance of silkscreen to pads: `zap ready` says that these contexts are not ready until somebody has
asked.

`Pilot` takes its parts from layers under `supply/`: the shelf `lab-berlin` and the account `account-main`, imported from
the CSV files in `supply/lists/`, before JLCPCB's public library. Both lists are made up, and the format of the
account's list has not been compared with a real export. To see how the parts are divided:

```
zap lock --context Pilot
zap export --context Pilot --fab
```

`out/Pilot/smt/` then has `bom.csv` and `cpl.csv` for JLCPCB, `out/Pilot/hand/` a `bom.csv` and `sheet.pdf` for the person
with the iron. The committed lock has the parts of every context, each for itself.

What the boards cost at each number of them is pinned in `zap.lock/quote/Main.toml`. To ask again and compare:

```
zap quote --context Proto --context Pilot --context AllPcbway
```

`zap export --context Proto --fab --assembly jlcpcb --step` writes to `out/Proto/`, which is not committed.

`zap export --context Proto --fixture` also writes `out/Proto/test/`: which nets a needle can touch, and a place for each.
Only the four nets at the UART header have one; the others would need a `TestPoint`. The fixture is a board of its own, with its
wires pinned in `zap.lock/route/Fixture.toml`: `zap ready --context Tester` and `zap export --context Tester --fab` treat it as
any other. An edit that moves the header moves the needles; `zap solve --context Tester` then routes the fixture again. To see
the node on it:

```
zap view --context OnBench --board --3d --png bench.png
```

The sizes of the needles in `std::fixture` are ours. Nobody has compared them with a drawing, and nobody has built the fixture.

`zap.lock/select/Main.toml` holds the parts of each context and what they were chosen from, `zap.lock/arrange/` where the
symbols lie on the sheets of `Main` and `LedBar`, and `zap.lock/designators/Main.print.toml` the designators; the last two
all contexts share. `zap.lock/place/Main.toml` has the places of the four parts that only rules place. `zap.lock/route/Main.toml` has the wires, one result for all contexts, so
that what is ordered does not change with the version of the router; it finds the same wires again without them. After an
edit `zap solve route` routes what changed. `zap lock` and `zap solve` write these files, a build only reads them.

## Reference

`spec/boards/sensor-node` has every output of `Proto`; `crates/app/zap/tests/contexts.rs` compares them.
