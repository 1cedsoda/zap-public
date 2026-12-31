# For agents

This is a ZapDesigner project: a circuit board as source text in the language Zap. The text is the design; schematic, layout and
files for the fab are computed from it.

- `src/main.zap`: the circuit. `board Main()` is the root.
- `src/main.pcb.zap`: the layout of `Main` (outline, places, copper).
- `src/contexts.zap`: what is ordered: fab, quantity, who assembles what. `zap.toml` names the default context. A new project has neither:
  write them as below.
- `supply/`: offers of distributors, dated. A part without an offer there gets no order number; a person fetches them with
  `zap supply fetch`, or in the editor with "Fetch Offers for the Parts"; it needs a key of Mouser, DigiKey, Nexar or JLCPCB.
- `zap.lock/`: chosen parts and routes. Tools write it; never edit it.

## With the MCP server `zap`

1. `get_project`, then `read_files` with all you need in one call. `findings` says what is wrong now, `ready` what keeps the board from
   being ordered.
2. Change the text with `edit_text`: what belongs together goes into one call, in as many places and files as it takes.
3. *Sending the change is your work, accepting it is not.* Each `edit_text` makes a proposal, and somebody accepts it, mostly at once.
   Needing that is no reason to stop, to ask or to describe a change instead of making it: `level: propose` is all you need. Send all
   that the task asks for.
4. The answer has the findings the change would cause, those that are new. Repair them; with `dry_run` nothing is proposed.
5. `get_project` shows `proposals: 0` when nothing waits any more, and files and answers show the change. Do not send it again. To
   correct a proposal that still waits, take it back with `proposals` and `withdraw`; one that was accepted you correct with the next.
6. Ask `ready` in the end, and repair what is yours.

`findings`, `ready` and the bill of materials (`run_tool` with `query.bom`) tell of the context the person's editor shows; with `context`
they tell of another one. What else there is, from nets to currents to the commands of the editor, `find_tool` finds.

Without MCP, in a shell: `zap check`, `zap ready`, `zap parts`, `zap q NAME`, `zap fmt`; `zap mcp` starts the server.

*Not yours to repair:* a reason in `ready` with the cause `pins`, `unrouted` or `number` right after a change. The person runs `zap lock`
(chooses the parts) and `zap solve` (routes) when you are done, or does both in the editor ("Pin Placement and Routing"). The same holds for `lock.violated` that says "no longer fits" of an instance
you changed: its old part is still locked; and of `drc.short` or `drc.clearance` between a part you placed and a track of a `route(..)`:
the old tracks are still there. It is yours if a net has no `route(..)`, a part "breaks a check", or two parts are too close.

*Parts.* `parts` with `words` (`Resistor`, `Ldo`, `PinHeader`) finds what can be placed, in the project, its packages, std and the
libraries of this machine, with parameters, ports and the line that imports it. `missing: ["kicad"]` only says that KiCad's library is
not on this machine; what std has you can place without it. `parts` with `fits: "c_in"` says which real parts an
instance can be, what they cost and how many there are; where none fits, what to ask for instead. Do it for every resistor and capacitor
you add or change. `ready` says `no_part` for one that nobody makes, and that one is yours to repair. Leave open what does not matter
(`v_rated: >= 10V`), and name the new parts in your answer. The files in `supply/` are too large to read.

`read_files` also reads the standard library (`std/parts.zap`, `std/layout.zap`, ..) and what `get_project` calls `documents`.

## The language in one example

```zap
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::package::*

use std::connector::PinHeader
use std::parts::{Ap2112k33, LtstC191kgkt}

board Main() {
  net vin is Supply { voltage: 5V ± 5% }
  net v3 is Supply
  net gnd is Return

  let j_in = PinHeader(n: 2, i_rated: 1A) { pin: [vin, gnd] }
  // A part: its values in (), its ports in {}. `nc` leaves a pin open on purpose, `_: nc` all others.
  let ldo = Ap2112k33() { vin: vin, vout: v3, gnd: gnd, en: vin }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 10V, dielectric: X7R, package: ChipCap(I0603)) { a: vin, b: gnd }
  purpose(c_in, Decoupling(ldo.vin))
  let led = LtstC191kgkt() { cathode: gnd }
  let r_led = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: v3, b: led.anode }
}
```

Every value has a tolerance. Sizes are `I0402`, `I0603`, `I0805`. An array is `let r: [Resistor; 2] = Resistor(..) { a: [x, y], b: gnd }`.
A meaning asks for something: an I2C bus wants `purpose(r, PullUp(sda))`, a supply pin its capacitor. An interface port takes a value:
`pwr: Power { vcc: v3, gnd: gnd }` (`use std::iface::Power`).

The layout, in `src/main.pcb.zap`, without a module around it:

```zap
board_outline(rect(30mm, 20mm, at: (15mm, 10mm)), radius: 1mm)   // `at` is the center
place(j_in, at: (3mm, 10mm))
place(ldo, at: (13mm, 10mm), rot: 90deg)
near(c_in, ldo.vin, max: 2mm)                                     // the solver finds the place
let gnd_bottom = zone(gnd, on: bottom)
route(all, width: 0.2mm, clearance: 0.15mm)
route([vin, v3], width: 0.4mm, clearance: 0.15mm)                 // the narrower selection wins
```

The context, in `src/contexts.zap`; in `zap.toml` it is the default with `default_context = "Series"` above `[package]`:

```zap
use std::production::*
use std::supply::*
use std::fab::JlcpcbStandard2L
use ./main::Main

context Series {
  root: Main()
  target: JlcpcbStandard2L
  quantity: 10
  supply: [jlcpcb]
  selection: Selection { distributors: [Jlcpcb] }
  stages: [
    fab(Jlcpcb),
    smt(Jlcpcb, side: top, parts: all - [j_in]),   // a part soldered by hand is taken out here ..
    hand(InHouse, parts: [j_in]),                  // .. and named here
  ]
}

/// A variant takes a context over and changes it.
context Plain extends Series {
  override led { fitted: false }
}
```

## Before you say you are done

- You sent every change the task needs; `findings` has no error, and every reason left in `ready` is one of those above.
- Every new part has a place in the layout, inside the outline and clear of the others (`positions`, `render` with `view: board`).
- You did not change what nobody asked for, and waived nothing to silence a finding.
