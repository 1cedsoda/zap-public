// The mains on the left, 5 V on the right. The middle contact of the relay sits between the pins of the coil: a slot goes
// around it on three sides.
let apart = union([
  slot(from: (40mm, 18mm), to: (54mm, 18mm), width: 1mm), slot(from: (54mm, 18mm), to: (54mm, 12mm), width: 1mm),
  slot(from: (54mm, 12mm), to: (40mm, 12mm), width: 1mm),
])
board_outline(rect(86mm, 56mm, at: (43mm, 28mm), radius: 2mm) - apart)
place(hole, at: [(4mm, 4mm), (82mm, 4mm), (4mm, 52mm), (82mm, 52mm)])

place(j_mains, at: (6mm, 38mm), rot: 270deg)
place(j_load, at: (6mm, 16mm), rot: 270deg)
place(fuse, at: (18mm, 49mm))
place(surge, at: (18mm, 34mm), rot: 90deg)
place(supply, at: (43mm, 42mm))
place(relay, at: (42mm, 15mm))

place(c_bulk, at: (68mm, 40mm))
place(d, at: (60mm, 15mm), rot: 90deg)
place(q, at: (66mm, 9mm))
place(r_gate, at: (71mm, 11mm))
place(r_off, at: (71mm, 7mm))
place(led, at: (66mm, 16mm))
place(r_led, at: (66mm, 20mm))
place(j_logic, at: (81mm, 26mm))

let gnd_top = zone(gnd, on: top, area: rect(26mm, 54mm, at: (72mm, 28mm)))
let gnd_bottom = zone(gnd, on: bottom, area: rect(26mm, 54mm, at: (72mm, 28mm)))

// Between the arms of the slot, on the mains side of the contacts, away from the coil. All of it on the bottom: 5 A are too
// much for the one via that a change of layer would get.
let to_contact = track([fuse.a, relay.com], width: 2.5mm, on: bottom, path: [
  auto(), node(id: "turn", at: (30mm, 15mm)), auto(),
])
route(all, width: 0.3mm, clearance: 0.2mm)
route([v5, relay.coil_b], width: 0.8mm, clearance: 0.2mm)
// 5 A in 1 oz for 12 K. How far they keep from each other and from the 5 V side follows from `mains` and `insulation`.
route([line, neutral, switched], width: 2.5mm)
route(fused, width: 1mm)
