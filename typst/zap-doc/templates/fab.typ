// Fabrication drawing of {{project}}, made from the template `zap-doc:fab`. This file is yours: change it as you like.
// The fabricator works from the Gerber and drill files of `zap export --fab`; this is for the people who read them.
#import "@zap/doc:0.1.0": *

#let p = project(file => path("/out/typst/{{context}}/" + file))

#show: drawings.with(p, title: [Fabrication drawing])

// What the title block of every sheet says.
#let of-frame = (paper: "a4", revision: none, approvals: ())

#board-sheet(p, [Outline], drawing: "outline", ..of-frame, notes: [Dimensions in millimetres, seen from the top.], beside: [
  == Board
  #summary(p)

  == Notes
  + The board ends at the centre of the line on the layer `outline`.
  + The drawings of the solder mask show its openings.
  + Holes are given with their finished size.
  + Ask before changing copper, holes or the stackup.
])

#board-sheet(p, [Holes], drawing: "drill", ..of-frame, notes: [Seen from the top.], beside: [
  == Drill table
  #drill-table(p)
])

#frame(p, title: heading(level: 1)[Stackup], ..of-frame, block(inset: 8mm, grid(
  columns: (1fr, 1fr), column-gutter: 12mm,
  stackup-drawing(p),
  stackup-table(p),
)))

#layer-sheets(p, layers(p).filter(name => name not in layers(p, kind: "fab") + layers(p, kind: "courtyard")), ..of-frame,
  notes: [Seen from the top.])
