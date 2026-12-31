// Design review of {{project}}, made from the template `zap-doc:review`. This file is yours: change it as you like.
// The data comes from the project each time the document is compiled.
#import "@zap/doc:0.1.0": *

#let p = project(file => path("/out/typst/{{context}}/" + file))

#show: report.with(p, title: [Design review])

= Findings
What the checks say of this state of the design.

#finding-table(p)

#if p.manifest.sections.len() + p.manifest.drawings.len() > 0 [
  = Description
  #sections(p)
  #stated-drawings(p)
]
#schematic-pages(p, title: [Schematics])

#if p.manifest.board != none [
  = Board
  #figure(render3d(p, width: 100%), caption: [The populated board])

  #pagebreak(weak: true)
  == Both sides
  #figure(board(p, side: "top", width: 80%), caption: [Top])
  #figure(board(p, side: "bottom", width: 80%), caption: [Bottom, seen from below])

  #pagebreak(weak: true)
  == Copper layers
  All layers are seen from the top.
  #for name in layers(p, kind: "copper") {
    figure(layer(p, name, width: 80%), caption: [Copper layer #raw(name)])
  }

  == Stackup
  #stackup-table(p)
]

= Parts
#bom-table(p)

= Nets
#net-table(p)
