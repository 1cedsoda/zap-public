// USB on the left, the controller in the middle, the radio on the right with its socket at the edge.
use std::si::*

board_outline(rect(72mm, 34mm, at: (36mm, 17mm)), radius: 2mm)
place(hole, at: [(14mm, 3.5mm), (14mm, 30.5mm), (68.5mm, 3.5mm), (68.5mm, 30.5mm)])

place(j_usb, at: (3.7mm, 17mm), rot: 270deg)
place(r_cc, at: [(10.5mm, 21.5mm), (10.5mm, 12.5mm)])
place(esd, at: (13mm, 17mm), rot: 90deg)
place(r_usb, at: [(20mm, 17.6mm), (20mm, 18.8mm)])
place(ldo, at: (19mm, 25mm))
place(c_in, at: (15.5mm, 25mm), rot: 90deg)
place(c_out, at: (22.7mm, 25mm), rot: 90deg)

// The supply pins of the controller lie around it, and `mcu.pwr.vcc` is all of them: each capacitor is placed at its pin by hand.
place(mcu, at: (30mm, 17mm), rot: 90deg)
place(c_mcu, at: [
  (27.4mm, 11.9mm), (31mm, 11.9mm), (36.2mm, 17.4mm), (31mm, 22.1mm), (27.4mm, 22.1mm), (22.6mm, 17.2mm), (24.7mm, 17.2mm),
  (24.7mm, 21mm),
], rot: [270deg, 270deg, 0deg, 90deg, 90deg, 0deg, 180deg, 180deg])
place(c_dvdd, at: [(35.2mm, 18.5mm), (24.7mm, 16.2mm)], rot: [0deg, 180deg])
place(c_reg, at: (24.7mm, 20mm), rot: 180deg)
place(c_core, at: (24.7mm, 19mm), rot: 180deg)

place(flash, at: (23.5mm, 8mm))
near(c_flash, flash.pwr.vcc, max: 2mm)
place(s_boot, at: (36mm, 5mm))
place(r_boot, at: (31mm, 5mm))

place(y, at: (39mm, 14.6mm), rot: 90deg)
place(r_y, at: (36mm, 15.8mm))
near(c_y[0], y.a, max: 2mm)
near(c_y[1], y.b, max: 2mm)

place(radio, at: (51mm, 17mm), rot: 180deg)
near(c_radio, radio.pwr.vcc, max: 2mm)
near(c_burst, radio.pwr.vcc, max: 5mm)
place(r_ant, at: (61.5mm, 10mm))
place(j_ant, at: (66mm, 10mm), rot: 270deg)
keepout(rect(2mm, 1.9mm, at: (66mm, 10mm)), on: [top], of: copper)

place(led, at: (33mm, 30mm))
place(r_led, at: (33mm, 27.5mm))
place(j_debug, at: (24mm, 30.5mm), rot: 90deg)

// The pad under the controller carries its heat and its only ground into the planes.
gen {
  for i in 0..4 {
    let slug = track([mcu.pwr.gnd], path: [
      via(id: "v", at: rel(mcu, (if i < 2 then -0.9mm else 0.9mm, if rem(i, 2) == 0 then -0.9mm else 0.9mm))),
    ])
  }
}
let gnd_top = zone(gnd, on: top)
let gnd_plane = zone(gnd, on: inner(1))
let v3_plane = zone(v3, on: inner(2))
let gnd_bottom = zone(gnd, on: bottom)

let coax = impedance_profile(single: 50Ω ± 10%, on: [top], reference: gnd)
let usb = impedance_profile(diff: 90Ω ± 10%, on: [top], reference: gnd, gap: 0.2mm)

route(all, width: 0.15mm, clearance: 0.12mm)
route(vbus, width: 0.5mm, clearance: 0.15mm)
route(v3, width: 0.25mm, clearance: 0.12mm)
route([radio.ant, j_ant.sig], profile: coax)
