// Input on the left, output on the right; the loop of the switch, the diode and the input capacitors is kept small.
board_outline(rect(58mm, 34mm, at: (29mm, 17mm)), radius: 2mm)
place(hole, at: [(3.5mm, 3.5mm), (54.5mm, 3.5mm), (3.5mm, 30.5mm), (54.5mm, 30.5mm)])

place(j_in, at: (6mm, 17mm), rot: 270deg)
place(u, at: (23mm, 17mm))
place(c_in, at: [(14mm, 19mm), (17mm, 19mm)], rot: 270deg)
place(d, at: (30mm, 16.5mm), rot: 270deg)
place(l, at: (36mm, 21mm))
place(c_out, at: [(42mm, 19mm), (45mm, 19mm)], rot: 270deg)
place(j_out, at: (52mm, 17mm), rot: 90deg)

// The small parts go to the pins they serve; the solver finds their places.
place(c_boot, at: (23mm, 20.8mm))
place(c_hf, at: (18.8mm, 18.2mm), rot: 270deg)
near(c_ss, u.ss, max: 3mm)
near(r_en1, u.en, max: 5mm)
near(r_en2, u.en, max: 5mm)
near(r_top, u.vsense, max: 5mm)
near(r_bottom, u.vsense, max: 3mm)
near(c_zero, u.comp, max: 4mm)
near(c_pole, u.comp, max: 4mm)
near(r_zero, c_zero, max: 2mm)
near(led, r_led, max: 2mm)
place(r_led, at: (40mm, 6mm))

let gnd_top = zone(gnd, on: top)
let gnd_bottom = zone(gnd, on: bottom)

route(all, width: 0.2mm, clearance: 0.15mm)
route([vin, v3, ph], width: 1.2mm, clearance: 0.2mm)
