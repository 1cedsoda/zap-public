"""The twenty tasks: where each starts, what the agent is told, what the design has to be afterwards, and one way to get there.

A task starts from a board of examples/boards/ (or from `zap new`) with the offers of offers.json, changed by `seed`. `check` gets the
design before and after and says what is wrong, as a list. Every task also asks for no errors, for `ready`, and that nothing is changed
that the task does not name (`touches`). `solution`, the changes of one `edit_text`, is played by the scripted agent `reference`: it
shows that the task can be done over MCP, and that the check knows a right answer.
"""

import json
from dataclasses import dataclass, field
from typing import Callable

MAIN, LAYOUT, CONTEXTS = "src/main.zap", "src/main.pcb.zap", "src/contexts.zap"


@dataclass
class Task:
    name: str
    kind: str
    start: str
    prompt: str
    check: Callable
    solution: list
    seed: list = field(default_factory=list)
    # Changes the offers of the project: takes and returns the parts of the snapshot.
    offers: Callable | None = None
    touches: tuple = ()
    contexts: tuple = ("Series",)
    # Whether the start is a design to hold the end against; not where nothing compiles or nothing is there.
    compared: bool = True


def edit(file, old, new):
    return {"path": file, "old_text": old, "new_text": new}


def write(file, text):
    return {"path": file, "text": text}


def wrong(*claims):
    """The texts of the claims that do not hold."""
    return [text for holds, text in claims if not holds]


def near(value, low, high):
    return value is not None and low <= value <= high


# Nets by a pin that no task touches: a net's own name depends on what else is on it. The three boards with a regulator call it `ldo`.
V5, V3, GND = "ldo.vin", "ldo.vout", "ldo.gnd"

# ---- change ------------------------------------------------------------------------------------------------


def dim_leds(before, after):
    return wrong(*((near(after.value(r), 2178, 2222), f"`{r}` is not 2.2 kΩ") for r in ("r_tx", "r_rx")))


def higher_cutoff(before, after):
    said = []
    for i in range(2):
        r, c = after.value(f"r_in[{i}]"), after.value(f"c_in[{i}]")
        cutoff = 1 / (6.283185 * r * c) if r and c else None
        said += wrong(
            (near(cutoff, 30, 40), f"channel {i} has its corner at {cutoff and round(cutoff)} Hz"),
            (near(r, 19_700, 20_300), f"`r_in[{i}]` sets the gain and was changed"),
        )
    return said


def slower_charge(before, after):
    r = after.value("r_prog")
    return wrong((near(r and 1100 / r, 0.225, 0.275), f"the charge current is {r and round(1100 / r * 1000)} mA"))


# ---- add ---------------------------------------------------------------------------------------------------


def new(before, after, component):
    return [p for p in after.of(component) if p not in before.parts]


def power_led(before, after):
    lamps = new(before, after, "LtstC191kgkt")
    if len(lamps) != 1:
        return [f"{len(lamps)} new green LEDs"]
    anode, cathode = f"{lamps[0]}.anode", f"{lamps[0]}.cathode"
    high = after.between("Resistor", V3, anode) if after.joined(cathode, GND) else []
    low = after.between("Resistor", cathode, GND) if after.joined(anode, V3) else []
    r = after.value((high + low)[0]) if high or low else None
    return wrong(
        (r, "the LED and one resistor do not lie between 3.3 V and ground"),
        (not r or near(r, 390, 1300), f"with {r} Ω the current is not 1 mA to 3 mA"),
    )


def second_sensor(before, after):
    found = new(before, after, "Tmp1075")
    if len(found) != 1:
        return [f"{len(found)} new TMP1075"]
    u = found[0]
    caps = [c for c in after.between("Capacitor", V3, GND) if c not in before.parts and near(after.value(c), 0.9e-7, 1.1e-6)]
    return wrong(
        (after.joined(f"{u}.pwr.vcc", V3) and after.joined(f"{u}.pwr.gnd", GND), "its supply is not 3.3 V"),
        (after.joined(f"{u}.i2c.sda", "sensor.sda") and after.joined(f"{u}.i2c.scl", "sensor.scl"), "it is not on the bus"),
        (after.joined(f"{u}.a0", V3) and after.joined(f"{u}.a1", f"{u}.a2", GND), "its address is not 0x49"),
        (caps, "it has no decoupling capacitor"),
        (not caps or min(after.apart(c, u) for c in caps) <= 6, "its capacitor is more than 6 mm away"),
    )


def i2c_header(before, after):
    found = new(before, after, "PinHeader")
    if len(found) != 1:
        return [f"{len(found)} new pin headers"]
    right = all(after.joined(f"{found[0]}.pin[{i}]", net) for i, net in enumerate((GND, V3, "sensor.sda", "sensor.scl")))
    order = [after.net(f"{found[0]}.pin[{i}]") for i in range(4)]
    return wrong((right, f"its pins carry {order}"), (after.at(found[0]), "it is not on the board"))


# ---- repair ------------------------------------------------------------------------------------------------


def both_pulled_up(before, after):
    said = []
    for line in ("sda", "scl"):
        up = after.between("Resistor", V3, f"sensor.{line}")
        said += wrong(
            (len(up) == 1, f"{len(up)} pull-ups on {line}"),
            (all(near(after.value(r), 1_000, 10_200) for r in up), f"the pull-up of {line} is no usual one"),
        )
    return said


def cap_holds(before, after):
    text = after.param("c_in", "v_rated") or ""
    volts = [float(w) for w in text.replace("V", " ").split() if w.replace(".", "", 1).isdigit()]
    return wrong(
        (volts and min(volts) >= 6.3, f"`c_in` is rated {text or 'nothing'}"),
        (after.joined("c_in.a", V5) and after.joined("c_in.b", GND), "`c_in` is not on the 5 V any more"),
        (near(after.value("c_in"), 0.9e-6, 1.1e-6), "`c_in` is not 1 µF any more"),
    )


def on_the_board(before, after):
    at = after.at("j_out")
    return wrong(
        (at and near(at[0], 38, 44.8) and near(at[1], 7, 11), f"the header is at {at}"),
        (after.at("j_usb") == before.at("j_usb"), "the USB connector was moved"),
    )


def both_cc(before, after):
    return wrong(
        *(
            (after.between("Resistor", f"j_usb.pin[{cc}]", GND), f"{cc} has no resistor to ground")
            for cc in ("Cc1", "Cc2")
        ),
        (not after.joined("j_usb.pin[Cc1]", "j_usb.pin[Cc2]"), "CC1 and CC2 are joined"),
        (all(near(after.value(f"r_cc[{i}]"), 5_000, 5_200) for i in range(2)), "the resistors are not 5.1 kΩ"),
    )


def compiles(before, after):
    return wrong(
        (after.joined("led_done.cathode", "r_done.a") and after.joined("r_done.b", "charger.stdby"), "the green LED is not at STDBY"),
        (near(after.value("c_bat"), 9e-6, 11e-6) and after.joined("c_bat.a", "charger.bat"), "the capacitor of the cell is not 10 µF at `bat`"),
        (near(after.value("r_vcc"), 95, 105) and after.joined("r_vcc.b", "guard.vcc"), "`r_vcc` does not feed the DW01A"),
        (after.joined("r_vm.b", "charger.gnd"), "`r_vm` is not on ground"),
        (len(after.parts) == 20, f"the design has {len(after.parts)} parts, not 20"),
    )


# ---- swap --------------------------------------------------------------------------------------------------


def buyable(before, after):
    text = after.param("c_out", "v_rated") or ""
    return wrong(
        (near(after.value("c_out"), 9e-6, 11e-6), "`c_out` is not 10 µF"),
        ("10V" in text or "16V" in text or "25V" in text, f"`c_out` is rated {text}"),
        ("I0805" not in (after.param("c_out", "package") or ""), "`c_out` is still in 0805"),
    )


def none_in_0805(parts):
    """10 µF in 0805 is gone."""
    gone = lambda key: key.startswith(("CL21A106", "GRM21"))
    return {k: [o | {"stock": 0} for o in v] if gone(k) else v for k, v in parts.items()}


def red(before, after):
    kind = after.parts.get("led_tx", {}).get("component")
    return wrong(
        (kind == "LtstC191krkt", f"`led_tx` is a {kind}"),
        (after.joined("led_tx.cathode", "u.txd") and after.joined("led_tx.anode", "r_tx.b"), "`led_tx` is not wired as before"),
        (after.parts.get("led_rx", {}).get("component") == "LtstC191krkt", "`led_rx` was changed"),
    )


# ---- place -------------------------------------------------------------------------------------------------


def swapped(before, after):
    said = []
    for a, b in (("j_power", "j_bus"), ("j_bus", "j_power")):
        now, then = after.at(a), before.at(b)
        said += wrong((now and then and abs(now[0] - then[0]) + abs(now[1] - then[1]) <= 1, f"`{a}` is at {now}, not where `{b}` was"))
    return said


def shorter(before, after):
    text = (after.lock.parent / LAYOUT).read_text()
    ends = [p[0] for p in map(after.at, after.places)]
    at = after.at("j_out")
    return wrong(
        ("44mm" in text.replace(" ", ""), "the outline is not 44 mm long"),
        (at and near(at[0], 40.5, 41.5), f"the header is at {at}, not 3 mm from the end"),
        (max(ends) < 44, "a part lies outside"),
    )


def close_cap(before, after):
    apart = after.apart("c_sensor", "sensor")
    return wrong((apart <= 3.2, f"the capacitor is {apart:.1f} mm from the sensor"))


# ---- route -------------------------------------------------------------------------------------------------


def wide_supply(before, after):
    supply = after.nets[after.net(V5)] | after.nets[after.net(V3)]
    ends = lambda name: [e.split("#")[0] for e in name.split(" -> ")]
    thin = sorted(name for name, widths in after.tracks().items() if set(ends(name)) & supply and widths and max(widths) < 0.5)
    any_there = any(set(ends(name)) & supply for name in after.tracks())
    return wrong((any_there, "the supply has no tracks"), (not thin, f"thinner than 0.5 mm: {', '.join(thin[:4])}"))


def all_routed(before, after):
    open_ = [r["finding"]["code"] for r in after.ready["blocks"] if r["cause"] in ("open", "unrouted")]
    return wrong((not open_, "nets are open"), (len(after.tracks()) >= 30, f"only {len(after.tracks())} routes are pinned"))


# ---- variant -----------------------------------------------------------------------------------------------


def plain_variant(before, after):
    contexts = after.contexts["contexts"]
    lamps = [p for p in ("led_tx", "led_rx", "r_tx", "r_rx") if p not in after.parts]
    if "Plain" not in contexts:
        return [f"there is no context `Plain`, only {contexts}"]
    plain = after.other["Plain"]
    sold = {line["component"] for line in plain["bom"]}
    of_1k = [line for line in plain["bom"] if line["component"] == "Resistor" and "1kΩ" in (line["value"] or "").split()]
    return wrong(
        (after.contexts["context"] == "Series", "the project builds another context by default now"),
        (not lamps, f"the usual board lost {', '.join(lamps)}"),
        (len(after.bom) == len(before.bom), "the parts list of the usual board changed"),
        (not any(c.startswith("Ltst") for c in sold), "`Plain` still has LEDs"),
        (not of_1k, "`Plain` still has the resistors of the LEDs"),
        (len(sold) >= 7, "`Plain` lacks more than the LEDs"),
        (plain["ready"], f"`Plain` is not ready: {', '.join(plain['blocks'])}"),
    )


# ---- a whole board -----------------------------------------------------------------------------------------


def regulator_board(before, after):
    ldos, headers = after.of("Ap2112k33"), after.of("PinHeader")
    if len(ldos) != 1 or len(headers) != 2:
        return [f"{len(ldos)} regulators and {len(headers)} pin headers"]
    u = ldos[0]
    vin, vout, gnd = (after.net(f"{u}.{p}") for p in ("vin", "vout", "gnd"))
    carried = {frozenset(after.net(f"{h}.pin[{i}]") for i in range(2)) for h in headers}
    caps = lambda rail: [c for c in after.between("Capacitor", rail, gnd) if near(after.value(c), 0.9e-6, 25e-6)]
    lamps = [d for d in after.of("LtstC191kgkt") + after.of("LtstC191krkt")]
    lit = lamps and (
        (after.net(f"{lamps[0]}.cathode") == gnd and after.between("Resistor", vout, f"{lamps[0]}.anode"))
        or (after.net(f"{lamps[0]}.anode") == vout and after.between("Resistor", f"{lamps[0]}.cathode", gnd))
    )
    xs, ys = zip(*(after.at(p) for p in after.places))
    return wrong(
        (carried == {frozenset((vin, gnd)), frozenset((vout, gnd))}, "the headers do not carry the input and the output with ground"),
        (after.net(f"{u}.en") == vin, "the regulator is not enabled"),
        (caps(vin) and caps(vout), "a capacitor at the input or the output is missing"),
        (lit, "there is no LED with a resistor on 3.3 V"),
        (max(xs) - min(xs) <= 30 and max(ys) - min(ys) <= 20, "the parts take more than 30 mm x 20 mm"),
        (after.bom and all(l["sku"] for l in after.bom if l["component"] != "PinHeader"), "a part has no order number"),
    )


BOARD_MAIN = """\
use std::units::*
use std::electrical::*
use std::design::*
use std::passive::{Resistor, Capacitor}
use std::connector::PinHeader
use std::package::*
use std::parts::{Ap2112k33, LtstC191kgkt}

board Main() {
  net vin is Supply { voltage: 5V ± 5% }
  net v3 is Supply
  net gnd is Return

  let j_in = PinHeader(n: 2, i_rated: 1A) { pin: [vin, gnd] }
  let ldo = Ap2112k33() { vin: vin, vout: v3, gnd: gnd, en: vin }
  let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0603)) { a: vin, b: gnd }
  let c_out = Capacitor(value: 1µF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0603)) { a: v3, b: gnd }
  let led = LtstC191kgkt() { cathode: gnd }
  let r_led = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: v3, b: led.anode }
  let j_out = PinHeader(n: 2, i_rated: 1A) { pin: [v3, gnd] }
}
"""
BOARD_LAYOUT = """\
board_outline(rect(30mm, 20mm, at: (15mm, 10mm)), radius: 1mm)
place(j_in, at: (3mm, 10mm))
place(ldo, at: (13mm, 10mm))
near(c_in, ldo.vin, max: 2mm)
near(c_out, ldo.vout, max: 2mm)
place(led, at: (21mm, 14mm))
near(r_led, led.anode, max: 3mm)
place(j_out, at: (27mm, 10mm))
let gnd_bottom = zone(gnd, on: bottom)
route(all, width: 0.3mm, clearance: 0.15mm)
"""
BOARD_CONTEXTS = """\
use std::units::*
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
    smt(Jlcpcb, side: top, parts: all - [j_in, j_out]),
    hand(InHouse, parts: [j_in, j_out]),
  ]
}
"""

C_OUT = "let c_out = Capacitor(value: 10µF ± 10%, v_rated: >= 10V, dielectric: X5R, package: ChipCap(I0805))"
SHELL_LED = "let led_tx = LtstC191kgkt() { cathode: tx }"
I2C = "let r_i2c: [Resistor; 2] = Resistor(value: 4.7kΩ ± 1%, package: Chip(I0402)) { a: v3, b: [sda, scl] }"
ONE_I2C = "let r_i2c = Resistor(value: 4.7kΩ ± 1%, package: Chip(I0402)) { a: v3, b: sda }"
PURPOSES = "purpose(r_i2c[0], PullUp(sda))\n  purpose(r_i2c[1], PullUp(scl))"
R_CC = "a: [j_usb.pin[Cc1], j_usb.pin[Cc2]], b: gnd"
C_BAT = "let c_bat = Capacitor(value: 10µF ± 10%"

TASKS = [
    Task(
        "value-led", "change", "usb-uart",
        "The two LEDs are too bright. Change their series resistors to 2.2 kΩ.",
        dim_leds,
        [
            edit(MAIN, "let r_tx = Resistor(value: 1kΩ", "let r_tx = Resistor(value: 2.2kΩ"),
            edit(MAIN, "let r_rx = Resistor(value: 1kΩ", "let r_rx = Resistor(value: 2.2kΩ"),
        ],
        touches=("r_tx", "r_rx"),
    ),
    Task(
        "value-cutoff", "change", "audio-amp",
        "The high-pass at the two inputs lets too much hum through. Move its corner frequency from 17 Hz to about 35 Hz on both channels, "
        "without changing the gain.",
        higher_cutoff,
        [edit(MAIN, "Capacitor(value: 470nF ± 10%", "Capacitor(value: 220nF ± 10%")],
        touches=("c_in",),
    ),
    Task(
        "value-charge", "change", "li-charger",
        "The new cell is smaller: set the charger to a nominal 250 mA instead of 500 mA. A usual resistor value within 10 % of that is fine.",
        slower_charge,
        [edit(MAIN, "let r_prog = Resistor(value: 2.2kΩ", "let r_prog = Resistor(value: 4.7kΩ")],
        touches=("r_prog",),
    ),
    Task(
        "add-led", "add", "usb-uart",
        "Add a green LED that is lit whenever the 3.3 V are there, with 1 mA to 3 mA through it. JLCPCB assembles it with the other parts.",
        power_led,
        [
            edit(
                MAIN, "  let j_out = PinHeader",
                "  let led_on = LtstC191kgkt() { cathode: gnd }\n"
                "  let r_on = Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: v3, b: led_on.anode }\n\n  let j_out = PinHeader",
            ),
            edit(LAYOUT, "place(j_out,", "place(led_on, at: (28mm, 15.5mm))\nnear(r_on, led_on.anode, max: 3mm)\nplace(j_out,"),
        ],
    ),
    Task(
        "add-sensor", "add", "wifi-sensor",
        "Add a second temperature sensor to the I2C bus: a TMP1075 at address 0x49, supplied with 3.3 V, with its decoupling capacitor close "
        "to it. Its alert output is not used.",
        second_sensor,
        [
            edit(MAIN, "use std::parts::{Ap2112k33,", "use std::iface::I2C\nuse std::parts::{Tmp1075, Ap2112k33,"),
            edit(
                MAIN, "  let led = LtstC191kgkt()",
                "  let sensor_2 = Tmp1075() {\n    pwr: Power { vcc: v3, gnd: gnd }, i2c: I2C { sda: sda, scl: scl, speed: 100kHz },\n"
                "    a0: v3, a1: gnd, a2: gnd, alert: nc,\n  }\n"
                "  let c_sensor_2 = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0402)) "
                "{ a: v3, b: gnd }\n  purpose(c_sensor_2, Decoupling(sensor_2.pwr.vcc))\n\n  let led = LtstC191kgkt()",
            ),
            edit(LAYOUT, "place(led, at:", "place(sensor_2, at: (6mm, 21.5mm))\nnear(c_sensor_2, sensor_2.pwr.vcc, max: 3mm)\nplace(led, at:"),
        ],
    ),
    Task(
        "add-header", "add", "wifi-sensor",
        "Bring the I2C bus out on a pin header with four pins, in this order: ground, 3.3 V, SDA, SCL. We solder it by hand.",
        i2c_header,
        [
            edit(MAIN, "use std::connector::UsbCPin", "use std::connector::{PinHeader, UsbCPin}"),
            edit(MAIN, "  let led = LtstC191kgkt()", "  let j_i2c = PinHeader(n: 4, i_rated: 1A) { pin: [gnd, v3, sda, scl] }\n\n  let led = LtstC191kgkt()"),
            edit(LAYOUT, "place(led, at:", "place(j_i2c, at: (3mm, 21mm))\nplace(led, at:"),
            edit(CONTEXTS, "parts: all - hole),", "parts: all - hole - [j_i2c]),\n    hand(InHouse, parts: [j_i2c]),"),
        ],
    ),
    Task(
        "fix-bus", "repair", "wifi-sensor",
        "The firmware cannot talk to the humidity sensor: SCL never goes high. Find out why and repair it.",
        both_pulled_up,
        [
            edit(MAIN, ONE_I2C, I2C),
            edit(MAIN, "purpose(r_i2c, PullUp(sda))", PURPOSES),
            edit(LAYOUT, "place(r_i2c, at: (8mm, 14mm))", "place(r_i2c, at: [(8mm, 14mm), (8mm, 12.5mm)])"),
        ],
        seed=[
            (MAIN, I2C, ONE_I2C),
            (MAIN, PURPOSES, "purpose(r_i2c, PullUp(sda))"),
            (LAYOUT, "place(r_i2c, at: [(8mm, 14mm), (8mm, 12.5mm)])", "place(r_i2c, at: (8mm, 14mm))"),
        ],
        touches=("r_i2c",),
    ),
    Task(
        "fix-rating", "repair", "usb-uart",
        "Somebody changed a capacitor, and since then the checks complain. Repair it.",
        cap_holds,
        [edit(MAIN, "v_rated: 4V", "v_rated: >= 16V")],
        seed=[(MAIN, "let c_in = Capacitor(value: 1µF ± 10%, v_rated: >= 16V", "let c_in = Capacitor(value: 1µF ± 10%, v_rated: 4V")],
        touches=("c_in",),
    ),
    Task(
        "fix-edge", "repair", "usb-uart",
        "The pin header hangs over the end of the board. The board keeps its size; put the header where it belongs.",
        on_the_board,
        [edit(LAYOUT, "place(j_out, at: (46.5mm, 9mm))", "place(j_out, at: (43mm, 9mm))")],
        seed=[(LAYOUT, "place(j_out, at: (43mm, 9mm))", "place(j_out, at: (46.5mm, 9mm))")],
    ),
    Task(
        "fix-cc", "repair", "usb-uart",
        "With a USB-C to USB-C cable the board gets power only when the plug is in one way round. Find out why and repair it.",
        both_cc,
        [edit(MAIN, "a: [j_usb.pin[Cc1], j_usb.pin[Cc1]], b: gnd", R_CC)],
        seed=[(MAIN, R_CC, "a: [j_usb.pin[Cc1], j_usb.pin[Cc1]], b: gnd")],
        touches=("r_cc", "j_usb.pin[Cc1]", "j_usb.pin[Cc2]"),
    ),
    Task(
        "fix-source", "repair", "li-charger",
        "The project does not compile any more after a careless edit. Repair the source; the circuit shall be what it was.",
        compiles,
        [
            edit(MAIN, "Resitor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: led_done", "Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: led_done"),
            edit(MAIN, "let c_bat = Capacitor(value: 10uF +- 10%", C_BAT),
            edit(MAIN, "{ a: bat, b: guard.vdd }", "{ a: bat, b: guard.vcc }"),
        ],
        seed=[
            (MAIN, "Resistor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: led_done", "Resitor(value: 1kΩ ± 1%, package: Chip(I0402)) { a: led_done"),
            (MAIN, C_BAT, "let c_bat = Capacitor(value: 10uF +- 10%"),
            (MAIN, "{ a: bat, b: guard.vcc }", "{ a: bat, b: guard.vdd }"),
        ],
        compared=False,
    ),
    Task(
        "swap-stock", "swap", "usb-uart",
        "The 10 µF capacitor at the output of the regulator cannot be bought in 0805 any more, from no maker. Take one with the same "
        "capacitance for at least 10 V that is in stock.",
        buyable,
        [edit(MAIN, C_OUT, C_OUT.replace("I0805", "I0603"))],
        offers=none_in_0805,
        touches=("c_out",),
    ),
    Task(
        "swap-red", "swap", "usb-uart",
        "Make the LED for the transmit line (`led_tx`) red like the other one.",
        red,
        [edit(MAIN, SHELL_LED, SHELL_LED.replace("LtstC191kgkt", "LtstC191krkt")), edit(MAIN, ", LtstC191kgkt}", "}")],
        touches=("led_tx",),
    ),
    Task(
        "place-swap", "place", "rs485-io",
        "The housing has its holes the other way round: exchange the places of the two screw terminals at the left, power and bus.",
        swapped,
        [
            edit(LAYOUT, "place(j_power, at: (6mm, 27mm)", "place(j_power, at: (6mm, 13mm)"),
            edit(LAYOUT, "place(j_bus, at: (6mm, 13mm)", "place(j_bus, at: (6mm, 27mm)"),
        ],
    ),
    Task(
        "place-shorter", "place", "usb-uart",
        "The board must become 2 mm shorter: 44 mm x 18 mm, cut at the end with the pin header. The header keeps its 3 mm to that end.",
        shorter,
        [
            edit(LAYOUT, "rect(46mm, 18mm, at: (23mm, 9mm))", "rect(44mm, 18mm, at: (22mm, 9mm))"),
            edit(LAYOUT, "place(j_out, at: (43mm, 9mm))", "place(j_out, at: (41mm, 9mm))"),
        ],
    ),
    Task(
        "place-near", "place", "wifi-sensor",
        "The decoupling capacitor of the humidity sensor lies far away from it. Bring it to within 3 mm of the sensor.",
        close_cap,
        [edit(LAYOUT, "place(c_sensor, at: (12mm, 20mm))", "near(c_sensor, sensor.vdd, max: 2mm)")],
        seed=[(LAYOUT, "near(c_sensor, sensor.vdd, max: 2mm)", "place(c_sensor, at: (12mm, 20mm))")],
    ),
    Task(
        "route-width", "route", "usb-uart",
        "The tracks of the 5 V and the 3.3 V supply are too thin. Make them 0.5 mm wide.",
        wide_supply,
        [edit(LAYOUT, "route([vbus, v3], width: 0.3mm", "route([vbus, v3], width: 0.5mm")],
    ),
    Task(
        "route-open", "route", "usb-uart",
        "The board is not routed completely. Route what is open, with tracks of 0.2 mm and 0.15 mm clearance.",
        all_routed,
        [edit(LAYOUT, "route([vbus, v3], width", "route(all, width: 0.2mm, clearance: 0.15mm)\nroute([vbus, v3], width")],
        seed=[(LAYOUT, "route(all, width: 0.2mm, clearance: 0.15mm)\n", "")],
    ),
    Task(
        "variant-plain", "variant", "usb-uart",
        "We also want a cheaper version of the same board without the two LEDs and their resistors. Add it as a context named `Plain`, for the "
        "same fab and quantity. The usual version stays as it is and stays the default.",
        plain_variant,
        [
            edit(
                CONTEXTS, "/// Ten boards from JLCPCB",
                "/// Without the lights.\ncontext Plain extends Series {\n  override led_tx { fitted: false }\n  override led_rx { fitted: false }\n"
                "  override r_tx { fitted: false }\n  override r_rx { fitted: false }\n}\n\n/// Ten boards from JLCPCB",
            )
        ],
        contexts=("Series", "Plain"),
    ),
    Task(
        "board-regulator", "board", "new",
        "Design a small board from nothing: 5 V come in on a pin header with two pins, an AP2112K makes 3.3 V of them, with its capacitors, a "
        "green LED shows the 3.3 V, and they go out with ground on a second pin header with two pins. Two layers, at most 30 mm x 20 mm. Ten "
        "boards are ordered from JLCPCB, assembled there on the top side; we solder the headers by hand. Name the context `Series`.",
        regulator_board,
        [write(MAIN, BOARD_MAIN), write(LAYOUT, BOARD_LAYOUT), write(CONTEXTS, BOARD_CONTEXTS),
         edit("zap.toml", "[package]", 'default_context = "Series"\n\n[package]')],
        compared=False,
    ),
]


def by_name(names):
    known = {t.name: t for t in TASKS}
    if missing := [n for n in names if n not in known]:
        raise SystemExit(f"no task {', '.join(missing)} (there are: {', '.join(known)})")
    return [known[n] for n in names] or TASKS


def snapshot(parts, task):
    return task.offers(parts) if task.offers else parts


def read_offers(path):
    return json.loads(path.read_text())
