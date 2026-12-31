// Logic on the left, the bus on the right. Under the transceiver no copper crosses: 6 mm are kept free from edge to edge.
board_outline(rect(60mm, 36mm, at: (30mm, 18mm)), radius: 2mm)
place(hole, at: [(3.5mm, 3.5mm), (56.5mm, 3.5mm), (3.5mm, 32.5mm), (56.5mm, 32.5mm)])

place(u, at: (24mm, 18mm))
let barrier = keepout(rect(6mm, 36mm, at: (24mm, 18mm)), of: copper)

place(j_logic, at: (5mm, 18mm))
place(c_logic, at: (17mm, 25mm))
place(c_side, at: (31mm, 25mm))
place(c_bulk, at: (35mm, 28mm), rot: 90deg)
place(j_bus, at: (54mm, 12mm), rot: 90deg)
place(j_power, at: (54mm, 24mm), rot: 90deg)
place(j_term, at: (41mm, 18mm))
place(r_h, at: (37mm, 10mm))
place(r_l, at: (41mm, 7mm))
place(c_mid, at: (36mm, 6mm))
place(led, at: (43mm, 31mm))
place(r_led, at: (40mm, 31mm))

let gnd_top = zone(gnd, on: top, area: rect(20.5mm, 36mm, at: (10.25mm, 18mm)))
let gnd_bottom = zone(gnd, on: bottom, area: rect(20.5mm, 36mm, at: (10.25mm, 18mm)))
let bus_top = zone(gnd_bus, on: top, area: rect(32.5mm, 36mm, at: (43.75mm, 18mm)))
let bus_bottom = zone(gnd_bus, on: bottom, area: rect(32.5mm, 36mm, at: (43.75mm, 18mm)))

route(all, width: 0.25mm, clearance: 0.2mm)
route(v_bus, width: 0.6mm, clearance: 0.2mm)
