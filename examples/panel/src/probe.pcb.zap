board_outline(rect(26mm, 16mm, at: (13mm, 8mm)), radius: 1mm)
place(j, at: (4mm, 8mm))
place(sensor, at: (19mm, 8mm))
place(c, at: (13.5mm, 11.5mm), rot: 90deg)

// 0.5 mm from the edge: the holes of a tab reach into the board, and the edge is broken off there.
let poured = rect(25mm, 15mm, at: (13mm, 8mm))
let gnd_top = zone(gnd, on: top, area: poured, clearance: 0.3mm)
let gnd_bottom = zone(gnd, on: bottom, area: poured, clearance: 0.3mm)
route(all)
