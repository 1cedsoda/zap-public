// Assembly drawing of {{project}}, made from the template `zap-doc:assembly`. This file is yours: change it as you like.
#import "@zap/doc:0.1.0": *

#let p = project(file => path("/out/typst/{{context}}/" + file))

#show: report.with(p, title: [Assembly drawing])

// What the title block of every sheet says.
#let of-frame = (paper: "a4", revision: none, approvals: ())

= The finished board
#render3d(p, view: "top", width: 100%)

#for side in ("top", "bottom") {
  if query(p, "positions").any(r => r.bottom == (side == "bottom")) {
    board-sheet(p, if side == "top" [Top side] else [Bottom side], drawing: "assembly_" + side, ..of-frame,
      notes: [Seen from this side. DNP: not fitted.])
  }
}

= Parts to fit
#bom-table(p, columns: ("designators", "qty", "value", "mpn", "package", "distributor", "sku"))

= Not fitted
#not-fitted-table(p)

#pagebreak(weak: true)
= Placement
Millimetres from the origin of the board, counterclockwise rotation.

#position-table(p)
