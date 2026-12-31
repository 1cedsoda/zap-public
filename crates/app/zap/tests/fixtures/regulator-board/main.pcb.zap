board_outline(rect(40mm, 25mm, at: (20mm, 12.5mm)), radius: 1mm)

// USB-C at the left edge, power to the right, the sensor and its header at the right end.
place(j_usb, at: (3.7mm, 12.5mm), rot: 270deg)
place(r_cc1, at: (10mm, 17mm))
place(r_cc2, at: (10mm, 8mm))
place(ldo, at: (17mm, 12.5mm))
place(c_in, at: (13mm, 12.5mm), rot: 90deg)
place(c_out, at: (21mm, 12.5mm), rot: 90deg)
place(sensor, at: (28mm, 12.5mm))
place(c_sensor, rot: 90deg)
near(c_sensor, sensor.pwr.vcc, max: 2.5mm)
place(r_sda, at: (26mm, 6mm), rot: 90deg)
place(r_scl, at: (28mm, 6mm), rot: 90deg)
place(r_led, at: (17mm, 5mm))
place(led, at: (21mm, 5mm))
place(j_out, at: (37mm, 12.5mm))

let gnd_top = zone(gnd, on: top, clearance: 0.3mm, connect: thermal(spoke: 0.3mm, gap: 0.25mm))
let gnd_bottom = zone(gnd, on: bottom, clearance: 0.3mm, connect: thermal(spoke: 0.3mm, gap: 0.25mm))

route(all, width: 0.2mm, clearance: 0.15mm)
route(vbus, width: 0.5mm, clearance: 0.15mm)
route(v3, width: 0.4mm, clearance: 0.15mm)
