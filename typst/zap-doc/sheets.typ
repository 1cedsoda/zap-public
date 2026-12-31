// Sheets as drawing offices make them: a frame with zones, a title block, and the canvases of the modules cut into such
// sheets with references between them.

#import "words.typ": fill, word
#import "data.typ": *

// ---- frame ------------------------------------------------------------------------------------------------------

// Width and height in millimeters, upright.
#let _papers = (
  a5: (148, 210), a4: (210, 297), a3: (297, 420), a2: (420, 594), a1: (594, 841), a0: (841, 1189),
  us-letter: (215.9, 279.4), us-legal: (215.9, 355.6), us-tabloid: (279.4, 431.8),
)
// From the edge of the paper to the frame, and the band of the zones inside it.
#let _edge = 5
#let _band = 5
#let _strip = 22
#let _thin = 0.25pt + black
#let _thick = 0.7pt + black

// The measures of a sheet, in millimeters: the paper, the zones, and the area left for a drawing.
#let sheet-area(paper: "a4", flipped: true) = {
  assert(paper in _papers, message: "no paper `" + paper + "`; there are " + _papers.keys().join(", "))
  let (short, long) = _papers.at(paper)
  let (width, height) = if flipped { (long, short) } else { (short, long) }
  let inset = _edge + _band
  // Zones of about 50 mm, an even number, as ISO 5457 has them.
  let count(length) = calc.max(2, 2 * int(calc.round((length - 2 * inset) / 100)))
  (
    width: width,
    height: height,
    columns: count(width),
    rows: count(height),
    x: inset,
    y: inset,
    w: width - 2 * inset,
    h: height - 2 * inset - _strip,
  )
}

#let _letters = "ABCDEFGHJKLMNPQRSTUVWXYZ".clusters()

// The zone of a point of the sheet, in millimeters from its upper left corner: `B4`.
#let zone(area, x, y) = {
  let at(v, length, count) = {
    let inside = (v - _edge - _band) / (length - 2 * (_edge + _band))
    calc.clamp(int(calc.floor(inside * count)), 0, count - 1)
  }
  _letters.at(at(y, area.height, area.rows)) + str(at(x, area.width, area.columns) + 1)
}

#let _zones(area) = {
  let (inner-w, inner-h) = (area.width - 2 * (_edge + _band), area.height - 2 * (_edge + _band))
  let (dx, dy) = (inner-w / area.columns, inner-h / area.rows)
  let mark(x, y, body) = place(top + left, dx: x * 1mm, dy: y * 1mm, box(
    width: _band * 1mm, height: _band * 1mm, align(center + horizon, text(size: 6.5pt, body)),
  ))
  let tick(x, y, w, h) = place(top + left, dx: x * 1mm, dy: y * 1mm, line(end: (w * 1mm, h * 1mm), stroke: _thin))
  let o = _edge + _band
  for i in range(area.columns) {
    let x = o + i * dx
    for y in (_edge, area.height - o) {
      mark(x + dx / 2 - _band / 2, y, str(i + 1))
      if i > 0 { tick(x, y, 0, _band) }
    }
  }
  for i in range(area.rows) {
    let y = o + i * dy
    for x in (_edge, area.width - o) {
      mark(x, y + dy / 2 - _band / 2, _letters.at(i))
      if i > 0 { tick(x, y, _band, 0) }
    }
  }
}

// The title block, filled from `t`: `p`, `title`, `sheet` and `sheets`, `revision`, `approvals` (`(role: .., name: ..,
// date: ..)`), `scale` and `paper`. A company passes its own function of `t` to `frame` or `schematic-sheets`.
#let title-block(t) = {
  let m = t.p.manifest
  let cell(key, body, ..args) = table.cell(..args, {
    set par(leading: 0.4em)
    stack(spacing: 1.2mm, text(size: 5.5pt, fill: luma(90), word(key)), text(size: 8pt, body))
  })
  let approval(a) = (a.at("role", default: ""), a.name, a.at("date", default: none)).filter(v => v not in (none, "")).join(" · ")
  show heading: set text(size: 11pt, weight: 600)
  show heading: set block(above: 0pt, below: 0pt)
  set text(size: 8pt)
  table(
    columns: (1.1fr, 1.5fr, 22mm, 24mm, 22mm),
    rows: (_strip / 2 * 1mm, _strip / 2 * 1mm),
    inset: (x: 2mm, y: 1.2mm),
    stroke: _thin,
    align: left + top,
    cell("project", strong(design-title(t.p))),
    cell("title", t.title),
    cell("revision", if t.revision == none { "–" } else { t.revision }),
    cell("date", _or-empty(m.date)),
    cell("sheet", if t.sheet == none { "" } else { [#t.sheet / #t.sheets] }),
    cell("context", [#m.project · #m.context]),
    cell("approved", if t.approvals.len() == 0 { "–" } else { t.approvals.map(approval).join("; ") }, colspan: 2),
    cell("scale", if t.scale == none { "–" } else { t.scale }),
    cell("size-of-paper", upper(t.paper)),
  )
}

// One sheet: `body` in the area for drawings (see `sheet-area`), `notes` left of the title block.
#let frame(
  p,
  title: [],
  notes: none,
  sheet: auto,
  sheets: auto,
  revision: none,
  approvals: (),
  scale: none,
  paper: "a4",
  flipped: true,
  block: title-block,
  body,
) = {
  let area = sheet-area(paper: paper, flipped: flipped)
  let inner-h = area.height - 2 * area.y
  // An upright sheet has no room beside the title block.
  let wide = calc.min(180, area.w)
  let at(x, y, w, h, body) = place(top + left, dx: x * 1mm, dy: y * 1mm, box(width: w * 1mm, height: h * 1mm, body))
  page(
    width: area.width * 1mm,
    height: area.height * 1mm,
    margin: 0mm,
    header: none,
    footer: none,
    {
      set text(font: sans)
      at(_edge, _edge, area.width - 2 * _edge, area.height - 2 * _edge, rect(width: 100%, height: 100%, stroke: _thin))
      at(area.x, area.y, area.w, inner-h, rect(width: 100%, height: 100%, stroke: _thick))
      _zones(area)
      at(area.x, area.y, area.w, area.h, body)
      if notes != none and area.w > wide + 20 {
        at(area.x + 3, area.y + area.h, area.w - wide - 6, _strip - 2, align(bottom, text(size: 7pt, fill: luma(60), notes)))
      }
      at(area.x + area.w - wide, area.y + area.h, wide, _strip, context block((
        p: p,
        title: title,
        sheet: if sheet == auto { counter(page).get().first() } else { sheet },
        sheets: if sheets == auto { counter(page).final().first() } else { sheets },
        revision: revision,
        approvals: approvals,
        scale: scale,
        paper: paper,
      )))
    },
  )
}

// ---- cutting a canvas into sheets -------------------------------------------------------------------------------

// The room beside a drawing, in millimeters: for references at ports, and for the names of the wires a cut goes through.
#let _margin = (x: 9, y: 2)
#let _cut-margin = (x: 18, y: 17)

#let _inside(box, (x, y)) = box.at(0) <= x and x <= box.at(2) and box.at(1) <= y and y <= box.at(3)
#let _meet(a, b) = a.at(0) < b.at(2) and b.at(0) < a.at(2) and a.at(1) < b.at(3) and b.at(1) < a.at(3)
#let _around(boxes) = (
  calc.min(..boxes.map(b => b.at(0))), calc.min(..boxes.map(b => b.at(1))),
  calc.max(..boxes.map(b => b.at(2))), calc.max(..boxes.map(b => b.at(3))),
)
#let _wire-box(w) = (
  calc.min(w.from.at(0), w.to.at(0)), calc.min(w.from.at(1), w.to.at(1)),
  calc.max(w.from.at(0), w.to.at(0)), calc.max(w.from.at(1), w.to.at(1)),
)

// Where `region` can be cut across the axis `i` (0: x) without cutting one of `boxes`: the middles of the gaps.
#let _gaps(region, boxes, i) = {
  let spans = boxes.map(b => (b.at(i), b.at(i + 2))).sorted()
  let out = ()
  let end = none
  for (from, to) in spans {
    if end != none and from > end { out.push(calc.quo(from + end, 2)) }
    end = if end == none { to } else { calc.max(end, to) }
  }
  out.filter(at => region.at(i) < at and at < region.at(i + 2))
}

// What of `region` has something in it.
#let _shrunk(region, anchors) = {
  let boxes = anchors.keep.filter(b => _meet(b, region))
  let wires = anchors.wires.map(_wire-box).map(b => (
    calc.max(b.at(0), region.at(0)), calc.max(b.at(1), region.at(1)),
    calc.min(b.at(2), region.at(2)), calc.min(b.at(3), region.at(3)),
  )).filter(b => b.at(0) <= b.at(2) and b.at(1) <= b.at(3))
  if boxes.len() == 0 { return none }
  let (l, t, r, b) = _around(boxes + wires)
  let room = 1000
  (
    calc.max(l - room, region.at(0)), calc.max(t - room, region.at(1)),
    calc.min(r + room, region.at(2)), calc.min(b + room, region.at(3)),
  )
}

// The pieces of `region`, none drawn smaller than `least` where there is a gap to cut along, in reading order.
#let _cut(region, anchors, room, least) = {
  let region = _shrunk(region, anchors)
  if region == none { return () }
  let size = i => calc.max(region.at(i + 2) - region.at(i), 1) / 1000
  let fits = (room.at(0) / size(0), room.at(1) / size(1))
  // The tighter direction first. One without a gap makes the sheet as small as it must be, and then the other one may
  // need no cut.
  let least = least
  for i in if fits.at(0) < fits.at(1) { (0, 1) } else { (1, 0) } {
    if fits.at(i) >= least { continue }
    let whole = b => _meet(b, region)
    let gaps = _gaps(region, anchors.keep.filter(whole), i)
    // Names on wires are worth less than a sheet that can be read, symbols are not.
    if gaps.len() == 0 { gaps = _gaps(region, anchors.symbols.map(s => s.box).filter(whole), i) }
    if gaps.len() == 0 { least = calc.min(least, fits.at(i)); continue }
    let end = region.at(i) + room.at(i) / least * 1000
    let before = gaps.filter(at => at <= end)
    let at = if before.len() > 0 { before.last() } else { gaps.first() }
    let (one, other) = (region, region)
    one.at(i + 2) = at
    other.at(i) = at
    return _cut(one, anchors, room, least) + _cut(other, anchors, room, least)
  }
  (region,)
}

// Whether a sheet that shows `region` shows the symbol. The box of a symbol has room around it that may reach over the edge.
#let _shows(region, symbol) = {
  let (left, top, right, bottom) = symbol.box
  _inside(region, ((left + right) / 2, (top + bottom) / 2))
}

// The box around the symbols at `paths` (or in them) with their labels and with every other symbol whose middle is in it.
// Symbols that only reach into it are not drawn there: growing by those ends with the whole canvas.
#let _named(anchors, paths) = {
  let meant = anchors.symbols.filter(s => paths.any(p => s.path == p or s.path.starts-with(p + ".") or s.path.starts-with(p + "[")))
  assert(meant.len() > 0, message: "no symbol for " + paths.join(", "))
  let box = _around(meant.map(s => s.box))
  let grown = none
  while grown != box {
    grown = box
    let shown = anchors.symbols.filter(s => _shows(box, s))
    let labels = anchors.labels.filter(l => shown.any(s => s.pins.any(pin => pin.at == l.on))).map(l => l.box)
    box = _around((box,) + anchors.symbols.filter(s => _shows(box, s)).map(s => s.box) + labels)
  }
  let room = 1000
  (box.at(0) - room, box.at(1) - room, box.at(2) + room, box.at(3) + room)
}

// The sheets of the modules: `(module, name, index, count, region, scale, x, y)`, where `x`, `y` in millimeters is where
// the upper left corner of the region is drawn. See `schematic-sheets` for the arguments.
#let paginate(p, modules: auto, regions: (:), least: 0.8, paper: "a4", flipped: true) = {
  let area = sheet-area(paper: paper, flipped: flipped)
  let room = (area.w - 2 * _margin.x, area.h - 2 * _margin.y)
  let all = json((p.file)(p.manifest.anchors))
  let wanted = if modules == auto { p.manifest.schematics.map(s => s.module) } else { modules }
  let out = ()
  for module in wanted {
    let sheet = _sheet(p, module)
    let anchors = all.at(sheet.file)
    let pieces = if sheet.module in regions {
      regions.at(sheet.module).map(((name, paths)) => (name, _named(anchors, paths)))
    } else {
      _cut((0, 0, int(sheet.width_mm * 1000), int(sheet.height_mm * 1000)), anchors, room, least).map(r => (none, r))
    }
    for (i, (name, region)) in pieces.enumerate() {
      let size = (region.at(2) - region.at(0), region.at(3) - region.at(1)).map(v => calc.max(v, 1) / 1000)
      let crossed(i) = anchors.wires.map(_wire-box).any(b => {
        let other = 1 - i
        let beside = region.at(other) < b.at(other) and b.at(other) < region.at(other + 2)
        beside and (region.at(i), region.at(i + 2)).any(edge => b.at(i) < edge and edge < b.at(i + 2))
      })
      let beside = (if crossed(0) { _cut-margin.x } else { _margin.x }, if crossed(1) { _cut-margin.y } else { _margin.y })
      let scale = calc.min((area.w - 2 * beside.at(0)) / size.at(0), (area.h - 2 * beside.at(1)) / size.at(1), 1)
      out.push((
        module: sheet.module,
        file: sheet.file,
        name: name,
        index: i,
        count: pieces.len(),
        region: region,
        scale: scale,
        x: area.x + (area.w - size.at(0) * scale) / 2,
        y: area.y + (area.h - size.at(1) * scale) / 2,
      ))
    }
  }
  out
}

// What a sheet of `region` hides, as boxes: symbols that only reach into it. Then what lies under those boxes and is shown
// all the same, its own symbols and the wires on their way; last the names that the edge cuts, which are hidden too.
#let _covered(drawn, region) = {
  let whole(b) = region.at(0) <= b.at(0) and region.at(1) <= b.at(1) and b.at(2) <= region.at(2) and b.at(3) <= region.at(3)
  let symbols = drawn.symbols.filter(s => _meet(s.box, region))
  let strange = symbols.filter(s => not _shows(region, s))
  let own = symbols.filter(s => _shows(region, s))
  let own-boxes = own.map(s => s.box)
  let boxes = symbols.map(s => s.box)
  let texts = drawn.keep.filter(b => _meet(b, region) and not whole(b) and b not in boxes)
  let labels-of(symbols) = {
    let pins = symbols.map(s => s.pins.map(pin => pin.at)).join(default: ())
    drawn.labels.filter(l => l.on in pins).map(l => l.box)
  }
  let gone = strange.map(s => s.box) + labels-of(strange)
  if gone.len() == 0 { return ((), (), texts) }
  let under(b) = gone.any(g => _meet(g, b))
  let grown((l, t, r, b), by) = (l - by, t - by, r + by, b + by)
  let wires = drawn.wires.map(w => (w: w, box: grown(
      _wire-box(w),
      // The slanted end of a member at its bus has its name beside it.
      if w.from.at(0) != w.to.at(0) and w.from.at(1) != w.to.at(1) { 1500 } else if w.at("bus", default: false) { 700 } else { 300 },
    )))
    .filter(w => _meet(w.box, region) and under(w.box))
  // Lines turn in an arc, which is beside the corner of the wire.
  let ends = wires.map(w => (w.w.from, w.w.to)).join(default: ())
  let corners = ends.filter(at => drawn.wires.filter(w => at in (w.from, w.to)).len() > 1).dedup()
  // The room around two symbols may overlap: what the copy of one brings back of the names of the other goes last.
  (gone, own-boxes.filter(under) + labels-of(own).filter(under) + wires.map(w => w.box) + corners.map(((x, y)) => (x - 1600, y - 1600, x + 1600, y + 1600)), texts + labels-of(strange))
}

// ---- references -------------------------------------------------------------------------------------------------

#let _on-paper(s, (x, y)) = (s.x + (x - s.region.at(0)) / 1000 * s.scale, s.y + (y - s.region.at(1)) / 1000 * s.scale)

// Labels in a document are its own; these are of the canvas `file` at a point.
#let _mark(s, (x, y)) = label("zap:" + s.file + ":" + str(s.index) + ":" + str(x) + "," + str(y))

// A place of a net on sheet `at` of `sheets`.
#let _place(sheets, area, first, at, point, inward: false) = {
  let s = sheets.at(at)
  let (x, y) = _on-paper(s, point)
  (sheet: at, point: point, name: str(first + at) + "/" + zone(area, x, y))
}

// Every place of every net that has a name on a sheet: labels, ports, and where a cut goes through a wire.
#let _places(p, sheets, anchors, area, first) = {
  let of-net = (:)
  let ports = (:)
  let pins = (:)
  let cuts = ()
  let add(all, key, place) = {
    all.insert(key, all.at(key, default: ()) + (place,))
    all
  }
  for (i, s) in sheets.enumerate() {
    let drawn = anchors.at(s.file)
    cuts.push(())
    for l in drawn.labels.filter(l => l.kind not in ("supply", "ground") and _inside(s.region, l.on)) {
      of-net = add(of-net, l.net, _place(sheets, area, first, i, l.on))
    }
    for symbol in drawn.symbols.filter(y => y.kind != "part") {
      for pin in symbol.pins.filter(pin => _inside(s.region, pin.at)) {
        ports = add(ports, symbol.kind + ":" + pin.path, _place(sheets, area, first, i, pin.at))
      }
    }
    for symbol in drawn.symbols.filter(y => y.kind == "part" and _shows(s.region, y)) {
      for pin in symbol.pins.filter(pin => pin.net != none) {
        pins = add(pins, pin.net, _place(sheets, area, first, i, pin.at))
      }
    }
    // A wire that starts at a symbol of another sheet.
    let ends = drawn.wires.map(w => (w.from, w.to)).join(default: ())
    for symbol in drawn.symbols.filter(y => _meet(y.box, s.region) and not _shows(s.region, y)) {
      for pin in symbol.pins.filter(pin => pin.net != none and pin.at in ends and _inside(s.region, pin.at)) {
        let side = (left: "right", right: "left", top: "bottom", bottom: "top").at(pin.side)
        cuts.at(i).push((net: pin.net, bus: false, point: pin.at, side: side))
        of-net = add(of-net, pin.net, _place(sheets, area, first, i, pin.at))
      }
    }
    // A wire leaves where it crosses the edge of the region.
    let (left, top, right, bottom) = s.region
    for w in drawn.wires {
      let (l, t, r, b) = _wire-box(w)
      let ends = ()
      if t == b and top < t and t < bottom {
        if l < left and r > left { ends.push(((left, t), "left")) }
        if l < right and r > right { ends.push(((right, t), "right")) }
      }
      if l == r and left < l and l < right {
        if t < top and b > top { ends.push(((l, top), "top")) }
        if t < bottom and b > bottom { ends.push(((l, bottom), "bottom")) }
      }
      for (point, side) in ends {
        cuts.at(i).push((net: w.net, bus: w.at("bus", default: false), point: point, side: side))
        of-net = add(of-net, w.net, _place(sheets, area, first, i, point))
      }
    }
  }
  (nets: of-net, ports: ports, pins: pins, cuts: cuts)
}

// The names of places as links, each once; at most `most`, and of each sheet only the first unless `all`.
#let _links(sheets, places, most: 2, all: false) = {
  let seen = ()
  let out = ()
  for place in places {
    let key = if all { place.name } else { place.sheet }
    if key in seen { continue }
    seen.push(key)
    out.push(link(_mark(sheets.at(place.sheet), place.point), place.name))
  }
  (out.slice(0, calc.min(most, out.len())) + if out.len() > most { ("…",) }).join(", ")
}

// `body` beside `(x, y)` of the page, away to `side`.
#let _beside(x, y, side, body) = {
  let away = 0.8
  let (w, h) = (60, 4)
  let (dx, dy, align-to) = if side == "right" { (away, -h / 2, left + horizon) } else if side == "left" {
    (-away - w, -h / 2, right + horizon)
  } else if side == "top" { (-w / 2, -away - h, center + bottom) } else { (-w / 2, away, center + top) }
  place(top + left, dx: (x + dx) * 1mm, dy: (y + dy) * 1mm, box(width: w * 1mm, height: h * 1mm, align(align-to, body)))
}

#let _side(from, to) = {
  let (dx, dy) = (to.at(0) - from.at(0), to.at(1) - from.at(1))
  if calc.abs(dx) >= calc.abs(dy) { if dx < 0 { "left" } else { "right" } } else if dy < 0 { "top" } else { "bottom" }
}

#let _title(p, s) = {
  let info = _sheet(p, s.module)
  let title = info.title.at(text.lang, default: info.title.en)
  if title in ("", s.module) { s.module } else { title + " (" + s.module + ")" }
}

// What is written over the drawing of sheet `i`.
#let _references(p, sheets, anchors, places, i, area) = {
  let s = sheets.at(i)
  let drawn = anchors.at(s.file)
  let on = point => { let (x, y) = _on-paper(s, point); (x - area.x, y - area.y) }
  let small = body => box(fill: white, inset: 0.6pt, text(size: 5pt, weight: 600, body))
  let elsewhere = all => all.filter(q => q.sheet != i)
  let target(point) = {
    let (x, y) = on(point)
    // A reader who follows the link sees what is around the place.
    place(top + left, dx: x * 1mm, dy: (y - 15) * 1mm, [#metadata(none)#_mark(s, point)])
  }
  let targets = ()
  for l in drawn.labels.filter(l => l.kind not in ("supply", "ground") and _inside(s.region, l.on)) {
    targets.push(l.on)
    let others = elsewhere(places.nets.at(l.net, default: ()))
    if others.len() > 0 {
      let side = _side(l.on, l.at)
      let (left, top, right, bottom) = l.box
      let point = (
        left: (left, (top + bottom) / 2), right: (right, (top + bottom) / 2),
        top: ((left + right) / 2, top), bottom: ((left + right) / 2, bottom),
      ).at(side)
      let (x, y) = on(point)
      _beside(x, y, side, small[→ #_links(sheets, others)])
    }
  }
  // Lines may lie closer than their names are high.
  let last = (left: -100, right: -100, top: -100, bottom: -100)
  for cut in places.cuts.at(i).sorted(key: c => c.point) {
    targets.push(cut.point)
    let (x, y) = on(cut.point)
    let upright = cut.side in ("left", "right")
    let free = calc.max(if upright { y } else { x }, last.at(cut.side) + 2.1)
    last.insert(cut.side, free)
    if upright { y = free } else { x = free }
    let others = elsewhere(places.nets.at(cut.net, default: ()))
    // The other end of this wire is at the same point of the canvas; without a sheet there the net's other places.
    let same = others.filter(q => sheets.at(q.sheet).file == s.file and q.point == cut.point)
    let to = if same.len() > 0 { same } else if others.len() > 0 { others } else {
      elsewhere(places.pins.at(cut.net, default: ()))
    }
    let name = small[#text(fill: luma(60), cut.net)#if to.len() > 0 [ → #_links(sheets, to)]]
    if upright { _beside(x, y, cut.side, name) } else {
      let turned = rotate(-90deg, reflow: true, name)
      let h = 40
      place(top + left, dx: (x - 2) * 1mm, dy: (if cut.side == "top" { y - 0.8 - h } else { y + 0.8 }) * 1mm, box(
        width: 4mm, height: h * 1mm, align(center + if cut.side == "top" { bottom } else { top }, turned),
      ))
    }
  }
  // Those of parts are targets where nothing else has the net.
  targets += drawn.symbols.filter(y => _shows(s.region, y)).map(y => y.pins.map(pin => pin.at)).join(default: ())
  let instances = _sheet(p, s.module).instances
  for symbol in drawn.symbols.filter(y => y.kind != "part") {
    let (left, top, right, bottom) = symbol.box
    let pins = symbol.pins.filter(pin => _inside(s.region, pin.at))
    if symbol.kind == "port" {
      // Above each instance of the module is a symbol of it with the same pins.
      for pin in pins {
        let own = pin.path.slice(symbol.path.len())
        let above = instances.map(path => places.ports.at("block:" + path + own, default: ())).flatten()
        if above.len() > 0 {
          let far = (left: right, right: left).at(pin.side, default: right)
          let (x, y) = on((far, pin.at.at(1)))
          _beside(x, y, if pin.side == "right" { "left" } else { "right" }, small[→ #_links(sheets, above)])
        }
      }
    } else {
      let inside = sheets.position(q => symbol.path in _sheet(p, q.module).instances)
      if inside != none and _inside(s.region, (left, top)) {
        let ((x0, y0), (x1, y1)) = (on((left, top)), on((right, bottom)))
        let to = label("zap:" + sheets.at(inside).file)
        // The whole symbol leads to the module; under what is written on it, so a click there finds its statement.
        place(std.top + std.left, dx: x0 * 1mm, dy: y0 * 1mm, link(to, box(width: (x1 - x0) * 1mm, height: (y1 - y0) * 1mm)))
        _beside((x0 + x1) / 2, y0, "bottom", small[→ #link(to)[#context word("sheet") #(places.first + inside)]])
      }
    }
  }
  targets.dedup().map(target).join()
}

// ---- the schematic of a design ----------------------------------------------------------------------------------

// The canvases of the modules on framed sheets, with links between the places of a net. Once in a document: a link has one target.
//
// - `modules`: names, in the order wanted; all of them by default.
// - `regions`: what is on the sheets of a module, instead of cutting it by size:
//   `(Main: (("Supply", ("ldo", "c_in")), ("Controller", ("mcu",))))`. A sheet shows the box around the symbols named.
// - `least`: a canvas that had to be drawn smaller than this is cut along gaps between its symbols, never through one.
// - `level`: of the headings, which are the bookmarks of the PDF.
// - `revision`, `approvals`, `paper`, `flipped`, `block`: see `frame`.
#let schematic-sheets(
  p,
  modules: auto,
  regions: (:),
  least: 0.8,
  paper: "a4",
  flipped: true,
  level: 1,
  ..of-frame,
) = context {
  let sheets = paginate(p, modules: modules, regions: regions, least: least, paper: paper, flipped: flipped)
  let anchors = json((p.file)(p.manifest.anchors))
  let area = sheet-area(paper: paper, flipped: flipped)
  // The sheets are the pages from here on: a reference names the page a reader sees.
  let starts = std.query(<zap-first-sheet>)
  let first = if starts.len() == 0 { 1 } else { counter(page).at(starts.first().location()).first() }
  let places = _places(p, sheets, anchors, area, first) + (first: first)
  for (i, s) in sheets.enumerate() {
    let info = _sheet(p, s.module)
    let drawn = anchors.at(s.file)
    let module = _title(p, s)
    let part = if s.name != none { s.name } else { fill(word("part-of"), module, s.index + 1, s.count) }
    let missing = if s.index + 1 < s.count { () } else {
      let shown = sheets.filter(q => q.file == s.file)
      drawn.symbols.filter(y => not shown.any(q => _shows(q.region, y))).map(y => if y.path == "" { s.module } else { p.names.at(y.path, default: y.path) })
    }
    frame(
      p,
      title: if s.count == 1 { heading(level: level, module) } else { heading(level: level + 1, part) },
      notes: {
        if sheets.len() > 1 { word("goes-on") }
        if missing.len() > 0 { linebreak(); text(fill: red, fill(word("no-sheet"), missing.join(", "))) }
      },
      scale: str(calc.round(s.scale * 100)) + " %",
      paper: paper,
      flipped: flipped,
      ..of-frame,
      {
        if i == 0 [#metadata(none)<zap-first-sheet>]
        if s.index == 0 {
          place(top + left, [#metadata(none)#label("zap:" + s.file)])
          if s.count > 1 { place(top + left, hide(heading(level: level, module))) }
        }
        let (left, top, right, bottom) = s.region
        let mm(um) = um / 1000 * s.scale * 1mm
        let at(x, y, body) = place(std.top + std.left, dx: mm(x - left), dy: mm(y - top), body)
        place(std.top + std.left, dx: (s.x - area.x) * 1mm, dy: (s.y - area.y) * 1mm, box(
          width: mm(right - left),
          height: mm(bottom - top),
          clip: true,
          {
            let canvas = _drawing(p, s.file, "Schematic of " + part, false, (
              width: info.width_mm * s.scale * 1mm,
              height: info.height_mm * s.scale * 1mm,
            ))
            at(0, 0, canvas)
            let (gone, kept, cut) = _covered(drawn, s.region)
            let hide(boxes) = for (l, t, r, b) in boxes {
              at(l, t, rect(width: mm(r - l), height: mm(b - t), fill: white, stroke: none))
            }
            hide(gone)
            for (l, t, r, b) in kept {
              at(l, t, box(width: mm(r - l), height: mm(b - t), clip: true, place(std.top + std.left, dx: -mm(l), dy: -mm(t), canvas)))
            }
            hide(cut)
          },
        ))
        _references(p, sheets, anchors, places, i, area)
      },
    )
  }
}

// The nets that are on more than one of the sheets of `schematic-sheets` (called with the same arguments), with links.
#let net-references(p, modules: auto, regions: (:), least: 0.8, paper: "a4", flipped: true) = context {
  let sheets = paginate(p, modules: modules, regions: regions, least: least, paper: paper, flipped: flipped)
  let anchors = json((p.file)(p.manifest.anchors))
  let starts = std.query(<zap-first-sheet>)
  let first = if starts.len() == 0 { 1 } else { counter(page).at(starts.first().location()).first() }
  let places = _places(p, sheets, anchors, sheet-area(paper: paper, flipped: flipped), first)
  let nets = places.nets
  // A port is the same net above and inside.
  for (i, s) in sheets.enumerate() {
    for symbol in anchors.at(s.file).symbols.filter(y => y.kind != "part") {
      for pin in symbol.pins.filter(pin => pin.net != none and _inside(s.region, pin.at)) {
        nets.insert(pin.net, nets.at(pin.net, default: ()) + (_place(sheets, sheet-area(paper: paper, flipped: flipped), first, i, pin.at),))
      }
    }
  }
  let rows = nets.pairs().filter(((_, at)) => at.map(q => q.sheet).dedup().len() > 1).sorted(key: r => r.first())
  if rows.len() == 0 { return word("nothing") }
  set text(size: 0.82em)
  table(
    columns: (auto, 1fr),
    stroke: (_, y) => (bottom: if y == 0 { 0.8pt + black } else { 0.4pt + line-color }),
    inset: (x: 5pt, y: 4pt),
    table.header(strong(word("net")), strong(word("places"))),
    ..for (net, at) in rows { (text(font: mono, net), _links(sheets, at, most: 1000, all: true)) },
  )
}
