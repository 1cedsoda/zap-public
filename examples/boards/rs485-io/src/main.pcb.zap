// Power and bus come from the left, the contacts from the right. Parts that belong together are only told to stay close.
board_outline(rect(58mm, 40mm, at: (29mm, 20mm)), radius: 2mm)
place(hole, at: [(3.5mm, 3.5mm), (54.5mm, 3.5mm), (3.5mm, 36.5mm), (54.5mm, 36.5mm)])

place(j_power, at: (6mm, 27mm), rot: 270deg)
place(j_bus, at: (6mm, 13mm), rot: 270deg)
place(ldo, at: (17mm, 29mm))
near(c_in, ldo.vin, max: 2mm)
near(c_out, ldo.vout, max: 2mm)

place(phy, at: (24mm, 13mm), rot: 180deg)
place(tvs, at: (15.5mm, 13mm))
place(r_term, at: (15mm, 6mm))
place(j_term, at: (21mm, 5mm), rot: 90deg)
near(r_de, phy.de, max: 4mm)

place(mcu, at: (36mm, 20mm))
near(c_reset, mcu.nrst, max: 4mm)
place(j_debug, at: (34mm, 35mm), rot: 90deg)
place(led, at: (44mm, 35mm))
place(r_led, at: (44mm, 32.5mm))

place(j_in, at: (54mm, 20mm))
align(r_up, shape: column, pitch: 2.5mm)
place(r_up[0], at: (49.5mm, 23.75mm))
align(r_in, shape: column, pitch: 2.5mm)
place(r_in[0], at: (46.5mm, 23.75mm))
gen { for i in 0..4 { near(c_debounce[i], r_in[i].b, max: 2.5mm) } }

let gnd_top = zone(gnd, on: top)
let gnd_bottom = zone(gnd, on: bottom)

route(all, width: 0.2mm, clearance: 0.15mm)
route([v5, v3], width: 0.4mm, clearance: 0.15mm)
