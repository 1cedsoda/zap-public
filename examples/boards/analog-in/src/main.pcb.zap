board_outline(rect(46mm, 56mm, at: (23mm, 28mm)), radius: 2mm)
place(hole, at: [(3.5mm, 3.5mm), (42.5mm, 3.5mm), (3.5mm, 52.5mm), (42.5mm, 52.5mm)])
place(pair, at: axis(n: 4, pitch: 10mm, dir: -90deg, origin: (16mm, 43mm)))
place(j_out, at: (38mm, 28mm))
place(c_bulk, at: (33mm, 38mm))

let gnd_top = zone(gnd, on: top)
let gnd_bottom = zone(gnd, on: bottom)

route(all, width: 0.2mm, clearance: 0.15mm)
route(v3, width: 0.4mm, clearance: 0.15mm)
