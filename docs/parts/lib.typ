#let box-with(fill, edge, title, body) = block(
  fill: fill,
  inset: 9pt,
  radius: 3pt,
  width: 100%,
  stroke: (left: 3pt + edge),
  breakable: true,
)[*#title* \ #body]

#let decision(title, body) = box-with(rgb("#eef5ff"), rgb("#2f6fde"), [Decision: #title], body)
#let open(title, body) = box-with(rgb("#fff5e0"), rgb("#d98a00"), [Open: #title], body)
#let risk(title, body) = box-with(rgb("#fdecec"), rgb("#c43c3c"), [Risk: #title], body)
#let note(title, body) = box-with(luma(243), luma(120), title, body)

#let concept(title: "", body) = {
  set document(title: title)
  set page(paper: "a4", margin: (x: 2.2cm, y: 2.4cm), numbering: "1")
  set text(lang: "en", size: 10.5pt)
  set par(justify: true)
  set heading(numbering: "1.1")
  show heading.where(level: 1): it => {
    pagebreak(weak: true)
    block(below: 1em, text(size: 18pt, it))
  }
  show raw.where(block: true): it => block(
    fill: luma(245),
    inset: 8pt,
    radius: 3pt,
    width: 100%,
    text(size: 8.5pt, it),
  )
  show link: set text(fill: rgb("#1a4fb4"))
  set table(stroke: 0.5pt + luma(170), inset: 6pt)
  show table.cell.where(y: 0): set text(weight: "bold")
  body
}
