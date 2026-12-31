// The bridge in the middle, its supply from below, the motor to the right.
place(u, at: (0mm, 0mm))
place(j_motor, at: (17mm, 0mm), rot: 90deg)
place(r_ilim, at: (-6mm, -2.5mm), rot: 90deg)
place(c_vm, at: (5.5mm, -4mm), rot: 270deg)
place(c_bulk, at: (0mm, -8mm))

route([out1, out2], width: 1.5mm, clearance: 0.2mm)
