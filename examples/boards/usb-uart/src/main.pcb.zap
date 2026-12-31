// A stick: plug at the left, pins at the right end.
board_outline(rect(46mm, 18mm, at: (23mm, 9mm)), radius: 1mm)
place(j_usb, at: (3.7mm, 9mm), rot: 270deg)
place(r_cc, at: [(10.3mm, 14mm), (10.3mm, 4mm)])
// Turned so that the halves of the pair leave it in the order in which they reach the converter.
place(esd, at: (13mm, 9mm), rot: 270deg)
place(ldo, at: (15mm, 14.5mm))
near(c_in, ldo.vin, max: 2mm)
near(c_out, ldo.vout, max: 2mm)
place(u, at: (24mm, 8mm), rot: 90deg)
place(q_en, at: (34mm, 12.5mm))
place(q_boot, at: (34mm, 7.5mm))
near(r_en, q_en.base, max: 2mm)
near(r_boot, q_boot.base, max: 2mm)
place([led_tx, led_rx], at: [(35.5mm, 2.5mm), (28mm, 2.5mm)])
near(r_tx, led_tx.anode, max: 2mm)
near(r_rx, led_rx.anode, max: 2mm)
place(j_out, at: (43mm, 9mm))

let gnd_top = zone(gnd, on: top)
let gnd_bottom = zone(gnd, on: bottom)

// The pair is short, and full speed asks for little: side by side and no longer than needed.
let usb_p = track([esd.io1, u.dp], width: 0.2mm, clearance: 0.15mm)
let usb_m = track([esd.io2, u.dm], width: 0.2mm, clearance: 0.15mm)
bundle([usb_p, usb_m], spacing: 0.2mm)

route(all, width: 0.2mm, clearance: 0.15mm)
route([vbus, v3], width: 0.3mm, clearance: 0.15mm)
