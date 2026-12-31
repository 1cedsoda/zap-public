// The page builders of the training sheets, one per house style, and the drawings of parts the evaluation sets do
// not have. Text, facts and the drawings of common packages come from `main.typ`.

#import "main.typ": (
  D, H, accent, arrow, ballmap, body-font, canvas, cell, ci, corner, dimh, dimv, graph, head-font, lands, ln, logo, outline-bga,
  outline-diode, outline-dual, outline-module, outline-quad, outline-sot, pg, pins-diode, pins-dual, pins-quad, pins-sot, plain, rc,
  rich, thick, thin, tx, up, widths, aligns, L,
)

#let S = H.style
#let Z = H.size * 1pt
#let F = D.front
#let M = H.margin * 1pt
#let hf(size: 1em, weight: "bold", fill: black, it) = text(font: head-font, stretch: 100%, size: size, weight: weight, fill: fill, it)
#let tint = accent.lighten(86%)
#let hair = 0.3pt + luma(120)

// --- Tables ----------------------------------------------------------------------------------------------------

#let tbl(s) = {
  let kind = H.table
  let nhead = s.head.len()
  let white-head = kind in ("dark", "pill")
  let al = s.align.map(a => aligns.at(a))
  let one(c, head) = {
    let it = cell(c)
    // A long German word would run into the next column.
    if head and D.lang == "de" { it = text(hyphenate: true, it) }
    if head { it = if kind in ("thin", "columns") { it } else { strong(it) } }
    if head and white-head { it = text(fill: white, it) }
    if head and kind == "zebra" { it = text(fill: accent, it) }
    if c.at("up", default: false) { it = rotate(-90deg, reflow: true, it) }
    let args = (:)
    if "cs" in c { args.colspan = c.cs }

    if "rs" in c { args.rowspan = c.rs }
    if "al" in c { args.align = aligns.at(c.al) + horizon }
    table.cell(breakable: false, ..args, it)
  }
  let line(p) = p
  let stroke(x, y) = {
    let last = y == s.rows.len() + nhead - 1
    if kind in ("grid", "tint") { 0.5pt + (if kind == "tint" { accent.lighten(30%) } else { black }) } else if kind == "thin" {
      0.3pt + black
    } else if kind == "heavy" { (rest: 0.4pt + luma(90), top: if y == 0 or y == nhead { 1.3pt + black } else { 0.4pt + luma(90) }, bottom: if last { 1.3pt + black } else { 0.4pt + luma(90) }) } else if kind == "dark" {
      0.4pt + luma(130)
    } else if kind == "rules" { (top: if y == 0 { 1pt } else if y == nhead { 0.6pt } else { hair }, bottom: if last { 1pt } else { none }) } else if kind == "colour-rules" {
      (top: if y == 0 { none } else if y == nhead { 1.1pt + accent } else { 0.3pt + accent.lighten(40%) }, bottom: if last { 0.8pt + accent } else { none })
    } else if kind == "zebra" { (bottom: if y == nhead - 1 { 1.2pt + accent } else { none }) } else if kind == "dashed" {
      (top: if y == 0 or y == nhead { (paint: black, thickness: 0.6pt, dash: "dashed") } else { none }, bottom: if last { (paint: black, thickness: 0.6pt, dash: "dashed") } else { none })
    } else if kind == "dotted" { (bottom: if y == nhead - 1 { 0.7pt + black } else { (paint: luma(110), thickness: 0.5pt, dash: "dotted") }) } else if kind == "columns" {
      (left: if x > 0 { 0.5pt + accent } else { none }, top: if y == nhead { 0.5pt + accent } else { none })
    } else if kind == "pill" { (bottom: if y >= nhead { 0.5pt + luma(205) } else { none }) }
  }
  let fill(x, y) = {
    if y < nhead { if kind == "dark" { accent } else if kind == "pill" { accent } else if kind == "tint" { accent.lighten(80%) } else if kind == "heavy" { luma(215) } else if kind == "grid" and S == "boxed" { luma(232) } } else if kind == "zebra" and calc.odd(y - nhead) { luma(243) } else if kind == "tint" and x == 0 { accent.lighten(92%) }
  }
  // A cell over several rows ends where its own row does not: the lines there are drawn by themselves.
  let under(y) = {
    let line = if y == nhead {
      if kind == "heavy" { 1.3pt + black } else if kind == "rules" { 0.6pt + black } else if kind == "colour-rules" { 1.1pt + accent } else if kind == "zebra" { 1.2pt + accent } else if kind == "dotted" { 0.7pt + black } else if kind == "dashed" { (paint: black, thickness: 0.6pt, dash: "dashed") }
    } else if kind == "heavy" { 1.3pt + black } else if kind == "rules" { 1pt + black }
    if line != none { (table.hline(y: y, stroke: line),) } else { () }
  }
  let spans(rows) = rows.any(r => r.any(c => type(c) == dictionary and "rs" in c))
  set text(size: s.at("size", default: H.size - 0.5) * 1pt)
  set par(justify: false, leading: 0.5em)
  let pad = s.at("pad", default: H.pad)
  table(
    columns: widths(s.cols),
    align: (x, y) => al.at(x) + horizon,
    inset: (x: pad * 1.3pt, y: pad * 1pt),
    stroke: stroke,
    fill: fill,
    ..if nhead > 0 { (table.header(repeat: true, ..s.head.map(r => r.map(c => one(c, true))).flatten()),) },
    ..s.rows.map(r => r.map(c => one(c, false))).flatten(),
        ..if nhead > 1 and spans(s.head) { under(nhead) },
        ..if spans(s.rows) { under(nhead + s.rows.len()) },
      )
    }

// --- Drawings of parts ------------------------------------------------------------------------------------------

#let hatch = luma(205)
#let ld(x1, y1, x2, y2, it, ax: 0) = {
  ln(x1, y1, x2, y2, s: 0.3pt)
  tx(x2 + (if ax == 0 { 2 } else { -2 }), y2, it, ax: ax)
}

// Two electrodes around a ceramic body, from above and from the side.
#let chip(s) = canvas(s, 420, 150, {
  let (x, y, w, h) = (60, 52, 130, 62)
  let c = 26
  rc(x, y, w, h, fill: if s.g.cap { luma(235) } else { luma(70) })
  rc(x, y, c, h, fill: white)
  rc(x + w - c, y, c, h, fill: white)
  dimh(x, x + w, y - 18, y, L(s, "L"))
  dimv(y, y + h, x + w + 22, x + w, L(s, "W"), side: 1)
  let (x2, y2, t) = (250, 66, 30)
  rc(x2, y2, w, t, fill: if s.g.cap { luma(235) } else { white })
  rc(x2, y2, c, t, fill: hatch, s: thin)
  rc(x2 + w - c, y2, c, t, fill: hatch, s: thin)
  dimv(y2, y2 + t, x2 + w + 14, x2 + w, L(s, if "T" in s.dims { "T" } else { "H" }), side: 1, ax: 0.2)
  dimh(x2, x2 + c, y2 + t + 20, y2 + t, L(s, if "a" in s.dims { "a" } else { "e" }), side: -1)
  if s.g.both { dimh(x2 + w - c, x2 + w, y2 - 14, y2, L(s, "b"), side: -1) }
})

#let choke(s) = canvas(s, 420, 180, {
  let (x, y, w) = (60, 44, 104)
  rc(x, y, w, w - 4, r: 9)
  ci(x + w / 2, y + w / 2 - 2, 38)
  tx(x + w / 2, y + w / 2 - 2, text(size: 13pt)[100])
  dimh(x, x + w, y - 18, y, L(s, "L"))
  dimv(y, y + w - 4, x - 18, x, L(s, "W"), turn: true)
  rc(205, y + 36, w - 4, 46, r: 4)
  rc(209, y + 82, 18, 3, s: thin, fill: hatch)
  rc(283, y + 82, 18, 3, s: thin, fill: hatch)
  dimv(y + 36, y + 85, 322, 305, L(s, "H"))
  let bx = 340
  rc(bx, y + 14, 74, 72, r: 6)
  rc(bx, y + 28, 19, 44, s: thin, fill: hatch)
  rc(bx + 55, y + 28, 19, 44, s: thin, fill: hatch)
  dimh(bx, bx + 19, y + 104, y + 72, L(s, "e"), side: 1)
  dimv(y + 28, y + 72, bx + 37, bx + 55, L(s, "b"))
})

#let crystal(s) = canvas(s, 430, 150, {
  let (x, y, w, h) = (56, 46, 110, 74)
  rc(x, y, w, h, r: 3)
  rc(x + 5, y + 5, w - 10, h - 10, s: thin, r: 5)
  ci(x + 13, y + h - 13, 2, fill: black)
  dimh(x, x + w, y - 18, y, L(s, "L"))
  dimv(y, y + h, x - 20, x, L(s, "W"), turn: true)
  rc(200, y + 24, 84, 22)
  ln(200, y + 30, 284, y + 30)
  dimv(y + 24, y + 46, 298, 284, L(s, "H"), ax: 0.3)
  let bx = 322
  let two = s.g.n == 2
  rc(bx, y, 86, h, r: 3)
  // Seen from below, so that terminal 1 lies at the right.
  let (pw, ph) = if two { (21, 44) } else { (28, 25) }
  let at = if two { ((bx + 86 - pw, y + 15, "1"), (bx, y + 15, "2")) } else { ((bx + 86 - pw, y + h - ph, "1"), (bx, y + h - ph, "2"), (bx, y, "3"), (bx + 86 - pw, y, "4")) }
  for (px, py, n) in at {
    rc(px, py, pw, ph, s: thin, fill: luma(225))
    tx(px + pw / 2, py + ph / 2, "#" + n)
  }
  dimh(bx, bx + pw, y + h + 14, y + h, L(s, "a"), side: 1)
  dimv(if two { y + 15 } else { y }, if two { y + 59 } else { y + ph }, bx - 10, bx, L(s, "b"), side: 1)
})

#let led(s) = canvas(s, 440, 160, {
  let (x, y, w, h) = (66, 46, 112, 78)
  pg((x + 14, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y + 14))
  ci(x + w / 2, y + h / 2, 29)
  dimh(x, x + w, y - 18, y, L(s, "L"))
  dimv(y, y + h, x - 20, x, L(s, "W"), turn: true)
  tx(x + 13, y + h - 9, cell(s.pins.at(0)), ax: 0.2)
  tx(x + w - 13, y + h - 9, cell(s.pins.at(1)), ax: 0.8)
  rc(212, y + 26, 70, 26)
  dimv(y + 26, y + 52, 296, 282, L(s, "H"), ax: 0.3)
  let bx = 326
  rc(bx, y + 4, 92, 66)
  rc(bx + 4, y + 14, 24, 46, s: thin, fill: hatch)
  rc(bx + 64, y + 14, 24, 46, s: thin, fill: hatch)
  tx(bx + 16, y + 37, "1")
  tx(bx + 76, y + 37, "2")
  dimh(bx + 4, bx + 28, y + 88, y + 60, L(s, "a"), side: 1)
  dimv(y + 14, y + 60, bx + 46, bx + 64, L(s, "b"))
})

#let header-pins(s) = canvas(s, 460, if s.g.shroud { 172 } else { 160 }, {
  let shown = calc.min(s.g.n, 9)
  let p = 20
  let half = if s.g.shroud { 18 } else { 10 }
  let w = (shown - 1) * p + 2 * half
  let (x, y) = (30, 62)
  let h = if s.g.shroud { 44 } else { 20 }
  let px(i) = x + half + i * p
  let broken = s.g.n > shown
  rc(x, y, w, h)
  if s.g.shroud { rc(x + 6, y + 6, w - 12, h - 6, s: thin) }
  for i in range(shown) {
    // Of a long row the middle is left out.
    if broken and i == shown - 3 { continue }
    rc(px(i) - 2, y + h, 4, 26, s: thin)
    if not s.g.shroud { rc(px(i) - 2, y - 26, 4, 26, s: thin) } else { rc(px(i) - 2, y + 14, 4, h - 14, s: thin, fill: hatch) }
  }
  if broken {
    let bx = px(shown - 3)
    rc(bx - 5, y - 2, 10, h + 4, s: none, fill: white)
    for d in (-5, 5) { ln(bx + d - 2, y + h + 3, bx + d + 2, y - 3, s: 0.4pt) }
  }
  dimh(px(0), px(shown - 1), y + h + 44, y + h + 26, L(s, "A"))
  dimh(x, x + w, y - 44, y, L(s, "B"))
  dimh(px(0), px(1), y + h + 32, y + h + 26, L(s, "P"), side: -1)
  tx(px(0) - 5, y + h + 8, rich(s.g.first), ax: 1)
  tx(px(shown - 1) + 5, y + h + 8, rich(s.g.last), ax: 0)
  // End view.
  let ex = 310
  let ew = if s.g.shroud { 52 } else { 18 * s.g.lanes }
  rc(ex, y, ew, h)
  for l in range(s.g.lanes) {
    let q = ex + ew * (l + 0.5) / s.g.lanes
    rc(q - 2, y + h, 4, 26, s: thin)
    if not s.g.shroud { rc(q - 2, y - 26, 4, 26, s: thin) }
  }
  dimh(ex, ex + ew, y - 44, y, L(s, "W"), side: 1)
  dimv(y, y + h, ex + ew + 16, ex + ew, L(s, "H"), ax: 0.2)
  dimv(y + h, y + h + 26, ex + ew + 62, ex + ew, L(s, "T"), ax: 0.2, side: -1)
  let q = ex + ew * 0.5 / s.g.lanes
  ld(q, y + h + 20, q - 26, y + h + 42, [□ #L(s, "S")], ax: 1)
})

// Relays and switches: the body with its terminals from below, and from the side.
#let body(s) = {
  let g = s.g
  let k = calc.min(150 / g.l, 100 / g.w, 128 / g.h)
  let (w, h, t) = (g.l * k, g.w * k, g.h * k)
  let foot = calc.min(g.t * k, 24)
  let low = calc.max(h, t + foot)
  canvas(s, 460, low + 104, {
    let (x, y) = (64, 50)
    rc(x, y, w, h, r: if g.round { 2 } else { 0 })
    if g.round { ci(x + w / 2, y + h / 2, calc.min(w, h) * 0.24) }

    if g.at("face", default: "") == "digit" {
      let (a, b, u, v) = (x + w * 0.36, x + w * 0.64, y + h * 0.3, y + h * 0.7)
      let m = (u + v) / 2
      for (p, q, r, s) in ((a, u, b, u), (a, m, b, m), (a, v, b, v), (a, u, a, m), (b, u, b, m), (a, m, a, v), (b, m, b, v)) { ln(p + 2, q, r + 2, s, s: 2.4pt + luma(120)) }
      ci(b + 8, v, 1.6, fill: luma(120))
    }
    if g.at("face", default: "") == "dip" {
      for f in g.feet.filter(f => f.at(2) == 1.0) {
        let c = x + f.at(1) * w
        rc(c - 3, y + h * 0.36, 6, h * 0.28, s: thin)
        rc(c - 3, y + h * 0.5, 6, h * 0.14, s: thin, fill: hatch)
      }
    }
    let at(f) = (x + f.at(1) * w, y + 7 + f.at(2) * (h - 14))
    for f in g.feet {
      let (px, py) = at(f)
      ci(px, py, 2.6, fill: white)
      let inward = if f.at(2) == 0.0 { 9 } else { -9 }
      tx(px, py + inward, rich(f.at(0)))
    }
    let row = g.feet.filter(f => f.at(2) == g.feet.at(0).at(2))
    let ends = if s.dims.len() > 5 or not g.at("slide", default: false) { (row.at(0), row.at(-1)) } else { (row.at(0), row.at(1)) }
    let (ax1, ay1) = at(ends.at(0))
    let (bx1, by1) = at(ends.at(1))
    dimh(ax1, bx1, y + h + 20, ay1, L(s, "P"), side: 1)
    if "Q" in s.dims {
      let other = g.feet.filter(f => f.at(2) == 0.0).at(0)
      dimv(at(other).at(1), ay1, x + w + 20, x + w, L(s, "Q"), turn: h > 44)
    }
    dimh(x, x + w, y - 20, y, L(s, "L"))
    dimv(y, y + h, x - 24, x, L(s, "W"), turn: h > 44)
    let sx = 270
    let sw = calc.min(w, 110)
    let top = y + low - t - foot
    rc(sx, top, sw, t)
    if g.round { rc(sx + sw * 0.32, top - 8, sw * 0.36, 8) }
    if g.at("slide", default: false) { rc(sx + sw * 0.25, top - 10, sw * 0.2, 10, fill: hatch) }
    for q in (0.12, 0.88) { rc(sx + sw * q - 1.5, top + t, 3, foot, s: thin) }
    let over = if g.round { 8 } else { 0 }
    dimv(top - over, top + t, sx + sw + 18, sx + sw, L(s, "H"), turn: t > 44)
    dimv(top + t, top + t + foot, sx - 18, sx, L(s, "T"), side: -1)
  })
}

#let holes(s) = canvas(s, 330, 84, {
  for i in range(s.n) { for l in range(s.lanes) { ci(50 + i * 18, 26 + l * 18, 4.4) } }
  if s.n > 1 {
    ln(50, 34, 50, 60, s: 0.3pt)
    ln(68, 34, 68, 60, s: 0.3pt)
    arrow(50, 57, 1, 0)
    arrow(68, 57, -1, 0)
    ln(36, 57, 50, 57, s: 0.3pt)
    ln(68, 57, 82, 57, s: 0.3pt)
    tx(84, 57, rich(s.p), ax: 0)
  }
  let e = 50 + (s.n - 1) * 18
  ld(e + 3, 23, e + 22, 12, [ø #s.d])
})

// A body between two wires.
#let axial(s) = canvas(s, 420, 130, {
  let (x, y, w, h) = (150, 48, 110, 34)
  ln(50, y + h / 2, x, y + h / 2, s: thick)
  ln(x + w, y + h / 2, 360, y + h / 2, s: thick)
  rc(x, y, w, h, r: 6)
  if s.g.bands { for q in (0.2, 0.34, 0.48, 0.8) { rc(x + w * q, y, 5, h, s: thin, fill: hatch) } }
  dimh(x, x + w, y - 16, y, L(s, "L"))
  dimh(50, x, y + h + 24, y + h / 2, L(s, "H"), side: 1)
  dimv(y, y + h, 286, x + w, L(s, "D"), ax: 0.2)
  ld(330, y + h / 2, 344, y + h + 16, [ø #L(s, "d")])
})

// A glass or ceramic tube between two caps.
#let tube(s) = canvas(s, 380, 120, {
  let (x, y, w, h) = (90, 40, 150, 40)
  rc(x, y, w, h)
  rc(x, y - 2, 34, h + 4, fill: hatch, s: thin)
  rc(x + w - 34, y - 2, 34, h + 4, fill: hatch, s: thin)
  dimh(x, x + w, y - 18, y - 2, L(s, "L"))
  dimh(x, x + 34, y + h + 20, y + h + 2, L(s, "a"), side: 1)
  dimv(y - 2, y + h + 2, x + w + 22, x + w, L(s, "D"), ax: 0.2)
})

// A can, a disc or a box on two wires, from the front and from below.
#let radial(s) = canvas(s, 420, 210, {
  let (x, y, w, h) = (110, 44, 84, 88)
  let disc = s.g.disc
  let boxed = s.g.at("boxed", default: false)
  if disc { ci(x + w / 2, y + h / 2 - 2, 42) } else { rc(x, y, w, h, r: if boxed { 0 } else { 5 }) }
  let foot = y + h
  for px in (x + 24, x + 60) { rc(px - 2, foot - (if disc { 12 } else { 0 }), 4, 50 + (if disc { 12 } else { 0 }), s: thin, fill: white) }
  if "marks" in s.g {
    tx(x + 24, foot + 60, cell(s.g.marks.at(0)))
    tx(x + 60, foot + 60, cell(s.g.marks.at(1)))
  }
  dimh(x, x + w, y - 18, y + (if disc { h / 2 } else { 0 }), L(s, "D"))
  dimv(y, foot, x - 24, x, L(s, "H"), turn: true)
  dimv(foot, foot + 50, x - 24, x + 22, L(s, "L"), turn: true)
  dimh(x + 24, x + 60, foot + 30, foot + 20, L(s, "P"), side: 1)
  ld(x + 62, foot + 44, x + 92, foot + 54, [ø #L(s, "d")])
  if disc { rc(302, y + 28, 84, 26, r: 12) } else if boxed { rc(302, y + 14, 84, 46) } else { ci(344, y + 40, 42) }
  for px in (326, 362) { ci(px, y + 41, 2.4, fill: black) }
})

// A row of leads under a flat body.
#let sip(s) = canvas(s, 420, 160, {
  let n = s.g.n
  let step = 20
  let (x, y) = (56, 44)
  let w = n * step
  rc(x, y, w, 44)
  ci(x + 9, y + 34, 2.4, fill: black)
  for i in range(n) { rc(x + (i + 0.5) * step - 2, y + 44, 4, 36, s: thin) }
  tx(x + step / 2, y + 88, "1")
  tx(x + (n - 0.5) * step, y + 88, str(n))
  dimh(x, x + w, y - 18, y, L(s, "L"))
  dimv(y, y + 44, x - 20, x, L(s, "H"), turn: true)
  dimv(y + 44, y + 80, x - 20, x + 8, L(s, "T"), turn: true)
  dimh(x + 1.5 * step, x + 2.5 * step, y + 98, y + 80, L(s, "P"), side: 1)
  let sx = 330
  rc(sx, y, 22, 44)
  rc(sx + 9, y + 44, 4, 36, s: thin)
  dimh(sx, sx + 22, y - 18, y, L(s, "W"), side: 1)
  ld(sx + 13, y + 70, sx + 30, y + 78, L(s, "d"))
})

// A moulded diode with its bar, from above and from the side.
#let moulded(s) = canvas(s, 420, 150, {
  let (x, y, w, h) = (90, 46, 110, 70)
  rc(x, y, w, h)
  rc(x + 14, y, 7, h, s: thin, fill: black)
  rc(x - 14, y + 14, 14, h - 28, s: thin, fill: hatch)
  rc(x + w, y + 14, 14, h - 28, s: thin, fill: hatch)
  tx(x + 42, y + h - 10, cell(s.g.marks.at(0)))
  tx(x + 86, y + h - 10, cell(s.g.marks.at(1)))
  dimh(x, x + w, y - 18, y, L(s, "L"))
  dimv(y, y + h, x - 38, x, L(s, "W"), turn: true)
  dimv(y + 14, y + h - 14, x + w + 26, x + w + 14, L(s, "b"), ax: 0.2)
  rc(284, y + 12, 90, 36)
  rc(284, y + 48, 24, 4, s: thin, fill: hatch)
  rc(350, y + 48, 24, 4, s: thin, fill: hatch)
  dimv(y + 12, y + 52, 388, 374, L(s, "H"), ax: 0.2)
  dimh(284, 308, y + 68, y + 52, L(s, "a"), side: 1)
})
// Pads on the edge of a flat body, from above, and the side view.
#let castell(s) = {
  let g = s.g
  let low = g.feet.filter(f => f.at(2) == 1.0)
  let n = low.len()
  let w = calc.max(110, n * 15 + 20)
  let h = calc.max(60, w * 0.55)
  canvas(s, w + 230, h + 104, {
    let (x, y) = (62, 46)
    rc(x, y, w, h)
    if g.h > 1.5 { rc(x + w * 0.2, y + 16, w * 0.6, h - 32, s: thin) }
    for f in g.feet {
      let px = x + f.at(1) * w
      let top = f.at(2) == 0.0
      rc(px - 3.4, if top { y } else { y + h - 9 }, 6.8, 9, s: thin, fill: hatch)
      tx(px, if top { y + 14 } else { y + h - 14 }, text(size: 5.4pt, f.at(0)))
    }
    dimh(x, x + w, y - 22, y, L(s, "L"))
    dimv(y, y + h, x - 24, x, L(s, "W"), turn: true)
    dimh(x + low.at(0).at(1) * w, x + low.at(-1).at(1) * w, y + h + 24, y + h, L(s, "P"), side: 1)
    if "Q" in s.dims { dimv(y + 4, y + h - 4, x + w + 20, x + w, L(s, "Q"), ax: 0.2) }
    let sx = x + w + 74
    rc(sx, y + 24, 72, 8)
    if g.h > 1.5 { rc(sx + 12, y + 8, 48, 16) }
    dimv(y + (if g.h > 1.5 { 8 } else { 24 }), y + 32, sx + 86, sx + 72, L(s, "H"), ax: 0.2)
    dimh(sx, sx + 9, y + 50, y + 32, L(s, "T"), side: 1)
  })
}

// Threads are drawn by the thin line of their core.
#let screw(s) = canvas(s, 360, 130, {
  let (x, y) = (120, 44)
  pg((x - 26, y - 6), (x, y - 14), (x, y + 38), (x - 26, y + 30))
  rc(x, y, 130, 24)
  ln(x + 16, y + 4, x + 130, y + 4, s: 0.3pt)
  ln(x + 16, y + 20, x + 130, y + 20, s: 0.3pt)
  dimh(x, x + 130, y + 56, y + 24, L(s, "L"))
  dimv(y - 14, y + 38, x - 46, x, L(s, "D"), turn: true)
  ci(310, y + 12, 26)
  ln(298, y + 12, 322, y + 12, s: thick)
  ln(310, y, 310, y + 24, s: thick)
})

#let spacer(s) = canvas(s, 360, 130, {
  let (x, y) = (70, 40)
  rc(x, y, 150, 42)
  ln(x, y + 12, x + 150, y + 12, s: thin)
  ln(x, y + 30, x + 150, y + 30, s: thin)
  for (a, b) in ((x, x + 40), (x + 110, x + 150)) { for q in (15, 27) { ln(a, y + q, b, y + q, s: (thickness: 0.4pt, dash: "dashed")) } }
  dimh(x, x + 150, y + 66, y + 42, L(s, "L"))
  let (cx, cy) = (290, y + 21)
  pg(..range(6).map(i => (cx + 25 * calc.cos(i * 60deg), cy + 25 * calc.sin(i * 60deg))))
  ci(cx, cy, 10)
  dimv(cy - 21.6, cy + 21.6, 334, cx, L(s, "S"), ax: 0.2)
})

#let insert(s) = canvas(s, 340, 130, {
  let (x, y) = (90, 36)
  rc(x, y, 90, 50)
  for k in range(9) { ln(x + 6 + k * 9, y, x + 12 + k * 9, y + 9, s: 0.3pt) }
  for k in range(9) { ln(x + 6 + k * 9, y + 41, x + 12 + k * 9, y + 50, s: 0.3pt) }
  ln(x, y + 16, x + 90, y + 16, s: thin)
  ln(x, y + 34, x + 90, y + 34, s: thin)
  dimh(x, x + 90, y + 72, y + 50, L(s, "L"))
  dimv(y, y + 50, x - 22, x, L(s, "D"), turn: true)
  ci(270, y + 25, 25)
  ci(270, y + 25, 11)
})

#let heatsink(s) = canvas(s, 420, 150, {
  let (x, y, w, h) = (60, 44, 130, 62)
  rc(x, y + h - 10, w, 10, fill: hatch)
  for i in range(9) { rc(x + i * 15.6, y, 5, h - 10, s: thin, fill: hatch) }
  dimh(x, x + w, y - 18, y, L(s, "W"))
  dimv(y, y + h, x - 20, x, L(s, "H"), turn: true)
  dimv(y + h - 10, y + h, x + w + 22, x + w, L(s, "B"), side: 1, ax: 0.2)
  rc(270, y, 100, h)
  for i in range(8) { ln(270, y + 6 + i * 7, 370, y + 6 + i * 7, s: 0.3pt) }
  dimh(270, 370, y - 18, y, L(s, "L"))
})

#let box-figure(s) = canvas(s, 420, 150, {
  let (x, y, w, h) = (60, 44, 130, 76)
  rc(x, y, w, h, r: if s.g.lid { 6 } else { 1 })
  if s.g.lid { for (a, b) in ((10, 10), (w - 10, 10), (10, h - 10), (w - 10, h - 10)) { ci(x + a, y + b, 3.4) } }
  dimh(x, x + w, y - 18, y, L(s, "L"))
  dimv(y, y + h, x - 20, x, L(s, "W"), turn: true)
  rc(250, y + 20, 130, 40)
  if s.g.lid { ln(250, y + 32, 380, y + 32) }
  dimv(y + 20, y + 60, 398, 380, L(s, "H"), ax: 0.2)
})
// A leaded power package: front view with its hole and leads, and the side view.
#let leaded(s) = canvas(s, 420, 230, {
  let (x, y, w, h) = (110, 46, 88, 84)
  rc(x, y, w, h)
  if s.g.hole {
    ln(x, y + 26, x + w, y + 26)
    ci(x + w / 2, y + 13, 8)
    ld(x + w / 2 + 7, y + 9, x + w + 14, y - 4, [ø #L(s, "Q")])
  }
  for (i, n) in ("1", "2", "3").enumerate() {
    let px = x + 20 + i * 24
    rc(px - 3, y + h, 6, 60, s: thin)
    tx(px, y + h - 8, n)
  }
  dimh(x, x + w, y - 24, y, L(s, "E"))
  dimv(y, y + h, x - 24, x, L(s, "D"), turn: true)
  dimv(y + h, y + h + 60, x - 24, x + 17, L(s, "L"), turn: true)
  dimh(x + 20, x + 44, y + h + 76, y + h + 60, L(s, "e"), side: 1)
  dimh(x + 65, x + 71, y + h + 76, y + h + 60, L(s, "b"), side: 1)
  let sx = 290
  if s.g.hole {
    rc(sx, y, 9, h)
    rc(sx + 9, y + 26, 22, h - 26)
  } else { rc(sx, y, 31, h) }
  rc(sx + 13, y + h, 5, 60, s: thin)
  dimh(sx, sx + 31, y - 14, y, L(s, "A"))
})
// --- Inner circuits ------------------------------------------------------------------------------------------------

#let wiring(s) = canvas(s, 260, 120, {
  let f = s.feet
  rc(30, 14, 200, 92)
  let foot(x, y, n, low: true) = {
    ci(x, y, 2.4, fill: white)
    tx(x, y + (if low { 10 } else { -10 }), rich(n))
  }
  // The coil stands upright between the first terminal and the last.
  ln(62, 106, 62, 78)
  ln(62, 14, 62, 42)
  rc(50, 42, 24, 36)
  ln(50, 78, 74, 42)
  foot(62, 106, f.at(0))
  foot(62, 14, f.at(-1), low: false)
  let contact(cx, com, no, nc, up: false) = {
    // The blade leaves the common contact and rests on the closed one.
    foot(cx, 106, com)
    ln(cx, 106, cx, 74)
    ln(cx, 74, cx + (if nc == none { 12 } else { -11 }), 46, s: thick)
    if nc != none {
      ln(cx - 14, 14, cx - 14, 46)
      foot(cx - 14, 14, nc, low: false)
    }
    ln(cx + 16, 14, cx + 16, 46)
    foot(cx + 16, 14, no, low: false)
  }
  if s.poles == 0 {
    ln(150, 106, 150, 74)
    ln(150, 74, 138, 48, s: thick)
    ln(150, 14, 150, 46)
    foot(150, 106, f.at(1))
    foot(150, 14, f.at(2), low: false)
  } else if s.poles == 1 {
    // Common below in the middle, the make contact beside it, the break contact opposite.
    ln(134, 106, 134, 74)
    ln(134, 74, 160, 48, s: thick)
    ln(164, 14, 164, 46)
    ln(188, 106, 188, 60)
    ln(188, 60, 176, 60)
    foot(134, 106, f.at(1))
    foot(188, 106, f.at(2))
    foot(164, 14, f.at(3), low: false)
  } else {
    for (cx, lo) in ((130, (1, 2, 3)),) {
      for (i, k) in lo.enumerate() {
        ln(cx - 24 + i * 24, 106, cx - 24 + i * 24, 86)
        foot(cx - 24 + i * 24, 106, f.at(k))
      }
      ln(cx, 86, cx - 20, 70, s: thick)
      for (i, k) in (6, 5, 4).enumerate() {
        ln(cx - 24 + i * 24, 14, cx - 24 + i * 24, 34)
        foot(cx - 24 + i * 24, 14, f.at(k), low: false)
      }
      ln(cx, 34, cx - 20, 50, s: thick)
    }
  }
})

#let wiring-network(s) = canvas(s, 40 + s.n * 26, 84, {
  for i in range(s.n) {
    let x = 30 + i * 26
    let res = not s.bussed or i > 0
    ln(x, 24, x, 62)
    if res and (s.bussed or calc.even(i)) { rc(x - 4, 30, 8, 22, s: thin) }
    ci(x, 62, 2.2, fill: white)
    tx(x, 73, str(i + 1))
  }
  if s.bussed { ln(30, 24, 30 + (s.n - 1) * 26, 24) } else {
    for i in range(calc.quo(s.n, 2)) { ln(30 + i * 52, 24, 56 + i * 52, 24) }
  }
})

// Two windings with their dots; a middle terminal is a tap.
#let wiring-coils(s) = canvas(s, 220, 110, {
  let n = s.feet.len()
  let half = calc.quo(n, 2)
  let y(i) = 20 + i * 70 / (half - 1)
  let hump(x, up) = for k in range(7) {
    place(top + left, dx: x * 1pt, dy: (20 + k * 10) * 1pt, curve(stroke: thin, curve.move((0pt, 0pt)), curve.cubic((up * 7pt, 0pt), (up * 7pt, 10pt), (0pt, 10pt))))
  }
  hump(92, 1)
  hump(128, -1)
  for d in (108, 112) { ln(d, 18, d, 92) }
  ci(86, 26, 1.8, fill: black)
  ci(134, 26, 1.8, fill: black)
  for i in range(half) {
    ln(52, y(i), 92, y(i))
    ln(128, y(i), 168, y(i))
    ci(52, y(i), 2.2, fill: white)
    ci(168, y(i), 2.2, fill: white)
    tx(42, y(i), s.feet.at(i))
    tx(178, y(i), s.feet.at(n - 1 - i))
  }
})
#let wiring-key(s) = canvas(s, 180, 84, {
  for (y, a, b) in ((22, "1", "2"), (62, "3", "4")) {
    ln(40, y, 140, y)
    ci(40, y, 2.4, fill: white)
    ci(140, y, 2.4, fill: white)
    tx(28, y, a)
    tx(152, y, b)
  }
  ln(90, 22, 90, 36)
  ln(90, 62, 90, 48)
  ci(90, 36, 2, fill: white)
  ci(90, 48, 2, fill: white)
  ln(97, 33, 97, 51, s: thick)
  ln(97, 42, 106, 42)
})

#let wiring-slide(s) = canvas(s, 160, 76, {
  for (x, n) in ((40, "1"), (80, "2"), (120, "3")) {
    ln(x, 56, x, if n == "2" { 40 } else { 26 })
    ci(x, 56, 2.4, fill: white)
    tx(x, 67, n)
  }
  ln(80, 40, 46, 24, s: thick)
})

// One make contact per position, drawn open: the terminals of a pair face each other.
#let wiring-dip(s) = canvas(s, 40 + s.n * 26, 92, {
  for i in range(s.n) {
    let x = 34 + i * 26
    ci(x, 20, 2.4, fill: white)
    ci(x, 72, 2.4, fill: white)
    ln(x, 22.4, x, 34)
    ln(x, 69.6, x, 56)
    ln(x, 56, x + 8, 37, s: thick)
    tx(x, 10, str(2 * s.n - i))
    tx(x, 83, str(i + 1))
  }
  tx(14, 36, "ON", size: 5.5)
})

#let coupler(s) = {
  let half = calc.quo(s.n, 2)
  canvas(s, 200, half * 26 + 24, {
    let h = half * 26
    rc(50, 10, 100, h)
    ci(60, 18, 2.4)
    let y(i) = 10 + (i + 0.5) * 26
    for i in range(half) {
      ln(36, y(i), 50, y(i), s: thick)
      ln(150, y(i), 164, y(i), s: thick)
      tx(29, y(i), str(i + 1))
      tx(171, y(i), str(s.n - i))
    }
    for c in range(if s.n == 8 { 2 } else { 1 }) {
      let (a, b) = (y(2 * c), y(2 * c + 1))
      let m = (a + b) / 2
      ln(50, a, 74, a)
      ln(74, a, 74, b)
      ln(50, b, 74, b)
      let d = if c == 1 { -1 } else { 1 }
      pg(fill: black, s: thin, (69, m - 4 * d), (79, m - 4 * d), (74, m + 4 * d))
      ln(69, m + 4 * d, 79, m + 4 * d, s: thick)
      ln(86, m - 3, 97, m - 3)
      ln(86, m + 3, 97, m + 3)
      arrow(99, m - 3, 1, 0)
      arrow(99, m + 3, 1, 0)
      ln(108, m - 8, 108, m + 8, s: thick)
      ln(108, m - 3, 120, a)
      ln(108, m + 3, 120, b)
      ln(120, a, 150, a)
      ln(120, b, 150, b)
    }
  })
}

// --- Filler ------------------------------------------------------------------------------------------------------------

#let circuit(s) = canvas(s, 400, 160, {
  let (x, y, w, h) = (150, 30, 100, 100)
  rc(x, y, w, h)
  tx(x + w / 2, y + h / 2, strong(rich(s.name)))
  let part(px, py, kind, n, down: true) = {
    if kind == "C" {
      ln(px, py, px, py + 9)
      ln(px - 6, py + 9, px + 6, py + 9, s: thick)
      ln(px - 6, py + 12, px + 6, py + 12, s: thick)
      ln(px, py + 12, px, py + 21)
    } else {
      ln(px, py, px, py + 4)
      rc(px - 3, py + 4, 6, 13, s: thin)
      ln(px, py + 17, px, py + 21)
    }
    for (i, d) in (6, 4, 2).enumerate() { ln(px - d, py + 21 + i * 2, px + d, py + 21 + i * 2) }
    tx(px + 9, py + 11, kind + str(n), ax: 0)
  }
  for i in range(s.left) {
    let py = y + (i + 0.5) * h / s.left
    ln(40, py, x, py)
    ci(38, py, 2, fill: white)
    tx(32, py, ("VIN", "EN", "IN1", "IN2").at(i), ax: 1)
    if calc.even(i) and h / s.left > 30 { part(100, py, "C", i + 1) }
  }
  for i in range(s.right) {
    let py = y + (i + 0.5) * h / s.right
    if i == 0 and s.coil {
      ln(x + w, py, 272, py)
      for k in range(4) { place(top + left, dx: (272 + k * 8) * 1pt, dy: (py - 4) * 1pt, curve(stroke: thin, curve.move((0pt, 4pt)), curve.cubic((0pt, -1pt), (8pt, -1pt), (8pt, 4pt)))) }
      ln(304, py, 356, py)
      tx(288, py - 9, "L1")
    } else { ln(x + w, py, 356, py) }
    ci(358, py, 2, fill: white)
    tx(364, py, ("VOUT", "FB", "OUT1", "OUT2").at(i), ax: 0)
    if h / s.right > 30 { part(326, py, if calc.even(i) { "C" } else { "R" }, i + 5) }
  }
})

#let timing(s) = canvas(s, 380, 118, {
  let wave(y, name, edges, first) = {
    tx(34, y - 8, rich(name), ax: 1)
    let level = first
    let x = 42
    for e in edges + (370,) {
      let yy = if level { y - 16 } else { y }
      ln(x, yy, e, yy, s: thick)
      if e < 370 { ln(e, y - 16, e, y, s: thick) }
      x = e
      level = not level
    }
  }
  wave(30, s.names.at(0), range(1, 9).map(i => 42 + i * 36), false)
  wave(66, s.names.at(1), (60 + s.shift, 132 + s.shift, 204 + s.shift, 312), true)
  wave(102, s.names.at(2), (90 + s.shift, 162 + s.shift, 234 + s.shift), false)
  for x in (78, 150) { ln(x, 8, x, 108, s: (paint: luma(120), thickness: 0.3pt, dash: "dashed")) }
  tx(114, 7, rich("t_{w}"))
})

#let tape(s) = canvas(s, 420, 130, {
  rc(20, 30, 240, 70)
  for i in range(12) { ci(32 + i * 20, 40, 3.2) }
  let step = 220 / s.holes
  for i in range(s.holes) {
    rc(30 + i * step, 54, step * 0.62, 34)
    rc(33 + i * step, 57, step * 0.62 - 6, 28, s: thin, fill: hatch)
  }
  ln(60, 114, 200, 114)
  arrow(200, 114, 1, 0)
  ci(345, 65, 52)
  ci(345, 65, 20)
  ci(345, 65, 6)
  ln(345, 13, 345, 117, s: 0.3pt)
  tx(352, 65, "Ø", ax: 0)
})

#let marking(s) = canvas(s, 260, 80, {
  rc(40, 14, 92, 46)
  ci(50, 50, 2.6)
  tx(86, 29, text(size: 9pt, s.maker))
  tx(86, 46, strong(text(size: 10pt, s.code)))
  ld(104, 46, 150, 60, rich("YWW"))
  ld(100, 28, 150, 20, "Logo")
})

#let reflow(s) = canvas(s, 320, 150, {
  ln(40, 10, 40, 125)
  ln(40, 125, 300, 125)
  let pts = ((40, 118), (100, 72), (170, 60), (205, 24), (222, 22), (250, 60), (290, 104))
  for i in range(pts.len() - 1) { ln(..pts.at(i), ..pts.at(i + 1), s: thick) }
  for (y, t) in ((22, str(s.peak)), (44, "217"), (60, "200"), (72, "150")) {
    ln(40, y, 292, y, s: (paint: luma(140), thickness: 0.3pt, dash: "dashed"))
    tx(36, y, t, ax: 1)
  }
  tx(20, 6, "°C")
  tx(306, 132, "t")
})

#let block-figure(s) = canvas(s, 380, 120, {
  rc(50, 6, 280, 106, s: (thickness: thin, dash: "dashed"))
  for (i, b) in s.words.enumerate() {
    let (x, y) = (70 + calc.rem(i, 3) * 88, 16 + calc.floor(i / 3) * 50)
    rc(x, y, 64, 30)
    tx(x + 32, y + 15, rich(b))
    if calc.rem(i, 3) < 2 {
      ln(x + 64, y + 15, x + 88, y + 15)
      arrow(x + 88, y + 15, 1, 0)
    }
  }
  for (x, y) in ((42, 31), (42, 81), (338, 31), (338, 81)) { if x < 100 { ln(x, y, 70, y) } else { ln(310, y, x, y) } }
})

#let bits(s) = align(center, grid(
  columns: (46pt,) * 8,
  align: center + horizon,
  row-gutter: 2pt,
  ..range(8).map(i => text(size: 6.5pt, str(7 - i))),
  ..s.bits.map(b => box(width: 100%, stroke: 0.5pt, inset: 4pt, text(size: 7pt, b))),
))

#let raw-code(a) = text(weight: "bold", rich(a))

// The key to a part number. The pieces are boxed one by one and explained below, or led to by lines.
#let key(s) = {
  let segs = s.segments
  let n = segs.len()
  block(above: 0.6em, below: 0.8em, [#hf(size: 1.15em, cell(s.number))])
  let piece(g) = {
    block(below: 3pt, strong(rich(g.label)))
    for (a, b) in g.options { block(above: 3pt, below: 3pt, [#raw-code(a)#h(0.8em)#cell(b)]) }
  }
  let code(g) = box(stroke: 0.6pt + accent, inset: (x: 5pt, y: 3pt), hf(rich(g.code)))
  set text(size: Z - 0.8pt)
  if s.form == 2 {
    // All in one table: codes, what they are, what they may be.
    let one(it) = table.cell(align: center + horizon, it)
    table(
      columns: segs.map(g => if g.options.len() > 1 { 1.5fr } else { 1fr }), stroke: 0.5pt, inset: 4pt,
      ..segs.map(g => table.cell(align: center + horizon, fill: luma(235), hf(rich(g.code)))),
      ..segs.map(g => one(strong(rich(g.label)))),
      ..segs.map(g => { for (a, b) in g.options { block(above: 3pt, below: 3pt, [#raw-code(a)#if b.p.any(x => x.t != "") [: #cell(b)]]) } }),
    )
  } else if s.form == 3 {
    // A line from every piece down to its words, the last piece on top.
    let w = 46pt
    let words = segs.map(g => block(width: 230pt, piece(g)))
    layout(size => {
      let high = words.map(x => measure(x).height + 9pt)
      let y = 22pt
      let at = ()
      for i in range(n).rev() { at.push(y); y += high.at(i) }
      at = at.rev()
      box(width: w * n + 250pt, height: y, {
        for (i, g) in segs.enumerate() {
          let x = w * i + w / 2
          place(top + left, dx: w * i, box(width: w, height: 16pt, align(center + horizon, hf(rich(g.code)))))
          place(top + left, line(start: (x - 14pt, 17pt), end: (x + 14pt, 17pt), stroke: 0.6pt))
          place(top + left, line(start: (x, 17pt), end: (x, at.at(i) + 5pt), stroke: 0.6pt))
          place(top + left, line(start: (x, at.at(i) + 5pt), end: (w * n + 8pt, at.at(i) + 5pt), stroke: 0.6pt))
          place(top + left, dx: w * n + 12pt, dy: at.at(i), words.at(i))
        }
      })
    })
  } else if S in ("catalogue", "band", "classic", "plain", "cards") {
    grid(columns: (1fr,) * n, column-gutter: 5pt, row-gutter: 6pt, ..segs.map(g => align(center, code(g))), ..segs.map(g => align(center, line(angle: 90deg, length: 8pt, stroke: 0.5pt))), ..segs.map(piece))
  } else {
    let w = calc.min(n, 3)
    align(center, stack(dir: ltr, spacing: 3pt, ..segs.enumerate().map(((i, g)) => stack(dir: ttb, spacing: 3pt, code(g), text(size: 0.85em)[(#(i + 1))]))))
    v(4pt)
    grid(columns: (1fr,) * w, column-gutter: 10pt, row-gutter: 8pt, ..segs.enumerate().map(((i, g)) => { [(#(i + 1)) ]; piece(g) }))
  }
}

// --- Sections --------------------------------------------------------------------------------------------------------------

// A drawing too wide for its place is made smaller, never cut.
#let fit(it) = layout(size => {
  let m = measure(it)
  let k = calc.min(1, size.width / m.width)
  if k < 1 { scale(k * 100%, reflow: true, it) } else { it }
})
#let caption(s, above: false) = if s.at("cap", default: none) != none {
  let c = text(size: Z - 0.3pt, weight: if S in ("modern", "plain") { "regular" } else { "bold" }, style: if S == "ledger" { "italic" } else { "normal" }, cell(s.cap))
  block(sticky: above, above: 0.6em, below: 0.6em, width: 100%, align(if S in ("manual", "margin", "band", "edge", "ledger") { left } else { center }, c))
}

#let FIGURES = (
  "pins-dual": pins-dual, "pins-quad": pins-quad, "ballmap": ballmap, "pins-sot": pins-sot, "pins-diode": pins-diode,
  "outline-dual": outline-dual, "outline-quad": outline-quad, "outline-bga": outline-bga, "outline-sot": outline-sot, "outline-diode": outline-diode,
  "outline-module": outline-module, "lands": lands, "chip": chip, "choke": choke, "crystal": crystal, "led": led, "header": header-pins,
  "body": body, "leaded": leaded, "castell": castell, "screw": screw, "spacer": spacer, "insert": insert, "heatsink": heatsink, "box": box-figure, "axial": axial, "tube": tube, "radial": radial, "sip": sip, "moulded": moulded, "wiring-network": wiring-network, "wiring-coils": wiring-coils, "holes": holes, "wiring": wiring, "wiring-key": wiring-key, "wiring-slide": wiring-slide, "wiring-dip": wiring-dip, "coupler": coupler, "circuit": circuit,
  "timing": timing, "tape": tape, "marking": marking, "reflow": reflow, "block": block-figure,
)

#let sect(s) = {
  if "mark" in s { corner(s.mark, "a", "") }
  let k = s.kind
  if k == "p" { par(cell(s.c)) } else if k == "small" { block(above: 0.5em, below: 0.5em, text(size: Z - 1pt, cell(s.c))) } else if k == "h2" {
    block(sticky: true, above: 1.2em, below: 0.6em, hf(size: Z * 1.08, fill: if S in ("manual", "modern", "band") { accent } else { black }, [#s.no#if s.no != "" { h(0.7em) }#cell(s.t)]))
  } else if k == "table" {
    let it = tbl(s)
    block(above: 0.8em, below: 0.9em, width: 100%, {
      caption(s, above: true)
      if s.at("center", default: false) { align(center, it) } else { it }
    })
  } else if k == "lines" {
    for r in s.rows { block(above: 0.55em, below: 0.55em, cell(r)) }
  } else if k == "leaders" {
    for r in s.rows { block(above: 0.5em, below: 0.5em, width: 100%, [#cell(r.l)#h(3pt)#box(width: 1fr, repeat[.])#h(4pt)#cell(r.r)]) }
  } else if k == "graphs" {
    grid(columns: (1fr,) * s.across, column-gutter: 8pt, row-gutter: 12pt, ..s.list.map(g => align(center, fit(graph(g)))))
  } else if k == "bits" { bits(s) } else if k == "key" { block(breakable: false, width: 100%, key(s)) } else {
    let it = align(center, fit(FIGURES.at(k)(s)))
    block(width: 100%, breakable: false, above: 0.8em, below: 0.8em, {
      if s.at("frame", default: false) { block(width: 100%, stroke: 0.6pt, inset: 7pt, it) } else { it }
      caption(s)
    })
  }
}
#let items(g) = for s in g.items { sect(s) }
#let toc-mark(no, t) = [#metadata((no, t.p.map(p => plain(p.t)).join()))<toc>]
#let label(no, t) = [#no#if no != "" { h(0.6em) }#cell(t)]

// A heading as its house sets it. `no` is empty in houses that do not count.
#let heading-of(no, t) = {
  let it = label(no, t)
  let big = Z * 1.3
  let b(above: 1.5em, below: 0.7em, body) = block(sticky: true, above: above, below: below, width: 100%, body)
  if S == "band" { b(block(stroke: (left: 4pt + accent), inset: (left: 7pt, y: 2pt), hf(size: big, fill: accent, it))) } else if S == "classic" {
    b(hf(size: Z * 1.12, it))
  } else if S == "manual" { b(block(width: 100%, stroke: (bottom: 0.8pt + accent), inset: (bottom: 3pt), hf(size: big * 1.08, fill: accent, it))) } else if S == "modern" {
    b(above: 2.2em, hf(size: big * 1.25, weight: "regular", fill: accent, it))
  } else if S == "centre" { b(hf(size: Z * 1.1, [■ #it])) } else if S == "catalogue" {
    b(above: 1.1em, block(fill: accent, inset: (x: 6pt, y: 3pt), hf(size: Z * 1.05, fill: white, it)))
  } else if S == "approval" { b(hf(size: Z * 1.1, weight: "regular", underline(offset: 2pt, it))) } else if S == "typewriter" {
    b(underline(offset: 2pt, hf(size: Z * 1.05, it)))
  } else if S == "edge" { b(block(width: 100%, fill: luma(222), inset: 4pt, hf(size: Z * 1.15, it))) } else if S == "plain" {
    b(block(width: 100%, stroke: (top: 0.5pt), inset: (top: 4pt), hf(size: big, it)))
  } else if S == "cards" { b(block(fill: accent, radius: 6pt, inset: (x: 9pt, y: 5pt), hf(size: Z * 1.1, fill: white, it))) } else {
    b(hf(size: Z * 1.15, it))
  }
}

// One section in the frame of its house.
#let framed(no, t, body, toc: true) = {
  let mark = if toc { toc-mark(no, t) }
  if S == "boxed" {
    block(width: 100%, stroke: 0.7pt, above: 0.7em, below: 0.7em, inset: 0pt, {
      block(sticky: true, width: 100%, fill: accent.lighten(82%), inset: 3.5pt, below: 0pt, stroke: (bottom: 0.7pt), mark + hf(size: Z * 1.05, label(no, t)))
      block(width: 100%, inset: 6pt, above: 0pt, body)
    })
  } else if S == "margin" {
    block(width: 100%, above: 1.1em, below: 1.1em, stroke: (top: 0.7pt), inset: (top: 5pt), grid(columns: (92pt, 1fr), column-gutter: 12pt, { set par(justify: false); mark; hf(size: Z * 1.05, label(no, t)) }, body))
  } else if S == "ledger" {
    grid(columns: (84pt, 1fr), column-gutter: 14pt, { set par(justify: false); mark; text(style: "italic", size: Z * 1.1, fill: accent, label(no, t)) }, block(stroke: (left: 0.6pt + accent), inset: (left: 10pt, bottom: 12pt), body))
  } else {
    mark
    heading-of(no, t)
    body
  }
}

// --- First page --------------------------------------------------------------------------------------------------------------

#let bullets(v) = list(marker: text(size: if H.bullet in ("■", "◆", "●", "◎", "▪") { 0.75em } else { 1em }, H.bullet), spacing: 0.6em, ..v.map(x => rich(x)))
#let about = F.about.map(p => par(rich(p))).join()
#let quick = if F.quick != none { tbl(F.quick) }
#let part-of(t, body) = framed("", t, body, toc: false)
#let quick-part = if F.quick != none { part-of(F.at("quick-title"), quick) }
#let mini(t, body, fill: black) = {
  block(above: 0.9em, below: 0.6em, hf(size: Z * 1.1, fill: fill, cell(t)))
  body
}

#let contents = if F.contents {
  pagebreak(weak: true)
  block(below: 1em, hf(size: Z * 1.4, cell(F.at("contents-title"))))
  context for e in query(<toc>) {
    block(above: 0.55em, below: 0.55em, width: 100%, [#e.value.at(0)#if e.value.at(0) != "" { h(0.7em) }#e.value.at(1) #box(width: 1fr, repeat[.]) #counter(page).at(e.location()).first()])
  }
  pagebreak(weak: true)
}

#let cover = {
  // The sheet a customer signs, as makers of simple parts send it out.
  v(60pt)
  align(center, {
    hf(size: 22pt, rich(D.kind))
    v(26pt)
    hf(size: 15pt, rich(D.subtitle))
    v(6pt)
    hf(size: 15pt, D.title)
  })
  v(40pt)
  align(center, table(columns: (110pt, 200pt), stroke: 0.5pt, inset: 8pt, align: left, "No.", D.docno, "Rev.", D.rev, "Date", D.date, "Approved", "", "Checked", ""))
  v(1fr)
  align(center, hf(size: 13pt, D.maker.name))
  pagebreak()
}

#let first-page = if S == "band" {
  block(width: 100% + 2 * M, outset: 0pt, fill: accent, inset: (x: M, y: 14pt), above: 0pt, move(dx: 0pt, { hf(size: 21pt, fill: white, D.title); linebreak(); text(fill: white, size: 12pt, rich(D.subtitle)) }))
  grid(columns: (1fr, 2.1fr), column-gutter: 14pt, block(fill: tint, inset: 8pt, width: 100%, { mini(F.at("features-title"), bullets(F.features), fill: accent); mini(F.at("uses-title"), bullets(F.uses), fill: accent) }), { mini(F.at("about-title"), about, fill: accent); if F.quick != none { mini(F.at("quick-title"), quick, fill: accent) } })
} else if S == "classic" {
  align(center, { hf(size: 20pt, D.title); v(-6pt); hf(size: 12pt, rich(D.subtitle)) })
  v(4pt)
  grid(columns: (1fr, 1fr), column-gutter: 18pt, { mini(F.at("about-title"), about); if F.quick != none { mini(F.at("quick-title"), quick) } }, { mini(F.at("features-title"), bullets(F.features)); mini(F.at("uses-title"), bullets(F.uses)) })
} else if S == "boxed" {
  block(width: 100%, stroke: 0.7pt, inset: 6pt, grid(columns: (1fr, auto), align: horizon, hf(size: 15pt, D.title), hf(size: 10.5pt, fill: accent, rich(D.subtitle))))
  grid(columns: (1fr, 1fr), column-gutter: 6pt, part-of(F.at("features-title"), bullets(F.features)), part-of(F.at("uses-title"), bullets(F.uses)))
  part-of(F.at("about-title"), about)
  quick-part
} else if S == "margin" {
  block(width: 100%, fill: black, inset: (x: 8pt, y: 9pt), below: 6pt, grid(columns: (1fr, auto), align: horizon, hf(size: 17pt, fill: white, D.title), text(fill: white, rich(D.kind))))
  hf(size: 13pt, rich(D.subtitle))
  part-of(F.at("about-title"), about)
  part-of(F.at("features-title"), bullets(F.features))
  part-of(F.at("uses-title"), bullets(F.uses))
  quick-part
} else if S == "manual" {
  hf(size: 24pt, fill: accent, D.title)
  v(-10pt)
  text(size: 13pt, rich(D.subtitle))
  v(-4pt)
  text(size: Z - 0.5pt, fill: luma(90), [#rich(D.kind) – #D.rev – #D.date])
  mini(F.at("features-title"), columns(1, bullets(F.features)), fill: accent)
  mini(F.at("uses-title"), bullets(F.uses), fill: accent)
  mini(F.at("about-title"), about, fill: accent)
  if F.quick != none { mini(F.at("quick-title"), quick, fill: accent) }
} else if S == "modern" {
  v(10pt)
  hf(size: 30pt, weight: "light", D.title)
  v(-14pt)
  hf(size: 14pt, weight: "regular", fill: accent, rich(D.subtitle))
  v(6pt)
  block({ set text(size: Z + 1.5pt); about })
  grid(columns: (1fr, 1fr), column-gutter: 22pt, mini(F.at("features-title"), bullets(F.features), fill: accent), mini(F.at("uses-title"), bullets(F.uses), fill: accent))
  if F.quick != none { mini(F.at("quick-title"), quick, fill: accent) }
} else if S == "centre" {
  align(center, block(stroke: (top: 1.4pt, bottom: 1.4pt), inset: (x: 34pt, y: 8pt), { hf(size: 13pt, rich(D.subtitle)); linebreak(); hf(size: 19pt, D.title) }))
  part-of(F.at("about-title"), about)
  part-of(F.at("features-title"), bullets(F.features))
  part-of(F.at("uses-title"), bullets(F.uses))
  quick-part
} else if S == "catalogue" {
  grid(columns: (auto, 1fr), column-gutter: 14pt, align: bottom, hf(size: 24pt, fill: accent, D.title), hf(size: 13pt, rich(D.subtitle)))
  line(length: 100%, stroke: 2pt + accent)
  grid(columns: (1fr, 1fr, 1.3fr), column-gutter: 14pt, part-of(F.at("features-title"), bullets(F.features)), part-of(F.at("uses-title"), bullets(F.uses)), { part-of(F.at("about-title"), about); quick-part })
} else if S == "approval" {
  if D.cover { cover }
  align(center, hf(size: 14pt, rich(D.subtitle)))
  about
  mini(F.at("features-title"), bullets(F.features))
  mini(F.at("uses-title"), bullets(F.uses))
  if F.quick != none { mini(F.at("quick-title"), quick) }
} else if S == "typewriter" {
  grid(columns: (1fr, auto), hf(size: 14pt, D.title), align(right, { rich(D.subtitle); linebreak(); D.date }))
  line(length: 100%, stroke: (thickness: 0.7pt, dash: "dashed"))
  part-of(F.at("about-title"), about)
  part-of(F.at("features-title"), bullets(F.features))
  part-of(F.at("uses-title"), bullets(F.uses))
  quick-part
} else if S == "edge" {
  align(right, { hf(size: 24pt, fill: accent, D.title); linebreak(); hf(size: 12pt, weight: "regular", rich(D.subtitle)) })
  grid(columns: (1.3fr, 1fr), column-gutter: 16pt, { mini(F.at("about-title"), about); if F.quick != none { mini(F.at("quick-title"), quick) } }, block(stroke: (left: 1pt + accent), inset: (left: 10pt), { mini(F.at("features-title"), bullets(F.features)); mini(F.at("uses-title"), bullets(F.uses)) }))
} else if S == "plain" {
  grid(columns: (1fr, auto), align: (left, right + horizon), { hf(size: 20pt, D.title); linebreak(); hf(size: 11pt, weight: "regular", rich(D.subtitle)) }, text(size: Z, [#D.rev #linebreak() #D.date]))
  grid(columns: (1fr, 1fr), column-gutter: 16pt, part-of(F.at("features-title"), bullets(F.features)), part-of(F.at("uses-title"), bullets(F.uses)))
  part-of(F.at("about-title"), about)
  quick-part
} else if S == "cards" {
  let card(t, body) = block(width: 100%, fill: luma(246), radius: 8pt, inset: 10pt, { hf(size: Z * 1.1, fill: rgb("#d97706"), cell(t)); v(-2pt); body })
  block(width: 100%, fill: accent, radius: 10pt, inset: 16pt, { hf(size: 23pt, fill: white, D.title); linebreak(); text(fill: luma(225), size: 12pt, rich(D.subtitle)) })
  card(F.at("about-title"), about)
  grid(columns: (1fr, 1fr), column-gutter: 10pt, card(F.at("features-title"), bullets(F.features)), card(F.at("uses-title"), bullets(F.uses)))
  if F.quick != none { card(F.at("quick-title"), quick) }
} else {
  text(size: 22pt, fill: accent, D.title)
  v(-10pt)
  text(size: 13pt, style: "italic", rich(D.subtitle))
  line(length: 100%, stroke: 0.6pt + accent)
  part-of(F.at("about-title"), about)
  part-of(F.at("features-title"), bullets(F.features))
  part-of(F.at("uses-title"), bullets(F.uses))
  quick-part
}

// --- Every page ----------------------------------------------------------------------------------------------------------------

#let no = context counter(page).display()
#let all = context counter(page).final().first()
#let small(it) = text(size: Z - 1pt, it)
#let head-line = small(if S == "band" {
  context if counter(page).get().first() > 1 { grid(columns: (1fr, auto), align: horizon, text(fill: accent, weight: "bold", D.title), logo(12)); v(-5pt); line(length: 100%, stroke: 0.6pt + accent) } else { align(right, logo(15)) }
} else if S == "classic" {
  grid(columns: (1fr, auto), align: bottom, strong(D.maker.name), hf(size: 12pt, D.title))
  v(-3.5pt)
  line(length: 100%, stroke: 1.2pt)
  v(-5pt)
  line(length: 100%, stroke: 0.4pt)
} else if S == "boxed" { grid(columns: (1fr, auto), align: horizon, logo(16), [#D.docno #h(1em) #D.rev]) } else if S == "margin" {
  grid(columns: (1fr, auto), logo(11), [#D.title #h(1.5em) #no])
} else if S == "manual" {
  grid(columns: (1fr, 1fr, 1fr), align: (left, center, right), D.title, rich(D.kind), D.docno)
  v(-3.5pt)
  line(length: 100%, stroke: 0.5pt + accent)
} else if S == "modern" { align(right, logo(11)) } else if S == "centre" { grid(columns: (1fr, auto), logo(12), D.title) } else if S == "catalogue" {
  grid(columns: (auto, 1fr, auto), column-gutter: 10pt, align: horizon, logo(13), line(length: 100%, stroke: 0.6pt + accent), rich(D.subtitle))
} else if S == "approval" {
  table(columns: (1.5fr, 2fr, auto, auto), stroke: 0.6pt, inset: 4pt, align: center + horizon, table.cell(rowspan: 2, strong(D.maker.name)), table.cell(rowspan: 2, rich(D.subtitle)), "No.", D.docno, D.rev, [#no / #all])
} else if S == "typewriter" { grid(columns: (1fr, auto), D.maker.short, [- #no -]) } else if S == "edge" { align(right, [#D.title #h(1em) | #h(1em) #no]) } else if S == "plain" {
  grid(columns: (1fr, auto), align: horizon, logo(14), D.maker.name)
} else if S == "cards" { grid(columns: (1fr, auto), logo(12), text(fill: luma(110), D.title)) } else { align(center, [#D.maker.name · #D.title]) })

#let foot-line = small(if S == "band" { block(width: 100%, fill: accent, inset: 4pt, text(fill: white, grid(columns: (1fr, auto), [#D.docno #h(1em) #D.rev #h(1em) #D.date], no))) } else if S == "classic" {
  line(length: 100%, stroke: 0.4pt)
  v(-3.5pt)
  grid(columns: (1fr, 1fr, 1fr), align: (left, center, right), D.date, no, D.rev)
} else if S == "boxed" { grid(columns: (1fr, auto), D.maker.name, [#no / #all]) } else if S == "margin" { grid(columns: (1fr, auto), D.maker.name, [#D.docno, #D.rev, #D.date]) } else if S == "manual" {
  line(length: 100%, stroke: 0.5pt + accent)
  v(-3.5pt)
  grid(columns: (1fr, 1fr, 1fr), align: (left, center, right), D.maker.name, [#D.rev – #D.date], [#no / #all])
} else if S == "modern" { grid(columns: (1fr, auto), text(fill: luma(120), [#D.docno #D.rev]), text(fill: accent, size: 1.3em, no)) } else if S == "centre" { align(center, [– #no –]) } else if S == "catalogue" {
  grid(columns: (1fr, auto), [#D.maker.name #h(1em) #D.docno #h(1em) #D.date], strong(no))
} else if S == "approval" { line(length: 100%, stroke: 0.4pt); v(-3.5pt); align(right, D.date) } else if S == "typewriter" {
  line(length: 100%, stroke: (thickness: 0.7pt, dash: "dashed"))
  v(-3.5pt)
  [#D.maker.name #h(1fr) #D.docno #D.rev #D.date]
} else if S == "edge" { grid(columns: (1fr, auto), logo(11), [#D.docno · #D.rev · #D.date]) } else if S == "plain" { grid(columns: (1fr, auto, 1fr), align: (left, center, right), [© #D.maker.name], [#no / #all], D.docno) } else if S == "cards" {
  align(center, box(fill: accent, radius: 8pt, inset: (x: 9pt, y: 3pt), text(fill: white, no)))
} else { grid(columns: (1fr, auto), [#D.docno, #D.rev, #D.date], no) })

#let behind = if S == "boxed" { place(top + left, dx: 28pt, dy: 28pt, rect(width: 100% - 56pt, height: 100% - 56pt, stroke: 0.8pt)) } else if S == "edge" {
  place(top + left, rect(width: 30pt, height: 100%, fill: accent))
  place(horizon + left, dx: 8pt, rotate(-90deg, reflow: true, hf(size: 12pt, fill: white, [#D.title – #rich(D.subtitle)])))
} else if S == "catalogue" {
  place(right + top, dy: 90pt, box(width: 22pt, fill: accent, inset: (x: 5pt, y: 10pt), rotate(90deg, reflow: true, hf(size: 9pt, fill: white, rich(D.subtitle)))))
} else if S == "ledger" { place(top + left, line(start: (0pt, 12pt), end: (100%, 12pt), stroke: 4pt + accent)) }

// --- A single drawing --------------------------------------------------------------------------------------------------------------

#let zones = {
  let strip = 12pt
  place(top + left, dx: 14pt, dy: 14pt, rect(width: 100% - 28pt, height: 100% - 28pt, stroke: 0.4pt))
  place(top + left, dx: 14pt + strip, dy: 14pt + strip, rect(width: 100% - 28pt - 2 * strip, height: 100% - 28pt - 2 * strip, stroke: 1pt))
  let mark(it) = box(width: strip, height: strip, align(center + horizon, text(size: 6.5pt, it)))
  for i in range(6) {
    let x = (i + 0.5) / 6 * 100%
    for side in (top, bottom) { place(side + left, dx: x, dy: if side == top { 14pt } else { -14pt }, mark(str(6 - i))) }
  }
  for i in range(4) {
    let y = (i + 0.5) / 4 * 100%
    for side in (left, right) { place(top + side, dy: y, dx: if side == left { 14pt } else { -14pt }, mark("DCBA".at(i))) }
  }
}
#let title-block = {
  set text(size: 6.8pt)
  let named(a, b) = { text(size: 5pt, fill: luma(70), a); linebreak(); b }
  table(
    columns: (74pt, 70pt, 1fr, 62pt), stroke: 0.6pt, inset: 3.5pt, align: left + horizon,
    table.cell(rowspan: 3, { [UNLESS OTHERWISE SPECIFIED]; linebreak(); [.X ±0.3]; linebreak(); [.XX ±0.15]; linebreak(); [ANGLES ±2°]; linebreak(); [UNIT: mm] }),
    named("DRAWN", D.date), table.cell(colspan: 2, align: center + horizon, hf(size: 9.5pt, D.maker.name)),
    named("CHECKED", D.date), table.cell(colspan: 2, named("TITLE", hf(size: 9pt, rich(D.subtitle)))),
    named("SCALE", "NTS"), named("DWG NO.", strong([#D.title #h(1em) #D.docno])), named("SHEET", context [#counter(page).display() / #counter(page).final().first() #h(1fr) #D.rev]),
  )
}
#let notes = {
  set text(size: 6.8pt)
  strong[NOTES:]
  for (i, x) in F.features.slice(0, calc.min(5, F.features.len())).enumerate() { block(above: 3pt, below: 0pt, [#(i + 1). #rich(x)]) }
}
#set document(title: none, date: none)
#set page(
  paper: H.paper,
  flipped: H.flipped or D.drawing,
  margin: if D.drawing { (x: 36pt, top: 36pt, bottom: 118pt) } else { (x: M, top: if S == "approval" { 78pt } else { 66pt }, bottom: 54pt) },
  header: if not D.drawing { head-line },
  footer: if not D.drawing { foot-line },
  background: if D.drawing {
    zones
    place(bottom + right, dx: -26pt, dy: -26pt, box(width: 370pt, title-block))
    place(bottom + left, dx: 36pt, dy: -32pt, box(width: 350pt, notes))
  } else { behind },
  foreground: if D.watermark != "" { rotate(-45deg, text(font: ("Liberation Sans", H.cjk), size: D.wmsize * 1pt, weight: "bold", fill: luma(D.wmgrey).transparentize(50%), D.watermark)) },
)
#set text(font: body-font, stretch: H.stretch * 1%, size: Z, lang: D.lang, hyphenate: false, fallback: false)
#set par(justify: H.justify, leading: 0.6em, spacing: 0.85em)

#if D.drawing {
  columns(2, gutter: 18pt, for g in D.groups {
    toc-mark(g.no, g.title)
    block(sticky: true, above: 0.9em, below: 0.6em, hf(size: Z, underline(offset: 2pt, label(g.no, g.title))))
    items(g)
  })
} else {
  first-page
  contents
}
#for g in if D.drawing { () } else { D.groups } {
  if g.break and not g.landscape { pagebreak(weak: true) }
  let it = framed(g.no, g.title, items(g))
  if g.landscape and not H.flipped { page(flipped: true, it) } else { it }
}
