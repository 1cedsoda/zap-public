board_outline(rect(54mm, 52mm, at: (27mm, 26mm)), radius: 2mm)
place(hole, at: [(3.5mm, 3.5mm), (50.5mm, 3.5mm), (3.5mm, 48.5mm), (50.5mm, 48.5mm)])

// Supply and logic on the left, the motors on the right.
place(j_supply, at: (6mm, 18mm), rot: 270deg)
place(j_logic, at: (3mm, 38mm))
place(ch, at: [(30mm, 38mm), (30mm, 14mm)])
place(r_led, at: (12mm, 6mm))
place(led, at: (16mm, 6mm))

let gnd_top = zone(gnd, on: top)
let gnd_bottom = zone(gnd, on: bottom)

route(all, width: 0.25mm, clearance: 0.2mm)
route(vm, width: 1.5mm, clearance: 0.2mm)
