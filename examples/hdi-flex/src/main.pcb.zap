// The rigid part with the MCU, 44 mm x 28 mm, and the tail to its right with the sensor at the end.
let main = rect(44mm, 28mm, at: (22mm, 14mm))
let tail = rect(36mm, 12mm, at: (62mm, 14mm))
board_outline(main + tail, radius: 1mm)

let rigid = stackup_region(main_stack, area: main)
match stack {
  // The flexible core lies between L3 and L4 of the rigid part, so the tail continues these two.
  RigidFlex => {
    let flex = stackup_region(
      Flex2(), area: tail, layers: {"L1": "L3", "L2": "L4"},
      stiffeners: [Stiffener { area: rect(15mm, 12mm, at: (72.5mm, 14mm)), thickness: 0.3mm }],
    )
    let elbow = bend(from: (54mm, 8mm), to: (54mm, 20mm), radius: 2mm, angle: 90deg)
    // Half way, as it is put into the housing.
    fold_state("inserted", angles: {"elbow": 45deg})
  }
  Rigid => { stackup_region(main_stack, area: tail) }
}

place(j_main, at: (3mm, 14mm))
place(ldo, at: (11mm, 21mm))
place(c_in, at: (8mm, 24.5mm))
place(c_out, at: (13.5mm, 24.5mm))
place(mcu, at: (25mm, 14mm))
place(flash, at: (38mm, 22mm))
place(y1, at: (13mm, 11mm))
place(c_x1, at: (13mm, 14mm))
place(c_x2, at: (13mm, 8mm))
place(c_mcu, at: [(22mm, 9mm), (28mm, 9mm), (22mm, 19mm), (28mm, 19mm)], side: bottom)
place(c_core, at: (25mm, 19mm), side: bottom)
place(r_sda, at: (38mm, 10mm))
place(r_scl, at: (38mm, 7mm))
place(sensor, at: (72mm, 14mm))
place(c_sensor, at: (77mm, 15.5mm), rot: 90deg)

// Ground on the first inner layer wherever the board is rigid, one microvia below the MCU.
let ground = zone(gnd, on: inner(1), area: match stack { RigidFlex => main, Rigid => main + tail })

// The supply of the sensor crosses the bend straight, on the flexible core's upper copper.
let v3_tail = track([r_sda.a, c_sensor.a], width: 0.3mm, clearance: 0.2mm, path: [
  auto(), via(id: "down", at: (41mm, 16mm), span: (top, inner(2))), node(id: "far", at: (62mm, 16mm)), auto(),
])
// Under the MCU a microvia reaches the ground plane; what crosses the board goes through, what crosses the tail lies on L3 and L4.
route(all, width: 0.12mm, clearance: 0.1mm, vias: [micro, through, buried])
route(v3, width: 0.2mm, clearance: 0.1mm, vias: [micro, through, buried])
