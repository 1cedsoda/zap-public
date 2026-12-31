// The board: a rectangle around every part (the mounting holes included) with rounded corners.
board_outline(fits(all, margin: 1mm), radius: 2mm)

// USB comes in at the left edge; power flows to the right into the MCU and the sensor.
place(j_usb, at: (5mm, 20mm), rot: 270deg)
place(r_cc1, at: (11mm, 29mm))
place(r_cc2, at: (11mm, 11mm))
place(esd, at: (12mm, 20mm), rot: 90deg)
place(fb, at: (15.5mm, 25mm))
place(tvs, at: (16mm, 20.5mm))
place(d_rev, at: (16mm, 16mm))
place(c_bulk, at: (17mm, 11mm), rot: 90deg)
place(ldo, at: (24mm, 20mm))
place(c_in, at: (20.5mm, 19.5mm), rot: 90deg)
place(c_out, at: (27.5mm, 19.5mm), rot: 90deg)
place(mcu, at: (37mm, 20mm), rot: 90deg)
place(c_core, at: (31mm, 24mm), rot: 90deg)
place(flash, at: (25mm, 30mm))
place(y1, at: (37mm, 12mm))
place(l_a, at: (31mm, 27mm))
place(c_a, at: (31mm, 29.5mm))
place(r_in, at: (44mm, 15mm), rot: 90deg)
place(z_in, at: (47mm, 15mm))
place(sensor, at: (51mm, 22mm))
place(r_sda, at: (46mm, 26.5mm), locked: true)
place(bar, at: (34mm, 33mm))
place(j_uart, at: (50mm, 33mm), rot: 90deg)
place(hole, at: [(1mm, 4mm), (58mm, 4mm), (1mm, 37mm), (58mm, 37mm)])

// What the enclosure needs to know, on the board and in the fabrication drawing.
dimension(hole[0], hole[1], along: x, offset: -8mm)
dimension(hole[1], hole[3], along: y, offset: 8mm)
diameter_dimension(hole[2], toward: 315deg)

// Decoupling at the MCU pin it serves, the crystal's load capacitors at the crystal's pads. As in 0.3 anywhere within
// the bound is as good: without `prefer: any` they would come as close as they can, and their tracks before others.
place(c_mcu, rot: 90deg)
near(c_mcu, mcu.pwr.vcc, max: 2.5mm, prefer: any)
place(c_x1, rot: 90deg)
near(c_x1, y1.a, max: 2mm, prefer: any)
place(c_x2, rot: 90deg)
near(c_x2, y1.b, max: 2mm, prefer: any)

// The I2C pull-ups in a row, 2 mm apart, starting at the locked `r_sda`.
align([r_sda, r_scl], shape: column, pitch: 2mm)

// Ground pours on both sides, constructed from these lines every time the board is built. They end 0.5 mm from the edge:
// on a panel (`examples/panel`) the holes of a tab reach into the board, and the edge is broken off there.
let poured = fits(all, margin: 0.5mm)
let gnd_top = zone(gnd, on: top, area: poured, clearance: 0.3mm, connect: thermal(spoke: 0.3mm, gap: 0.25mm))
let gnd_bottom = zone(gnd, on: bottom, area: poured, clearance: 0.3mm, connect: thermal(spoke: 0.3mm, gap: 0.25mm))

// USB data as one pair: straight out of the ESD array and the MCU (the nodes move with the parts), routed as one
// bundle in between.
let usb_dp = track([esd.io1, mcu.usb.p], width: 0.2mm, clearance: 0.15mm, path: [
  node(id: "e", at: rel(esd.io1, (-1.6mm, 0mm))), auto(), node(id: "m", at: rel(mcu.usb.p, (0mm, 1.6mm))),
])
let usb_dn = track([esd.io2, mcu.usb.n], width: 0.2mm, clearance: 0.15mm, path: [
  node(id: "e", at: rel(esd.io2, (-1.6mm, 0mm))), auto(), node(id: "m", at: rel(mcu.usb.n, (0mm, 1.6mm))),
])
bundle([usb_dp, usb_dn], spacing: 0.2mm)
let usb_dp_in = track([j_usb.pin[Dp1], esd.io1], width: 0.2mm, clearance: 0.15mm)
let usb_dn_in = track([j_usb.pin[Dn1], esd.io2], width: 0.2mm, clearance: 0.15mm)

// Power, 0.5 mm wide: the receptacle through the bead, the diode and the bulk capacitor into the LDO.
let vbus_in_track = track([j_usb.pin[Vbus], esd.vbus, fb.a], width: 0.5mm)
let vbus_track = track([fb.b, tvs.cathode, d_rev.anode], width: 0.5mm)
let vin_track = track([d_rev.cathode, c_bulk.a, c_in.a, ldo.vin], width: 0.5mm)

// Everything else is left to the router; the 3.3 V rail is wider.
route(all, width: 0.2mm, clearance: 0.15mm)
route(v3, width: 0.4mm, clearance: 0.15mm)
