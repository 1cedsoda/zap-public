// Schematic of {{project}}, made from the template `zap-doc:schematic`. This file is yours: change it as you like.
#import "@zap/doc:0.1.0": *

#let p = project(file => path("/out/typst/{{context}}/" + file))
#set text(lang: "en")

#show: report.with(p, title: [Schematic], paper: "a4")

// What the title block says, and how the canvases are cut. With `regions` you say what is on the sheets of a module:
//   regions: (Main: (("Supply", ("ldo", "c_in", "c_out")), ("Controller", ("mcu", "flash")))),
#let sheets = (paper: "a4")
#schematic-sheets(p, ..sheets, revision: none, approvals: ())

#pagebreak(weak: true)
= Nets on several sheets
#net-references(p, ..sheets)
