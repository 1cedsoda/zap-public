// The antenna at the top edge, USB at the right, the sensor in the far corner from what gets warm.
board_outline(rect(46mm, 36mm, at: (23mm, 18mm)), radius: 1.5mm)
place(hole, at: [(3.5mm, 3.5mm), (42.5mm, 3.5mm)])

place(mcu, at: (23mm, 26mm))
// Nothing conducts beside, under or over the antenna (datasheet, "PCB layout recommendations").
let antenna = keepout(rect(46mm, 6mm, at: (23mm, 33mm)), of: copper)
near(c_mcu, mcu.pwr.vcc, max: 2mm)
near(c_burst, mcu.pwr.vcc, max: 6mm)
near(r_en, mcu.en, max: 4mm)
near(c_en, mcu.en, max: 4mm)
near(r_strap[0], mcu.io8, max: 3mm)
near(r_strap[1], mcu.io2, max: 3mm)

place(j_usb, at: (42.3mm, 12mm), rot: 90deg)
place(r_cc, at: [(35.7mm, 17mm), (35.7mm, 7mm)])
place(esd, at: (33mm, 12mm), rot: 270deg)
place(ldo, at: (27mm, 6mm), rot: 180deg)
near(c_in, ldo.vin, max: 2mm)
near(c_out, ldo.vout, max: 2mm)

place([s_reset, s_boot], at: [(11mm, 5mm), (19mm, 5mm)])
place(sensor, at: (3mm, 12mm))
near(c_sensor, sensor.vdd, max: 2mm)
// Only the lands of the sensor may be of copper under it.
keepout(rect(0.6mm, 1.5mm, at: (3mm, 12mm)), of: copper)
place(r_i2c, at: [(8mm, 14mm), (8mm, 12.5mm)])
place(led, at: (35mm, 25mm))
near(r_led, led.anode, max: 3mm)

let gnd_top = zone(gnd, on: top)
let gnd_bottom = zone(gnd, on: bottom)

let usb_p = track([esd.io1, mcu.usb_p], width: 0.2mm, clearance: 0.15mm)
let usb_n = track([esd.io2, mcu.usb_n], width: 0.2mm, clearance: 0.15mm)
bundle([usb_p, usb_n], spacing: 0.2mm)
// The pair closes in the ground pin of the protection, which goes straight down.
let esd_gnd = track([esd.gnd], width: 0.3mm, clearance: 0.15mm, path: [via(id: "v", at: rel(esd, (0mm, 0mm)))])

route(all, width: 0.2mm, clearance: 0.15mm)
route([vbus, v3], width: 0.4mm, clearance: 0.15mm)
