// Shows what `zap export --typst` writes, or what the editor of ZapDesigner serves under the same paths.
//
//   #import "@zap/doc:0.1.0": *
//   #let p = project(file => path("/out/typst/Proto/" + file))
//   #schematic(p, "Main")
//
// A package may read only files whose paths the document made, so `project` takes a function that makes them.

#import "words.typ": fill, word
#import "data.typ": *
#import "sheets.typ": *

// The schematic of a module, by its name or the path of an instance. Takes the arguments of `image`.
#let schematic(p, module, ..args) = {
  let sheet = _sheet(p, module)
  _drawing(p, sheet.file, "Schematic of " + sheet.module, false, args.named())
}

// The layers of the board from the top down; `kind` is `copper`, `mask`, `paste`, `silk`, `fab` or `courtyard`.
#let layers(p, kind: none) = _board(p).layers.filter(l => kind == none or l.kind == kind).map(l => l.name)

// One layer with the outline and the drills, seen from the top; `mirror` shows it from the bottom.
#let layer(p, name, mirror: false, ..args) = {
  let found = _board(p).layers.find(l => l.name == name)
  assert(found != none, message: "no layer `" + name + "`; there are " + layers(p).join(", "))
  _drawing(p, found.file, "Layer " + name, mirror, args.named())
}

// Copper and silkscreen of one side, as that side is seen.
#let board(p, side: "top", ..args) = {
  assert(side in ("top", "bottom"), message: "a side is top or bottom")
  _drawing(p, _board(p).at(side), "The board from the " + side, side == "bottom", args.named())
}

// Outlines and designators of the parts of one side, as that side is seen.
#let assembly(p, side: "top", ..args) = {
  assert(side in ("top", "bottom"), message: "a side is top or bottom")
  _drawing(p, _board(p).at("assembly_" + side), "The parts on the " + side, false, args.named())
}

// The outline with its holes and dimensions, in millimeters.
#let board-outline(p, ..args) = _drawing(p, _board(p).outline, "The outline with its dimensions", false, args.named())


// A `drawing(..)` of the design by its name, to scale unless `width` or `height` is given; `instance` picks one of a
// submodule.
#let stated-drawing(p, name, instance: auto, ..args) = {
  let all = p.manifest.drawings
  let found = all.find(d => d.name == name and instance in (auto, d.instance))
  assert(found != none, message: "no drawing `" + name + "`; there are: " + all.map(d => d.name).join(", "))
  let size = if args.named().len() == 0 { (width: found.width_mm * 1mm) } else { args.named() }
  _drawing(p, found.file, "Drawing " + name, false, size)
}
// A picture of the populated board: `iso`, `top` or `bottom`.
#let render3d(p, view: "iso", ..args) = {
  let views = _board(p).views
  if views.len() == 0 {
    block(stroke: line-color, inset: 1em, width: 100%, context word("no-picture"))
  } else {
    assert(view in views, message: "no view `" + view + "`; there are " + views.keys().join(", "))
    _drawing(p, views.at(view), "The board in 3D", false, args.named())
  }
}

// ---- tables -----------------------------------------------------------------------------------------------------

// A table whose head repeats on every page. `columns` are names of words, `wide` has the shares of the space left of those that get some.
#let _table(columns, rows, lang: auto, wide: (:), right: (), cell: (name, row) => row.at(name)) = context {
  if rows.len() == 0 { return word("nothing", lang: lang) }
  set text(size: 0.82em)
  set par(justify: false, leading: 0.45em)
  table(
    columns: columns.map(c => wide.at(c, default: auto)),
    align: (x, _) => if columns.at(x) in right { end } else { start },
    stroke: (_, y) => (bottom: if y == 0 { 0.8pt + black } else { 0.4pt + line-color }),
    inset: (x: 5pt, y: 4pt),
    table.header(..columns.map(c => strong(word(c, lang: lang)))),
    ..for row in rows { columns.map(c => cell(c, row)) },
  )
}

#let _code(body) = text(font: mono, size: 0.95em, body)
// A design path or net may break after each of its parts.
#let _path(name) = _code(name.replace(".", ".\u{200b}").replace("_", "_\u{200b}"))

// `Sot23(3)` as people write it: Sot23 3, `Chip(I0603)`: Chip 0603; fields with names stay with them.
#let _package(name) = (
  name.replace(regex("\bI(\d{4})\b"), m => m.captures.at(0)).replace(regex("\(| ?\{ ?"), " ").replace(regex("\)| ?\}"), "")
)



// The parts to fit, equal ones in one line.
#let bom-table(p, columns: ("designators", "qty", "value", "mpn", "manufacturer", "package"), lang: auto) = _table(
  columns,
  query(p, "bom"),
  lang: lang,
  wide: (designators: 1fr, package: 1.2fr),
  right: ("qty",),
  cell: (name, row) => {
    if name == "designators" { designators(p, row.references).join(", ") }
    else if name == "qty" { str(row.references.len()) }
    else if name == "package" { _package(_or-empty(row.package)) }
    else { _or-empty(row.at(name)) }
  },
)

// What the chosen parts cost. Nothing is asked now: the prices are those the parts were chosen with.
#let quote-table(p, columns: ("designators", "mpn", "distributor", "sku", "ordered", "unit-price", "price"), lang: auto) = {
  if p.manifest.quote == none { return context word("nothing", lang: lang) }
  let quote = json((p.file)(p.manifest.quote))
  let money(price, currency) = if price == none { "" } else { price + " " + currency }
  _table(
    columns,
    quote.lines,
    lang: lang,
    wide: (designators: 1fr),
    right: ("ordered", "unit-price", "price"),
    cell: (name, row) => {
      if name == "designators" { designators(p, row.references).join(", ") }
      else if name == "ordered" { str(row.ordered) }
      else if name == "unit-price" { money(row.unit_price, row.currency) }
      else if name == "price" { money(row.extended_price, row.currency) }
      else { row.at(name) }
    },
  )
  let sums = (:)
  for line in quote.lines.filter(l => l.extended_price != none) {
    sums.insert(line.currency, sums.at(line.currency, default: decimal("0")) + decimal(line.extended_price))
  }
  context strong(fill(word("total", lang: lang), quote.boards) + ": " + sums.pairs().map(((c, s)) => str(calc.round(s, digits: 2)) + " " + c).join(", "))
}

// The nets with their pins; `nets` picks some by name, `least` leaves out those with fewer pins.
#let net-table(p, columns: ("net", "count", "pins"), nets: auto, least: 2, lang: auto) = {
  let rows = query(p, "nets").filter(n => if nets == auto { n.pins.len() >= least } else { n.name in nets })
  _table(
    columns,
    rows,
    lang: lang,
    wide: (pins: 1fr),
    right: ("count",),
    cell: (name, row) => {
      if name == "net" { _path(row.name) }
      else if name == "count" { str(row.pins.len()) }
      else if name == "pins" { row.pins.map(_path).join(", ") }
      else { row.meanings.join(", ") }
    },
  )
}

// Where the parts lie, as the assembler gets it.
#let position-table(p, columns: ("designators", "x", "y", "rotation", "side"), side: none, lang: auto) = {
  let mm(nm) = str(calc.round(nm / 1000000, digits: 3))
  let rows = query(p, "positions").filter(r => side == none or r.bottom == (side == "bottom"))
  _table(
    columns,
    rows,
    lang: lang,
    right: ("x", "y", "rotation"),
    cell: (name, row) => {
      if name == "designators" { row.reference }
      else if name == "x" { mm(row.x_nm) }
      else if name == "y" { mm(row.y_nm) }
      else if name == "rotation" { str(calc.round(row.rot_udeg / 1000000, digits: 2)) + "°" }
      else { word(if row.bottom { "bottom" } else { "top" }, lang: lang) }
    },
  )
}

#let _mm(v, digits: 3) = str(calc.round(v, digits: digits))

// The layers from the top down, and the thickness of the finished board, to which the paste does not belong.
#let stackup-table(p, lang: auto) = block(breakable: false, {
  let stack = _board(p).stackup
  _table(
    ("layer", "kind", "material", "thickness"),
    stack,
    lang: lang,
    right: ("thickness",),
    cell: (name, row) => {
      if name == "layer" { _code(row.name) }
      else if name == "kind" { word(row.kind, lang: lang) }
      else if name == "thickness" { _mm(row.thickness_mm, digits: 4) + " mm" }
      else { row.at(name) }
    },
  )
  context strong(fill(word("total-thickness", lang: lang), _mm(_board(p).thickness_mm, digits: 3)))
})

// The layers of the board as a section through it. Thin layers are drawn thicker than they are, the order is what counts.
#let stackup-drawing(p, width: 100%, lang: auto) = context {
  let colors = (
    copper: rgb("#c98a3a"), dielectric: rgb("#e6e0c4"), mask: rgb("#4c8a5e"), silk: luma(225), paste: luma(170),
  )
  let row(layer) = {
    let height = calc.clamp(layer.thickness_mm * 14, 3.2, 14) * 1mm
    (
      align(end + horizon, text(size: 7pt, _code(layer.name))),
      rect(width: 100%, height: height, fill: colors.at(layer.kind, default: luma(240)), stroke: 0.3pt + luma(90)),
      align(horizon, text(size: 7pt)[#word(layer.kind, lang: lang), #_mm(layer.thickness_mm, digits: 4) mm]),
    )
  }
  let stack = _board(p).stackup.filter(l => l.kind != "paste")
  block(width: width, breakable: false, grid(columns: (auto, 1fr, auto), column-gutter: 2mm, row-gutter: 0.4mm, ..stack.map(row).join()))
}

// The tools of the drill map: symbol, size, plated or not, and how many holes.
#let drill-table(p, lang: auto) = {
  let drills = _board(p).drills
  _table(
    ("symbol", "size-of-hole", "plating", "holes"),
    drills,
    lang: lang,
    right: ("size-of-hole", "holes"),
    cell: (name, row) => {
      if name == "symbol" { // The drawing has a margin around the symbol.
        box(width: 1em, height: 0.8em, clip: true, place(center + horizon, _drawing(p, row.symbol, "", false, (height: 2.2em)))) }
      else if name == "size-of-hole" {
        if row.width_mm == row.length_mm { [⌀ #_mm(row.width_mm) mm] } else { [#_mm(row.width_mm) × #_mm(row.length_mm) mm] }
      }
      else if name == "plating" { word(if row.plated { "plated" } else { "not-plated" }, lang: lang) }
      else { str(row.count) }
    },
  )
  context strong(fill(word("all-holes", lang: lang), drills.map(d => d.count).sum(default: 0), drills.len()))
}

// Every hole with a symbol for its tool; `table` adds what the symbols mean.
#let drill-map(p, table: true, ..args) = {
  _drawing(p, _board(p).drill, "Drill map", false, args.named())
  if table { drill-table(p) }
}

// The parts of the design that this context leaves out: `DNP` in the assembly drawing.
#let not-fitted-table(p, columns: ("designators", "component", "path"), lang: auto) = _table(
  columns,
  json((p.file)(p.manifest.designators)).filter(d => not d.fitted),
  lang: lang,
  cell: (name, row) => if name == "designators" { row.print } else if name == "path" { _path(row.path) } else { row.component },
)

// What the checks say of the design; `severities` picks some of them.
#let finding-table(p, severities: ("error", "warning"), lang: auto) = {
  let rows = json((p.file)(p.manifest.findings)).at("items").findings.filter(f => f.severity in severities)
  _table(
    ("severity", "code", "message", "place"),
    rows,
    lang: lang,
    wide: (message: 1fr),
    cell: (name, row) => {
      if name == "severity" { word(row.severity, lang: lang) }
      else if name == "code" { _path(row.code) }
      else if name == "message" { row.message.replace("`", "") }
      else {
        let at = row.at("location", default: none)
        if at != none { _path(at.file.split("/").last() + if at.at("start", default: none) != none { ":" + str(at.start.line + 1) }) }
      }
    },
  )
}

// Project, context, date and size in a few lines.
#let summary(p, lang: auto) = context {
  let m = p.manifest
  let rows = (
    ("project", m.project),
    ("context", m.context),
    ("date", _or-empty(m.date)),
    ..if m.board != none {
      let mm(v) = str(calc.round(v, digits: 2))
      (
        ("size", mm(m.board.width_mm) + " × " + mm(m.board.height_mm) + " × " + mm(m.board.thickness_mm) + " mm"),
        ..if m.board.fab != none { (("fabricator", m.board.fab),) },        ("copper-layers", str(m.board.stackup.filter(l => l.kind == "copper").len())),
      )
    },
    ("parts", str(query(p, "bom").map(l => l.references.len()).sum(default: 0))),
    ("nets", str(query(p, "nets").len())),
  )
  grid(
    columns: 2,
    column-gutter: 2em,
    row-gutter: 0.7em,
    ..for (key, value) in rows { (text(fill: luma(90), word(key, lang: lang)), value) },
  )
}

// Every `section(..)` of the design under a heading of its own, in the language of the text around it.
#let sections(p, level: 2, lang: auto) = context {
  let lang = if lang == auto { text.lang } else { lang }
  let say(texts) = texts.at(lang, default: texts.at("en", default: ""))
  for s in p.manifest.sections {
    heading(level: level, say(s.heading))
    say(s.body).split("\n\n").map(t => par(t)).join()
  }
}

// Every `drawing(..)` of the design as a figure, to scale where the page is wide enough.
#let stated-drawings(p) = for d in p.manifest.drawings {
  let drawn = layout(space => {
    stated-drawing(p, d.name, instance: d.instance, width: calc.min(space.width, d.width_mm * 1mm))
  })
  figure(drawn, caption: d.name)
}
// ---- drawings on sheets -----------------------------------------------------------------------------------------

// The usual scales of technical drawings, from the largest.
#let _scales = ((10, 1), (5, 1), (2, 1), (1, 1), (1, 2), (1, 5), (1, 10), (1, 20), (1, 50))

// A framed sheet with one drawing of the board to a usual scale, and `beside` right of it. `drawing` is `outline`, `drill`,
// `assembly_top` or `assembly_bottom`; the other arguments are those of `frame`.
#let board-sheet(p, title, drawing: "outline", beside: none, beside-width: 85, level: 1, paper: "a4", flipped: true, ..of-frame) = {
  let board = _board(p)
  let file = board.at(drawing)
  let (width, height) = board.sizes.at(file)
  let area = sheet-area(paper: paper, flipped: flipped)
  let pad = 4
  let room = (area.w - 2 * pad - if beside == none { 0 } else { beside-width + pad }, area.h - 2 * pad)
  let fits(s) = width * s.at(0) / s.at(1) <= room.at(0) and height * s.at(0) / s.at(1) <= room.at(1)
  let scale = _scales.find(fits)
  if scale == none { scale = _scales.last() }
  let factor = scale.at(0) / scale.at(1)
  frame(
    p,
    title: heading(level: level, title),
    scale: str(scale.at(0)) + ":" + str(scale.at(1)),
    paper: paper,
    flipped: flipped,
    ..of-frame,
    std.block(width: 100%, height: 100%, inset: pad * 1mm, grid(
      columns: if beside == none { (1fr,) } else { (1fr, beside-width * 1mm) },
      column-gutter: pad * 1mm,
      rows: 100%,
      align(center + horizon, _drawing(p, file, "The board: " + drawing.replace("_", " "), false, (width: width * factor * 1mm, height: height * factor * 1mm))),
      ..if beside == none { () } else { (std.block(width: 100%, height: 100%, stroke: (left: 0.4pt + line-color), inset: (left: pad * 1mm), beside),) },
    )),
  )
}

// Layers of the board side by side on framed sheets, `per-sheet` on each.
#let layer-sheets(p, names, title: [Layers], per-sheet: 4, level: 1, ..of-frame) = {
  let sheets = names.chunks(per-sheet)
  let columns = if per-sheet == 1 { 1 } else { calc.ceil(calc.sqrt(per-sheet)) }
  let rows = calc.ceil(per-sheet / columns)
  for (i, some) in sheets.enumerate() {
    let one(name) = std.block(width: 100%, height: 100%, {
      std.block(width: 100%, height: 1fr, below: 1mm, align(center + horizon, layer(p, name, width: 100%, height: 100%, fit: "contain")))
      align(center, text(size: 8pt, _code(name)))
    })
    frame(
      p,
      title: if i == 0 { heading(level: level, title) } else { text(size: 11pt, weight: 600, title) },
      ..of-frame,
      std.block(width: 100%, height: 100%, inset: 4mm, grid(
        columns: (1fr,) * int(columns), rows: (1fr,) * int(rows), gutter: 4mm,
        ..some.map(one),
      )),
    )
  }
}

// The look of a set of framed sheets without a cover: `#show: drawings.with(p, title: [Fabrication drawing])`.
#let drawings(p, title: none, lang: "en", body) = {
  let name = design-title(p, lang: lang)
  set document(title: if title == none { name } else { [#name: #title] })
  set text(font: sans, size: 9pt, lang: lang, region: if lang == "zh" { "cn" })
  set par(justify: false)
  show raw: set text(font: mono)
  show link: set text(fill: accent)
  show heading: set block(sticky: true)
  show heading.where(level: 2): set text(size: 10pt, weight: 600)
  show heading.where(level: 2): set block(above: 1.4em, below: 0.7em)
  body
}
// ---- pages ------------------------------------------------------------------------------------------------------

// The look of a document: `#show: report.with(p, title: [Design review])`.
#let report(p, title: none, lang: "en", paper: "a4", contents: true, body) = {
  let name = design-title(p, lang: lang)
  set document(title: if title == none { name } else { [#name: #title] })
  set text(font: sans, size: 10pt, lang: lang, region: if lang == "zh" { "cn" })
  set par(justify: false)
  show raw: set text(font: mono)
  set page(
    paper: paper,
    margin: (x: 18mm, top: 22mm, bottom: 18mm),
    header: text(size: 8pt, fill: luma(90))[#name #h(1fr) #p.manifest.context #h(1em) #_or-empty(p.manifest.date)],
    footer: context text(size: 8pt, fill: luma(90))[
      #title #h(1fr)
      #fill(word("page"), counter(page).display(), counter(page).final().first())
    ],
  )
  show heading: set block(sticky: true)
  show heading.where(level: 1): set text(size: 16pt, weight: 600)
  show heading.where(level: 1): set block(below: 1em)
  show heading.where(level: 2): set text(size: 12pt, weight: 600)
  show heading.where(level: 2): set block(above: 1.6em, below: 0.8em)
  show figure.caption: set text(size: 0.9em, fill: luma(60))
  show outline.entry.where(level: 1): set block(above: 0.9em)
  show link: set text(fill: accent)

  text(size: 24pt, weight: 600, name)
  if title != none { linebreak(); text(size: 14pt, fill: luma(90), title) }
  v(1em)
  summary(p, lang: lang)
  if contents {
    v(1.5em)
    context outline(title: text(size: 12pt, word("contents")), depth: 2)
  }
  body
}

// A page of its own for one drawing, turned the way the drawing fits best. `size` is its width and height, `above` what
// stands over the title.
#let plate(size, title, drawing, level: 2, above: none) = page(
  flipped: size.at(0) > size.at(1),
  {
    above
    heading(level: level, title)
    block(width: 100%, height: 1fr, align(center + horizon, drawing))
  },
)

// The schematic of a module on a page of its own.
#let schematic-page(p, module, level: 2, above: none) = {
  let sheet = _sheet(p, module)
  let title = context {
    let title = sheet.title.at(text.lang, default: sheet.title.en)
    if title in ("", sheet.module) { sheet.module } else [#title (#sheet.module)]
  }
  plate((sheet.width_mm, sheet.height_mm), title, schematic(p, module, width: 100%, height: 100%, fit: "contain"), level: level, above: above)
}

// Every schematic on a page of its own, with the heading of the chapter on the first.
#let schematic-pages(p, title: [Schematics]) = for (i, module) in modules(p).enumerate() {
  schematic-page(p, module, above: if i == 0 { heading(level: 1, title) })
}
