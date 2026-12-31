board_outline(rect(66mm, 52mm, at: (33mm, 26mm)), radius: 2mm)
place(hole, at: [(3.5mm, 3.5mm), (62.5mm, 3.5mm), (3.5mm, 48.5mm), (62.5mm, 48.5mm)])

place(ch, at: axis(n: 3, pitch: 17mm, origin: (16mm, 28mm)))
place(j_led, at: axis(n: 3, pitch: 17mm, origin: (16mm, 8mm)))
place(j_in, at: (16mm, 45mm), rot: 180deg)
place(c_bulk, at: (31mm, 44mm))
place(j_pwm, at: (47mm, 46mm), rot: 90deg)

let gnd_top = zone(gnd, on: top)
let gnd_bottom = zone(gnd, on: bottom)

route(all, width: 0.2mm, clearance: 0.15mm)
route(vin, width: 1.5mm, clearance: 0.2mm)
route(ch.anode + ch.cathode + ch.u.sw, width: 0.8mm, clearance: 0.2mm)
