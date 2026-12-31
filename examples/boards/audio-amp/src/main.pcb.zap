// USB-C and the inputs on the left, the speakers on the right.
board_outline(rect(62mm, 40mm, at: (31mm, 20mm)), radius: 2mm)
place(hole, at: [(3.5mm, 3.5mm), (58.5mm, 3.5mm), (3.5mm, 36.5mm), (58.5mm, 36.5mm)])

place(j_usb, at: (3.7mm, 13mm), rot: 270deg)
place(r_cc, at: [(11mm, 17mm), (11mm, 9mm)])
place(j_line, at: (3mm, 26mm))
place(amp, at: (32mm, 20mm))
place(c_bulk, at: (22mm, 9mm))
// The supply pins are 4 and 6 on the left, 13 on the right.
place(c_pvdd, at: [(27mm, 21.5mm), (37mm, 20.5mm)], rot: 180deg)
place(c_vdd, at: (27mm, 18mm), rot: 180deg)
place(c_ref, at: (27mm, 14.5mm))
place(r_in, at: [(22mm, 21mm), (22mm, 26mm)])
place(c_in, at: [(18mm, 21mm), (18mm, 26mm)])
place(fb, at: [(43mm, 24.5mm), (43mm, 22mm), (43mm, 18mm), (43mm, 15.5mm)])
place(j_left, at: (55mm, 27mm), rot: 90deg)
place(j_right, at: (55mm, 13mm), rot: 90deg)
place(r_led, at: (12mm, 4mm))
place(led, at: (15.5mm, 4mm))

let gnd_top = zone(gnd, on: top)
let gnd_bottom = zone(gnd, on: bottom)

route(all, width: 0.2mm, clearance: 0.15mm)
route(vbus, width: 0.8mm, clearance: 0.15mm)
route([amp.left.p, amp.left.n, amp.right.p, amp.right.n], width: 0.6mm, clearance: 0.2mm)
