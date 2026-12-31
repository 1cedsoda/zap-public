// USB-C on the left, the charger in the middle, cell and load on the right.
board_outline(rect(50mm, 28mm, at: (25mm, 14mm)), radius: 2mm)
place(hole, at: [(14mm, 3.5mm), (14mm, 24.5mm)])

place(j_usb, at: (3.7mm, 14mm), rot: 270deg)
place(r_cc, at: [(10.5mm, 18mm), (10.5mm, 10mm)])
place(charger, at: (21mm, 14mm))
place(c_in, at: (16mm, 11.5mm), rot: 90deg)
place(c_bat, at: (26mm, 10.5mm), rot: 270deg)
place(r_prog, at: (16.5mm, 15mm), rot: 90deg)
place(led_charge, at: (20mm, 24mm))
place(r_charge, at: (20mm, 21mm))
place(led_done, at: (25mm, 24mm))
place(r_done, at: (25mm, 21mm))

place(guard, at: (32mm, 20mm))
place(switch, at: (32mm, 14mm))
place(r_vcc, at: (36mm, 23mm))
place(c_vcc, at: (36mm, 20.5mm), rot: 90deg)
place(r_vm, at: (28.5mm, 17mm), rot: 90deg)
place(j_cell, at: (45mm, 20mm), rot: 90deg)
place(j_load, at: (44mm, 7mm), rot: 90deg)

let gnd_top = zone(gnd, on: top)
let gnd_bottom = zone(gnd, on: bottom)

route(all, width: 0.2mm, clearance: 0.15mm)
route([vbus, bat], width: 0.8mm, clearance: 0.15mm)
route(cell_n, width: 0.8mm, clearance: 0.15mm)
