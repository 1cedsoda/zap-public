// The typesetter of the synthetic datasheets. `doc.json` says what stands where; this file only sets it and
// reports where every fact ended up (`<f>`: id, corner, page, x, y, text), so that a label's box is the
// layout's own and not an extractor's.

#let D = json("doc.json")
#let H = D.house
#let accent = rgb(H.accent)
#let cjk = H.at("cjk", default: "Noto Sans CJK SC")
#let body-font = (H.font, cjk)
#let head-font = (H.headfont, cjk)

// --- Text with overbars (`~{X}`) and subscripts (`_{X}`) ---------------------------------------------------

#let markup = regex("~\{[^}]*\}|_\{[^}]*\}|\^\{[^}]*\}")
#let rich(s) = {
  let at = 0
  for m in s.matches(markup) {
    if m.start > at { s.slice(at, m.start) }
    let t = m.text.slice(2, -1)
    if m.text.starts-with("~") { overline(offset: -0.82em, stroke: 0.05em, t) } else if m.text.starts-with("^") {
      super(typographic: false, t)
    } else { sub(typographic: false, t) }
    at = m.end
  }
  if at < s.len() { s.slice(at) }
}
#let plain(s) = s.replace(markup, m => m.text.slice(2, -1))

#let corner(id, which, text) = context {
  let p = here().position()
  [#metadata((id, which, p.page, p.x.pt(), p.y.pt(), text))<f>]
}
// The markers sit at the corners of the text's own box; position() follows rotations around it.
#let fact(id, s) = box({
  place(top + left, dy: -0.12em, corner(id, "a", plain(s)))
  rich(s)
  place(bottom + right, dy: 0.24em, corner(id, "b", plain(s)))
})
#let part(p) = {
  let c = if "f" in p { fact(p.f, p.t) } else { rich(p.t) }
  if p.at("b", default: false) { strong(c) } else { c }
}
#let cell(c) = {
  if type(c) == str { rich(c) } else {
    let ps = c.p.map(part)
    if c.at("stack", default: false) { stack(dir: ttb, spacing: 0.35em, ..ps) } else { ps.join() }
  }
}

// --- Tables ------------------------------------------------------------------------------------------------

#let widths(cols) = cols.map(c => if c == "auto" { auto } else if c.ends-with("fr") { float(c.slice(0, -2)) * 1fr } else {
  float(c.slice(0, -2)) * 1pt
})
#let aligns = ("l": left, "c": center, "r": right)

#let make-table(s) = {
  let kind = s.at("style", default: H.table)
  let nhead = s.head.len()
  let hair = s.at("hair", default: 0.5pt)
  if type(hair) != length { hair = hair * 1pt }
  let head-dark = kind in ("dark", "zebra-dark")
  let al = s.align.map(a => aligns.at(a))
  let one(c, head) = {
    let d = if type(c) == str { (p: ((t: c),)) } else { c }
    let it = cell(d)
    if head and not s.at("light-head", default: false) { it = strong(it) }
    if head and head-dark { it = text(fill: white, it) }
    if d.at("up", default: false) { it = rotate(-90deg, reflow: true, it) }
    let args = (:)
    if "cs" in d { args.colspan = d.cs }
    if "rs" in d { args.rowspan = d.rs }
    if "al" in d { args.align = aligns.at(d.al) + horizon }
    if d.at("group", default: false) { args.fill = luma(232) }
    table.cell(breakable: false, ..args, it)
  }
  let head = s.head.map(r => r.map(c => one(c, true))).flatten()
  // A row that is no list is the heading of a group; it stands again wherever the group goes on.
  let again = s.at("repeat", default: true)
  let rows = s.rows.map(r => if type(r) == dictionary {
    (table.header(level: 2, repeat: again, table.cell(colspan: s.cols.len(), fill: luma(225), align: left + horizon, strong(rich(r.group)))),)
  } else { r.map(c => one(c, false)) }).flatten()
  set text(size: s.at("size", default: H.size) * 1pt)
  set par(justify: false, leading: 0.5em)
  let pad = s.at("pad", default: H.pad)
  table(
    columns: widths(s.cols),
    align: (x, y) => al.at(x) + horizon,
    inset: (x: pad * 1.25pt, y: pad * 1pt),
    stroke: (x, y) => {
      if kind in ("grid", "dark", "tint") { hair + (if kind == "tint" { luma(90) } else { black }) } else if kind == "heavy" {
        (rest: hair + black, top: if y == 0 { 1.4pt } else { hair }, bottom: hair)
      } else if kind in ("rules", "zebra", "zebra-dark") {
        (
          top: if y == 0 { 1pt + black } else if y == nhead { 0.7pt + black } else if kind == "rules" {
            0.3pt + luma(150)
          },
          bottom: 0.7pt + (if kind == "rules" { luma(150) } else { black }),
        )
      } else { none }
    },
    fill: (x, y) => {
      if y < nhead {
        if head-dark { accent } else if kind == "tint" { accent.lighten(78%) } else if kind == "heavy" { luma(222) }
      } else if kind in ("zebra", "zebra-dark") and calc.odd(y) { luma(240) }
    },
    ..if s.head.len() > 0 { (table.header(repeat: s.at("repeat", default: true), ..head),) },
    ..rows,
  )
}

#let caption(s) = if "caption" in s {
  text(font: head-font, size: H.size * 1pt, weight: "bold", cell(s.caption))
}

// --- Drawing -----------------------------------------------------------------------------------------------

#let thin = H.at("thin", default: 0.45) * 1pt
#let thick = H.at("thick", default: 0.9) * 1pt
#let ln(x1, y1, x2, y2, s: thin) = place(top + left, line(
  start: (x1 * 1pt, y1 * 1pt),
  end: (x2 * 1pt, y2 * 1pt),
  stroke: s,
))
#let rc(x, y, w, h, s: thick, fill: none, r: 0) = place(top + left, dx: x * 1pt, dy: y * 1pt, rect(
  width: w * 1pt,
  height: h * 1pt,
  stroke: s,
  fill: fill,
  radius: r * 1pt,
))
#let ci(x, y, r, s: thin, fill: none) = place(top + left, dx: (x - r) * 1pt, dy: (y - r) * 1pt, circle(
  radius: r * 1pt,
  stroke: s,
  fill: fill,
))
#let pg(s: thick, fill: none, ..pts) = place(top + left, polygon(
  stroke: s,
  fill: fill,
  ..pts.pos().map(p => (p.at(0) * 1pt, p.at(1) * 1pt)),
))
// Text whose anchor (0 to 1 of its own box) lies on the point.
#let tx(x, y, it, ax: 0.5, ay: 0.5, bg: none, size: none) = context {
  let it = if size == none { it } else { text(size: size * 1pt, it) }
  let m = measure(it)
  place(top + left, dx: x * 1pt - m.width * ax, dy: y * 1pt - m.height * ay, box(
    width: m.width + 0.05pt,
    fill: bg,
    outset: if bg == none { 0pt } else { 1pt },
    it,
  ))
}
#let up(it) = rotate(-90deg, reflow: true, it)
#let arrow(x, y, dx, dy) = {
  // The tip at the point, pointing along (dx, dy).
  let (px, py) = (-dy, dx)
  let tip = H.at("arrow", default: "fill")
  if tip == "tick" {
    ln(x - (dx + px) * 2.4, y - (dy + py) * 2.4, x + (dx + px) * 2.4, y + (dy + py) * 2.4, s: 0.7pt)
  } else if tip == "dot" { ci(x, y, 1.1, s: none, fill: black) } else if tip == "open" {
    ln(x, y, x - dx * 5 + px * 1.7, y - dy * 5 + py * 1.7, s: 0.35pt)
    ln(x, y, x - dx * 5 - px * 1.7, y - dy * 5 - py * 1.7, s: 0.35pt)
  } else {
    pg(s: none, fill: black, (x, y), (x - dx * 4.5 + px * 1.2, y - dy * 4.5 + py * 1.2), (
      x - dx * 4.5 - px * 1.2,
      y - dy * 4.5 - py * 1.2,
    ))
  }
}
// A horizontal dimension at height y between x1 and x2, with extension lines from y0.
#let dimh(x1, x2, y, y0, it, side: 1) = {
  let o = if y > y0 { 3 } else { -3 }
  ln(x1, y0, x1, y + o, s: 0.3pt)
  ln(x2, y0, x2, y + o, s: 0.3pt)
  if x2 - x1 > 34 {
    ln(x1, y, x2, y, s: 0.3pt)
    arrow(x1, y, -1, 0)
    arrow(x2, y, 1, 0)
    tx((x1 + x2) / 2, y, it, bg: white)
  } else {
    ln(x1 - 11, y, x1, y, s: 0.3pt)
    ln(x2, y, x2 + 11, y, s: 0.3pt)
    arrow(x1, y, 1, 0)
    arrow(x2, y, -1, 0)
    if side > 0 { tx(x2 + 14, y, it, ax: 0) } else { tx(x1 - 14, y, it, ax: 1) }
  }
}
#let dimv(y1, y2, x, x0, it, side: 1, turn: false, ax: 0.5) = {
  let o = if x > x0 { 3 } else { -3 }
  ln(x0, y1, x + o, y1, s: 0.3pt)
  ln(x0, y2, x + o, y2, s: 0.3pt)
  let lab = if turn { up(it) } else { it }
  if y2 - y1 > 30 {
    ln(x, y1, x, y2, s: 0.3pt)
    arrow(x, y1, 0, -1)
    arrow(x, y2, 0, 1)
    tx(x, (y1 + y2) / 2, lab, bg: white)
  } else {
    ln(x, y1 - 11, x, y1, s: 0.3pt)
    ln(x, y2, x, y2 + 11, s: 0.3pt)
    arrow(x, y1, 0, 1)
    arrow(x, y2, 0, -1)
    if side > 0 { tx(x, y1 - 13, lab, ay: 1, ax: ax) } else { tx(x, y2 + 13, lab, ay: 0, ax: ax) }
  }
}

// A figure of fixed size. Where the document shows it as a picture only, the first pass sets it as text, reports
// the facts and the place of the figure, and the second pass puts the rendered picture there.
#let canvas(s, w, h, it) = {
  let id = s.at("fig", default: none)
  let pic = D.images.at(if id == none { "" } else { id }, default: none)
  if pic != none { image(pic, width: w * 1pt, height: h * 1pt) } else {
    box(width: w * 1pt, height: h * 1pt, {
      if id != none { place(top + left, corner("fig:" + id, "a", "")) }
      if "region" in s { place(top + left, corner("region:" + s.region, "a", "")) }
      set text(size: s.at("size", default: 7) * 1pt, font: (H.figfont, cjk))
      set par(leading: 0.3em)
      it
      if id != none { place(bottom + right, corner("fig:" + id, "b", "")) }
      if "region" in s { place(bottom + right, corner("region:" + s.region, "b", "")) }
    })
  }
}
#let page-mark(s) = if "mark" in s { corner(s.mark, "a", "") }

// --- Pin drawings -------------------------------------------------------------------------------------------

#let pins-dual(s) = {
  let n = s.pins.len()
  let half = calc.ceil(n / 2)
  let step = s.step
  let bw = s.bw
  let m = s.margin
  let bh = half * step + 6
  let (w, h) = (bw + 2 * m, bh + 16)
  let lead = s.lead
  canvas(s, w, h, {
    let y0 = 14
    rc(m, y0, bw, bh)
    if s.mark1 == "notch" {
      place(top + left, dx: (m + bw / 2 - 5) * 1pt, dy: y0 * 1pt, curve(
        stroke: thick,
        curve.move((0pt, 0pt)),
        curve.cubic((0pt, 7pt), (10pt, 7pt), (10pt, 0pt)),
      ))
    } else { ci(if s.at("mirror", default: false) { m + bw - 15 } else if s.nums == "swap" { m + bw / 2 } else { m + if s.nums == "in" { 15 } else { 7 } }, y0 + 7, 2.2, fill: if s.mark1 == "dot" { black }) }
    if s.at("title", default: "") != "" { tx(m + bw / 2, 5, rich(s.title)) }
    if s.at("inside", default: "") != "" {
      tx(m + bw / 2, y0 + bh / 2, if bh > 60 and bw < 60 { up(rich(s.inside)) } else { rich(s.inside) })
    }
    if s.at("ep", default: none) != none {
      rc(m + bw * 0.3, y0 + bh * 0.22, bw * 0.4, bh * 0.56, s: (thickness: thin, dash: "dashed"))
      tx(m + bw / 2, y0 + bh / 2, if bh > 60 { up(cell(s.ep)) } else { cell(s.ep) }, bg: white)
    }
    for (i, p) in s.pins.enumerate() {
      // From below the rows change sides.
      let first-row = i < half
      let left-side = first-row != s.at("mirror", default: false)
      let y = y0 + 3 + step * (if first-row { i } else { n - 1 - i } + 0.5)
      let num = rich(p.n)
      if s.nums == "swap" {
        // Names inside the body, numbers at the ends of the leads.
        let d = if left-side { -1 } else { 1 }
        let x = if left-side { m } else { m + bw }
        ln(x, y, x + d * 9, y, s: thick)
        tx(x + d * 12, y, num, ax: if left-side { 1 } else { 0 })
        tx(x - d * 4, y, cell(p.c), ax: if left-side { 0 } else { 1 })
      } else if left-side {
        // In a box the number stands inside, as on most outlines with wide leads.
        if lead == "box" { rc(m - 11, y - 4, 11, 8, s: thin) } else { ln(m - 9, y, m, y, s: thick) }
        if s.nums == "in" { tx(m + 3.5, y, num, ax: 0) } else { tx(m - 5.5, if lead == "box" { y } else { y - 1 }, num, ay: if lead == "box" { 0.5 } else { 1 }, size: 5.4) }
        tx(m - 13, y, cell(p.c), ax: 1)
      } else {
        if lead == "box" { rc(m + bw, y - 4, 11, 8, s: thin) } else { ln(m + bw, y, m + bw + 9, y, s: thick) }
        if s.nums == "in" { tx(m + bw - 3.5, y, num, ax: 1) } else { tx(m + bw + 5.5, if lead == "box" { y } else { y - 1 }, num, ay: if lead == "box" { 0.5 } else { 1 }, size: 5.4) }
        tx(m + bw + 13, y, cell(p.c), ax: 0)
      }
    }
  })
}

#let pins-quad(s) = {
  let n = s.pins.len()
  let (cx, cy) = (s.nx, s.ny) // pins on the horizontal sides, on the vertical ones
  let step = s.step
  let m = s.margin
  let (bw, bh) = (cx * step + 22, cy * step + 22)
  canvas(s, bw + 2 * m, bh + 2 * m, {
    if s.cut == 1 {
      pg((m + 8, m), (m + bw, m), (m + bw, m + bh), (m, m + bh), (m, m + 8))
    } else { rc(m, m, bw, bh) }
    ci(m + 11, m + 11, 2.4, fill: if s.mark1 == "dot" { black })
    if s.at("ep", default: none) != none {
      rc(m + bw * 0.24, m + bh * 0.24, bw * 0.52, bh * 0.52, s: (thickness: thin, dash: "dashed"))
      tx(m + bw / 2, m + bh * 0.62, cell(s.ep), bg: white)
    }
    if s.at("inside", default: "") != "" { tx(m + bw / 2, m + bh * 0.45, rich(s.inside), bg: white) }
    let lead(x, y, dx, dy) = if s.lead == "box" {
      if dx != 0 { rc(calc.min(x, x + dx * 9), y - 1.8, 9, 3.6, s: thin) } else {
        rc(x - 1.8, calc.min(y, y + dy * 9), 3.6, 9, s: thin)
      }
    } else { ln(x, y, x + dx * 9, y + dy * 9, s: thick) }
    for (i, p) in s.pins.enumerate() {
      let num = text(size: s.numsize * 1pt, rich(p.n))
      if i < cy {
        let y = m + 11 + (i + 0.5) * step
        lead(m, y, -1, 0)
        tx(m + 3, y, num, ax: 0)
        tx(m - 11.5, y, cell(p.c), ax: 1)
      } else if i < cy + cx {
        let x = m + 11 + (i - cy + 0.5) * step
        lead(x, m + bh, 0, 1)
        tx(x, m + bh - 3, up(num), ay: 1)
        tx(x, m + bh + 11.5, up(cell(p.c)), ay: 0)
      } else if i < 2 * cy + cx {
        let y = m + bh - 11 - (i - cy - cx + 0.5) * step
        lead(m + bw, y, 1, 0)
        tx(m + bw - 3, y, num, ax: 1)
        tx(m + bw + 11.5, y, cell(p.c), ax: 0)
      } else {
        let x = m + bw - 11 - (i - 2 * cy - cx + 0.5) * step
        lead(x, m, 0, -1)
        tx(x, m + 3, up(num), ay: 0)
        tx(x, m - 11.5, up(cell(p.c)), ay: 1)
      }
    }
  })
}

#let ballmap(s) = {
  let (nx, ny) = (s.nx, s.ny)
  let (sw, sh) = (s.sw, s.sh)
  canvas(s, nx * sw + 24, ny * sh + 22, {
    let (x0, y0) = (18, 16)
    if s.frame == "grid" {
      for i in range(nx + 1) { ln(x0 + i * sw, y0, x0 + i * sw, y0 + ny * sh) }
      for i in range(ny + 1) { ln(x0, y0 + i * sh, x0 + nx * sw, y0 + i * sh) }
    } else { rc(x0, y0, nx * sw, ny * sh) }
    for i in range(nx) { tx(x0 + (i + 0.5) * sw, 8, strong(str(i + 1))) }
    for (i, r) in s.letters.enumerate() { tx(8, y0 + (i + 0.5) * sh, strong(r)) }
    for b in s.balls {
      let (x, y) = (x0 + (b.x + 0.5) * sw, y0 + (b.y + 0.5) * sh)
      if s.frame == "grid" { tx(x, y, cell(b.c)) } else {
        ci(x, y - 3.5, 4)
        tx(x, y + 4, cell(b.c), ay: 0)
      }
    }
  })
}

// Leads by the coordinates the outline gives, names beside them; numbers only where the sheet prints them.
#let pins-sot(s) = canvas(s, 190, 118, {
  let (bx, by, bw, bh) = (35, 38, 120, 42)
  if s.tab > 0 { rc(95 - s.tab / 2, by - 12, s.tab, 12) }
  rc(bx, by, bw, bh)
  for p in s.pins {
    let x = bx + p.x * bw
    let below = p.y == 1
    if not p.at("tab", default: false) { rc(x - 5, if below { by + bh } else { by - 12 }, 10, 12) }
    let (yo, yi) = if below { (by + bh + 20, by + bh - 7) } else { (by - 19, by + 8) }
    tx(x, yo, cell(p.c))
    if p.n != "" { tx(x, yi, rich(p.n)) }
  }
  if s.at("title", default: "") != "" { tx(95, 109, rich(s.title)) }
})

#let pins-diode(s) = canvas(s, 200, 62, {
  rc(65, 14, 70, 34)
  rc(47, 24, 18, 14)
  rc(135, 24, 18, 14)
  let bx = if s.band == 0 { 70 } else { 122 }
  rc(bx, 14, 8, 34, fill: luma(60))
  for (i, p) in s.pins.enumerate() {
    tx(if i == 0 { 42 } else { 158 }, 31, cell(p.c), ax: if i == 0 { 1 } else { 0 })
    if p.n != "" { tx(if i == 0 { 56 } else { 144 }, 18, rich(p.n)) }
  }
})

#let symbol-fet(s) = canvas(s, 90, 80, {
  ln(20, 45, 36, 45)
  ln(36, 28, 36, 52)
  for y in (28, 38, 48) { ln(40, y - 3, 40, y + 5, s: thick) }
  ln(40, 29, 58, 29)
  ln(58, 29, 58, 12)
  ln(40, 50, 58, 50)
  ln(58, 40, 58, 66)
  ln(40, 40, 58, 40)
  arrow(41, 40, -1, 0)
  tx(14, 45, rich(s.l))
  tx(58, 6, rich(s.t))
  tx(58, 73, rich(s.b))
})

// --- Package drawings --------------------------------------------------------------------------------------

#let L(s, k) = cell(s.dims.at(k))
#let has(s, k) = k in s.dims
#let views = (en: ("TOP VIEW", "SIDE VIEW", "BOTTOM VIEW", "PIN 1", "SEATING PLANE", "DETAIL A"), zh: ("俯视图", "侧视图", "底视图", "1脚", "基准面", "细节A"), ja: ("上面図", "側面図", "下面図", "1番端子", "実装面", "詳細A"), de: ("Ansicht von oben", "Seitenansicht", "Ansicht von unten", "Pin 1", "Auflagefläche", "Detail A"))
#let V(i) = text(size: 6pt, views.at(D.lang).at(i))

// Two rows of leads (gull wing or no-lead) and quads. g: body, leads and spans in points.
#let outline-dual(s) = {
  let g = s.g
  let (cx, top) = (130, 48)
  let (bw, bl, span) = (g.bw, g.bl, g.span)
  let h = calc.max(top + bl + 62, 190)
  canvas(s, 440, h, {
    let x0 = cx - bw / 2
    let half = g.n / 2
    let yl(i) = top + bl / 2 + (i - (half - 1) / 2) * g.e
    for i in range(int(half)) {
      if g.span > g.bw + 1 {
        rc(cx - span / 2, yl(i) - g.b / 2, (span - bw) / 2, g.b, s: thin)
        rc(cx + bw / 2, yl(i) - g.b / 2, (span - bw) / 2, g.b, s: thin)
      } else {
        rc(x0, yl(i) - g.b / 2, g.l, g.b, s: thin)
        rc(x0 + bw - g.l, yl(i) - g.b / 2, g.l, g.b, s: thin)
      }
    }
    rc(x0, top, bw, bl)
    ci(x0 + 9, top + 9, 3)
    if s.numbers {
      tx(cx - span / 2 - 4, yl(0), rich("1"), ax: 1)
      tx(cx + span / 2 + 4, yl(half - 1), rich(str(int(half) + 1)), ax: 0)
    }
    if has(s, "E2") {
      rc(cx - g.ep.at(0) / 2, top + bl / 2 - g.ep.at(1) / 2, g.ep.at(0), g.ep.at(1), s: (thickness: thin, dash: "dashed"))
      dimh(cx - g.ep.at(0) / 2, cx + g.ep.at(0) / 2, top + bl + 24, top + bl / 2 + g.ep.at(1) / 2, L(s, "E2"))
      if has(s, "D2") { dimv(top + bl / 2 - g.ep.at(1) / 2, top + bl / 2 + g.ep.at(1) / 2, cx - span / 2 - 50, cx - g.ep.at(0) / 2, L(s, "D2"), turn: true) }
    }
    if has(s, "E1") {
      dimh(x0, x0 + bw, top - 14, top, L(s, "E1"))
      if has(s, "E") { dimh(cx - span / 2, cx + span / 2, top - 34, top - 4, L(s, "E")) }
    } else if has(s, "E") { dimh(x0, x0 + bw, top - 20, top, L(s, "E")) }
    if has(s, "D") { dimv(top, top + bl, cx + span / 2 + 32, x0 + bw, L(s, "D"), turn: s.turn) }
    if has(s, "e") { dimv(yl(half - 2), yl(half - 1), cx - span / 2 - 26, cx - span / 2, L(s, "e"), side: -1) }
    if has(s, "b") { dimv(yl(half - 1) - g.b / 2, yl(half - 1) + g.b / 2, cx + span / 2 + 13, cx + span / 2, L(s, "b"), side: -1) }
    tx(cx, h - 5, V(0))
    // End view: the body on its leads.
    let (ex, ey, a) = (320, 70, 22)
    let w = calc.min(90, bw)
    pg((ex - w / 2, ey + 6), (ex - w / 2 + 4, ey), (ex + w / 2 - 4, ey), (ex + w / 2, ey + 6), (ex + w / 2, ey + a - 3), (ex - w / 2, ey + a - 3))
    let base = ey + a + 3
    if g.span > g.bw + 1 {
      for d in (-1, 1) {
        let x = ex + d * w / 2
        pg(s: thin, (x, ey + 9), (x + d * 6, ey + 9), (x + d * 9, base - 3), (x + d * 20, base - 3), (x + d * 20, base), (x + d * 7, base), (x + d * 4, ey + 12), (x, ey + 12))
      }
      if has(s, "L") { dimh(ex + w / 2 + 8, ex + w / 2 + 20, base + 14, base, L(s, "L")) }
      if has(s, "c") {
        ln(ex - w / 2 - 7, base - 8, ex - w / 2 - 24, ey - 6, s: 0.3pt)
        tx(ex - w / 2 - 25, ey - 10, L(s, "c"), ay: 1)
      }
    } else if has(s, "L") {
      rc(ex - w / 2, ey + a - 3, 14, 3, s: thin)
      rc(ex + w / 2 - 14, ey + a - 3, 14, 3, s: thin)
      dimh(ex + w / 2 - 14, ex + w / 2, base + 14, base - 3, L(s, "L"))
    }
    ln(ex - w / 2 - 34, base, ex + w / 2 + 44, base, s: 0.3pt)
    if has(s, "A") { dimv(ey, base, ex + w / 2 + 40, ex + w / 2, L(s, "A")) }
    if has(s, "A1") { dimv(base - 6, base, ex - w / 2 - 32, ex - w / 2, L(s, "A1"), side: -1) }
    tx(ex, base + 40, V(1))
  })
}

#let outline-quad(s) = {
  let g = s.g
  let (bw, bl, span) = (g.bw, g.bl, g.span)
  let ext = (span - bw) / 2
  let top = 44 + ext
  let h = top + bl + ext + 56
  canvas(s, 460, h, {
    let cx = 44 + ext + bw / 2
    let cy = top + bl / 2
    let leaded = ext > 1
    let rows(cx, first) = {
      for i in range(g.ny) {
        let y = cy + (i - (g.ny - 1) / 2) * g.e
        for d in (-1, 1) {
          if leaded { rc(if d < 0 { cx - bw / 2 - ext } else { cx + bw / 2 }, y - g.b / 2, ext, g.b, s: 0.3pt) } else {
            rc(if d < 0 { cx - bw / 2 } else { cx + bw / 2 - g.l }, y - g.b / 2, g.l, g.b, s: 0.3pt)
          }
        }
      }
      for i in range(g.nx) {
        let x = cx + (i - (g.nx - 1) / 2) * g.e
        for d in (-1, 1) {
          if leaded { rc(x - g.b / 2, if d < 0 { cy - bl / 2 - ext } else { cy + bl / 2 }, g.b, ext, s: 0.3pt) } else {
            rc(x - g.b / 2, if d < 0 { cy - bl / 2 } else { cy + bl / 2 - g.l }, g.b, g.l, s: 0.3pt)
          }
        }
      }
    }
    // Top view: a no-lead part shows its bare body.
    rc(cx - bw / 2, top, bw, bl)
    ci(cx - bw / 2 + 10, top + 10, 3)
    if leaded { rows(cx, true) }
    if has(s, "E1") { dimh(cx - bw / 2, cx + bw / 2, top - ext - 12, top - ext, L(s, "E1")) }
    if has(s, "E") { dimh(cx - span / 2, cx + span / 2, top - ext - 30, top - ext, L(s, "E")) }
    // With leads D goes from lead tip to lead tip and D1 along the body.
    let over = if leaded { bl / 2 + ext } else { bl / 2 }
    if has(s, "D") { dimv(cy - over, cy + over, cx - span / 2 - 24, if leaded { cx - (g.nx - 1) / 2 * g.e } else { cx - bw / 2 }, L(s, "D"), turn: true) }
    if has(s, "D1") { dimv(cy - bl / 2, cy + bl / 2, cx - span / 2 - 9, cx - bw / 2, L(s, "D1"), turn: true) }
    tx(cx, h - 5, V(0))
    // Bottom view of a no-lead part, a detail of the leads otherwise.
    let bx = 285
    if not leaded {
      rc(bx - bw / 2, top, bw, bl)
      rows(bx, false)
      if has(s, "D2") {
        let (pw, ph) = (g.ep.at(0), g.ep.at(1))
        pg(s: thin, (bx - pw / 2, cy - ph / 2), (bx + pw / 2 - 6, cy - ph / 2), (bx + pw / 2, cy - ph / 2 + 6), (bx + pw / 2, cy + ph / 2), (bx - pw / 2, cy + ph / 2))
        dimh(bx - pw / 2, bx + pw / 2, cy + ph / 2 - 9, cy, L(s, "E2"))
        dimv(cy - ph / 2, cy + ph / 2, bx - pw / 2 + 9, bx, L(s, "D2"), turn: true)
      }
      if has(s, "e") {
        let y = cy - (g.ny - 1) / 2 * g.e
        dimv(y, y + g.e, bx + bw / 2 + 14, bx + bw / 2, L(s, "e"), ax: 0.2)
      }
      if has(s, "b") {
        let x = bx + (g.nx - 1) / 2 * g.e
        dimh(x - g.b / 2, x + g.b / 2, cy + bl / 2 + 12, cy + bl / 2, L(s, "b"))
      }
      if has(s, "L") { dimh(bx - bw / 2, bx - bw / 2 + g.l, cy - bl / 2 - 12, cy - bl / 2, L(s, "L"), side: -1) }
      if s.numbers { tx(bx + bw / 2 - g.l - 3, cy - (g.ny - 1) / 2 * g.e, text(size: 5.5pt)[1], ax: 1) }
      tx(bx, h - 5, V(2))
      if has(s, "A") {
        // Height at the right edge: a thin side view turned upright.
        rc(428, top, 9, bl)
        dimh(428, 437, top + bl + 28, top + bl, L(s, "A"), side: -1)
        if has(s, "A1") { dimh(437, 439.5, top - 10, top, L(s, "A1"), side: -1) }
      }
    } else {
      let (x, y) = (290, top + 6)
      pg((x, y + 5), (x + 4, y), (x + 60, y), (x + 60, y + 24), (x + 4, y + 24), (x, y + 20))
      pg(s: thin, (x + 60, y + 9), (x + 74, y + 9), (x + 82, y + 26), (x + 106, y + 26), (x + 106, y + 30), (x + 79, y + 30), (x + 71, y + 13), (x + 60, y + 13))
      ln(x - 30, y + 30, x + 124, y + 30, s: 0.3pt)
      if has(s, "A") { dimv(y, y + 30, x - 24, x, L(s, "A")) }
      if has(s, "A1") { dimv(y + 24, y + 30, x + 30, x + 30, L(s, "A1"), side: -1) }
      if has(s, "L") { dimh(x + 84, x + 106, y + 44, y + 30, L(s, "L")) }
      if has(s, "c") {
        ln(x + 76, y + 18, x + 92, y + 2, s: 0.3pt)
        tx(x + 93, y, L(s, "c"), ax: 0, ay: 1)
      }
      tx(x + 40, y + 62, V(1))
      let y2 = y + 96
      for i in range(4) { rc(x + i * 24, y2, 9, 22, s: thin) }
      ln(x - 8, y2, x + 92, y2, s: thick)
      if has(s, "e") { dimh(x + 4.5, x + 28.5, y2 + 34, y2 + 22, L(s, "e"), side: -1) }
      if has(s, "b") { dimh(x + 72, x + 81, y2 + 34, y2 + 22, L(s, "b")) }
      tx(x + 40, y2 + 52, V(5))
    }
  })
}

#let outline-bga(s) = {
  let g = s.g
  let top = 40
  let h = top + g.bl + 40
  canvas(s, 440, h, {
    let cx = 60 + g.bw / 2
    let cy = top + g.bl / 2
    rc(cx - g.bw / 2, top, g.bw, g.bl)
    ci(cx - g.bw / 2 + 9, top + 9, 3)
    dimh(cx - g.bw / 2, cx + g.bw / 2, top - 16, top, L(s, "E"))
    dimv(top, top + g.bl, cx - g.bw / 2 - 18, cx - g.bw / 2, L(s, "D"), turn: true)
    tx(cx, h - 5, V(0))
    let bx = 270
    rc(bx - g.bw / 2, top, g.bw, g.bl)
    for i in range(g.nx) { for j in range(g.ny) { ci(bx + (i - (g.nx - 1) / 2) * g.e, cy + (j - (g.ny - 1) / 2) * g.e, g.b / 2) } }
    let x = bx - (g.nx - 1) / 2 * g.e
    let y = cy + (g.ny - 1) / 2 * g.e
    dimh(x, x + g.e, top + g.bl + 12, y, L(s, "e"), side: -1)
    if has(s, "e1") { dimv(cy - (g.ny - 1) / 2 * g.e, y, bx + g.bw / 2 + 12, bx, L(s, "e1"), turn: true) }
    let lx = bx + (g.nx - 1) / 2 * g.e
    ln(lx, y, lx + 26, top + g.bl + 10, s: 0.3pt)
    tx(lx + 28, top + g.bl + 12, L(s, "b"), ax: 0)
    tx(bx, h - 5, V(2))
    let sx = 385
    rc(sx, top + 10, 9, g.bl - 20)
    for j in range(g.ny) { ci(sx + 12, cy + (j - (g.ny - 1) / 2) * calc.min(g.e, (g.bl - 26) / g.ny), 2.2) }
    dimh(sx, sx + 14.5, top + g.bl + 4, top + g.bl - 10, L(s, "A"))
    dimh(sx + 9, sx + 14.5, top - 6, top + 10, L(s, "A1"))
  })
}

// Transistor and tab outlines: leads at relative positions on two sides.
#let outline-sot(s) = {
  let g = s.g
  let (cx, top) = (125, 56)
  let (bw, bl) = (g.bl, g.bw) // drawn with the lead rows above and below
  let ext = (g.span - g.bw) / 2
  let h = top + bl + ext + 62
  canvas(s, 430, h, {
    let x0 = cx - bw / 2
    for p in g.leads {
      let x = x0 + p.x * bw
      let w = if p.tab { g.tab } else { g.b }
      rc(x - w / 2, if p.y == 1 { top + bl } else { top - ext }, w, ext, s: thin)
      if s.numbers and p.n != "" { tx(x, if p.y == 1 { top + bl - 7 } else { top + 8 }, rich(p.n)) }
    }
    rc(x0, top, bw, bl)
    if has(s, "D") { dimh(x0, x0 + bw, top - ext - 18, top, L(s, "D")) }
    if has(s, "E1") { dimv(top, top + bl, x0 + bw + 20, x0 + bw, L(s, "E1"), turn: s.turn) }
    if has(s, "E") { dimv(top - ext, top + bl + ext, x0 + bw + 48, x0 + bw, L(s, "E"), turn: s.turn) }
    let low = g.leads.filter(p => p.y == 1)
    let xs = low.map(p => x0 + p.x * bw)
    if has(s, "e") {
      if g.adjacent { dimh(xs.at(0), xs.at(1), top + bl + ext + 14, top + bl + ext, L(s, "e"), side: -1) } else {
        dimh(xs.at(0), cx, top + bl + ext + 14, top + bl + ext, L(s, "e"), side: -1)
        // The line ends at the middle of the lead on the other side, not at the next lead of this one.
        ln(cx, top - ext - 6, cx, top + bl + ext + 17, s: (paint: black, thickness: 0.3pt, dash: "dash-dotted"))
      }
    }
    if has(s, "e1") { dimh(xs.at(0), xs.at(-1), top + bl + ext + 32, top + bl + ext, L(s, "e1")) }
    if has(s, "b") { dimh(xs.at(-1) - g.b / 2, xs.at(-1) + g.b / 2, top + bl + ext + 14, top + bl + ext, L(s, "b")) }
    tx(cx, h - 5, V(0))
    let (ex, ey, w, a) = (310, 66, 50, 26)
    pg((ex - w / 2, ey + 6), (ex - w / 2 + 4, ey), (ex + w / 2 - 4, ey), (ex + w / 2, ey + 6), (ex + w / 2, ey + a), (ex - w / 2, ey + a))
    let base = ey + a + 4
    for d in (-1, 1) {
      let x = ex + d * w / 2
      pg(s: thin, (x, ey + 11), (x + d * 7, ey + 11), (x + d * 10, base - 3), (x + d * 22, base - 3), (x + d * 22, base), (x + d * 8, base), (x + d * 5, ey + 14), (x, ey + 14))
    }
    ln(ex - w / 2 - 36, base, ex + w / 2 + 46, base, s: 0.3pt)
    if has(s, "A") { dimv(ey, base, ex + w / 2 + 40, ex + w / 2, L(s, "A")) }
    if has(s, "A1") { dimv(base - 4, base, ex - w / 2 - 32, ex - w / 2, L(s, "A1"), side: -1) }
    if has(s, "L") { dimh(ex + w / 2 + 9, ex + w / 2 + 22, base + 14, base, L(s, "L")) }
    if has(s, "c") {
      ln(ex - w / 2 - 6, base - 9, ex - w / 2 - 22, ey - 6, s: 0.3pt)
      tx(ex - w / 2 - 23, ey - 9, L(s, "c"), ay: 1)
    }
    tx(ex, base + 40, V(1))
  })
}

#let outline-diode(s) = {
  let g = s.g
  canvas(s, 430, 165, {
    let (cx, top) = (125, 54)
    let x0 = cx - g.bw / 2
    let ext = (g.span - g.bw) / 2
    rc(cx - g.span / 2, top + g.bl / 2 - g.b / 2, ext, g.b, s: thin)
    rc(cx + g.bw / 2, top + g.bl / 2 - g.b / 2, ext, g.b, s: thin)
    rc(x0, top, g.bw, g.bl)
    rc(x0 + 7, top, 7, g.bl, s: thin, fill: luma(120))
    dimh(x0, x0 + g.bw, top - 14, top, L(s, "E1"))
    dimh(cx - g.span / 2, cx + g.span / 2, top - 36, top + g.bl / 2, L(s, "E"))
    dimv(top, top + g.bl, cx + g.span / 2 + 24, x0 + g.bw, L(s, "D"), turn: s.turn)
    dimv(top + g.bl / 2 - g.b / 2, top + g.bl / 2 + g.b / 2, cx - g.span / 2 - 16, cx - g.span / 2, L(s, "b"), side: -1)
    let (ex, ey) = (315, 60)
    pg((ex - 30, ey + 7), (ex - 26, ey), (ex + 26, ey), (ex + 30, ey + 7), (ex + 30, ey + 26), (ex - 30, ey + 26))
    for d in (-1, 1) {
      pg(s: thin, (ex + d * 30, ey + 12), (ex + d * 42, ey + 12), (ex + d * 42, ey + 30), (ex + d * 24, ey + 30), (ex + d * 24, ey + 27), (ex + d * 38, ey + 27), (ex + d * 38, ey + 15), (ex + d * 30, ey + 15))
    }
    ln(ex - 60, ey + 30, ex + 66, ey + 30, s: 0.3pt)
    dimv(ey, ey + 30, ex + 60, ex + 30, L(s, "A"))
    dimh(ex + 24, ex + 42, ey + 46, ey + 30, L(s, "L"))
    if has(s, "A1") { dimv(ey + 26, ey + 30, ex - 54, ex - 30, L(s, "A1"), side: -1) }
    tx(ex, ey + 72, V(1))
    tx(cx, 160, V(0))
  })
}

// Module: pins at positions in millimetres from the corner, dimensions as printed numbers.
#let outline-module(s) = {
  let g = s.g
  let k = g.k
  canvas(s, 440, g.h * k + 92, {
    let (x0, y0) = (60, 40)
    rc(x0, y0, g.w * k, g.h * k)
    for p in g.pins {
      ci(x0 + p.x * k, y0 + p.y * k, 3, fill: if p.first { black })
      if p.n != "" { tx(x0 + p.x * k + (if p.x * 2 < g.w { 7 } else { -7 }), y0 + p.y * k, rich(p.n), ax: if p.x * 2 < g.w { 0 } else { 1 }) }
    }
    dimh(x0, x0 + g.w * k, y0 - 22, y0, L(s, "E"))
    dimv(y0, y0 + g.h * k, x0 - 28, x0, L(s, "D"), turn: true)
    let l = g.pins.filter(p => p.x * 2 < g.w)
    dimv(y0 + l.at(0).y * k, y0 + l.at(1).y * k, x0 + g.w * k + 26, x0 + g.pins.at(-1).x * k + 5, L(s, "e"), side: 1)
    dimh(x0 + g.pins.at(0).x * k, x0 + g.pins.at(-1).x * k, y0 + g.h * k + 20, y0 + g.h * k, L(s, "E1"))
    tx(x0 + g.w * k / 2, y0 + g.h * k + 44, V(0))
    let sx = 330
    rc(sx, y0, 34, g.h * k)
    for p in l { rc(sx + 34, y0 + p.y * k - 1, 16, 2, s: thin) }
    dimh(sx, sx + 34, y0 - 16, y0, L(s, "A"), side: -1)
    dimh(sx + 34, sx + 50, y0 + g.h * k + 14, y0 + l.at(-1).y * k, L(s, "L"), side: -1)
    tx(sx + 17, y0 + g.h * k + 44, V(1))
  })
}

// Land pattern: two rows, a quad or a grid of lands with four dimensions.
#let lands(s) = {
  let g = s.g
  let (w, h) = (g.w + 130, g.h + 78)
  canvas(s, w, h, {
    let (cx, cy) = (60 + g.w / 2, 34 + g.h / 2)
    for p in g.pads { rc(cx + p.x - p.w / 2, cy + p.y - p.h / 2, p.w, p.h, s: thin, fill: if s.solid { luma(200) }) }
    let a = g.pads.at(0)
    // Of three lands the neighbour along the body is the one on the other side.
    let b = if g.vert { g.pads.slice(1).sorted(key: p => calc.abs(p.x - a.x)).at(0) } else { g.pads.at(1) }
    if has(s, "P") {
      if calc.abs(a.x - b.x) < 0.1 {
        dimv(cy + calc.min(a.y, b.y), cy + calc.max(a.y, b.y), cx - g.w / 2 - 16, cx + a.x, L(s, "P"))
      } else {
        dimh(cx + calc.min(a.x, b.x), cx + calc.max(a.x, b.x), cy + g.h / 2 + 16, cy + a.y, L(s, "P"), side: -1)
        if b.y < a.y { ln(cx + b.x, cy + b.y, cx + b.x, cy + a.y, s: 0.3pt) }
      }
    }
    let r = g.pads.at(g.ref)
    dimh(cx + r.x - r.w / 2, cx + r.x + r.w / 2, cy - g.h / 2 - 12, cy + r.y, L(s, "X"))
    dimv(cy + r.y - r.h / 2, cy + r.y + r.h / 2, cx + g.w / 2 + 16, cx + r.x, L(s, "Y"), side: -1)
    if has(s, "C") { if g.vert { dimv(cy + g.c1, cy + g.c2, cx - g.w / 2 - 36, cx, L(s, "C"), turn: true) } else {
      dimh(cx + g.c1, cx + g.c2, cy + g.h / 2 + 32, cy, L(s, "C"))
    } }
  })
}

// --- Filler that real sheets have ----------------------------------------------------------------------------

#let block-diagram(s) = canvas(s, 380, 150, {
  rc(50, 8, 280, 132, s: (thickness: thin, dash: "dashed"))
  for (i, b) in s.blocks.enumerate() {
    let (x, y) = (70 + calc.rem(i, 3) * 88, 22 + calc.floor(i / 3) * 56)
    rc(x, y, 64, 34)
    tx(x + 32, y + 17, box(width: 58pt, align(center, rich(b))))
    if calc.rem(i, 3) < 2 {
      ln(x + 64, y + 17, x + 88, y + 17)
      arrow(x + 88, y + 17, 1, 0)
    }
  }
  for (i, b) in s.ports.enumerate() {
    let y = 39 + calc.floor(i / 2) * 56
    if calc.even(i) {
      tx(26, y, rich(b))
      ln(42, y, 70, y)
    } else {
      ln(310, y, 338, y)
      tx(354, y, rich(b))
    }
  }
})

#let graph(s) = canvas(s, 200, 140, {
  rc(30, 8, 160, 105)
  for i in range(1, 8) { ln(30 + i * 20, 8, 30 + i * 20, 113, s: 0.25pt + luma(140)) }
  for i in range(1, 6) { ln(30, 8 + i * 17.5, 190, 8 + i * 17.5, s: 0.25pt + luma(140)) }
  for (j, c) in s.curves.enumerate() {
    place(top + left, curve(
      stroke: 0.9pt + (if calc.even(j) { black } else { accent }),
      curve.move((30pt, (113 - c.at(0)) * 1pt)),
      curve.cubic((80pt, (113 - c.at(1)) * 1pt), (130pt, (113 - c.at(2)) * 1pt), (190pt, (113 - c.at(3)) * 1pt)),
    ))
  }
  for (i, t) in s.xt.enumerate() { tx(30 + i * 40, 120, t) }
  for (i, t) in s.yt.enumerate() { tx(27, 113 - i * 35, t, ax: 1) }
  tx(110, 133, rich(s.xl))
  tx(6, 60, up(rich(s.yl)))
})

#let logo(size) = {
  let k = D.maker.logo
  let c = accent
  box(height: size * 1pt, {
    box(baseline: 20%, width: size * 1.1pt, height: size * 1pt, {
      if k == 0 { pg(s: none, fill: c, (0, size), (size / 2, 0), (size, size), (size * 0.72, size), (size / 2, size * 0.5), (size * 0.28, size)) } else if k == 1 {
        ci(size / 2, size / 2, size / 2, s: none, fill: c)
        rc(size * 0.42, 0, size * 0.16, size, s: none, fill: white)
      } else if k == 2 { for i in range(3) { rc(i * size * 0.36, size * 0.5 * (2 - i) / 2, size * 0.26, size - size * 0.5 * (2 - i) / 2, s: none, fill: c) } } else if k == 3 {
        rc(0, 0, size, size, s: size * 0.12 * 1pt + c)
        rc(size * 0.3, size * 0.3, size * 0.4, size * 0.4, s: none, fill: c)
      } else { pg(s: none, fill: c, (0, 0), (size, 0), (size * 0.6, size * 0.5), (size, size), (0, size), (size * 0.4, size * 0.5)) }
    })
    h(4pt)
    text(font: head-font, size: size * 0.8pt, weight: "bold", fill: c, D.maker.short)
  })
}

// --- Sections ------------------------------------------------------------------------------------------------

#let heading-count = counter("h1")
#let sub-count = counter("h2")
#let head1(t) = {
  heading-count.step()
  sub-count.update(0)
  let body = context {
    if H.numbered { heading-count.display() + [#h(0.8em)] }
    cell(t)
  }
  let body = text(font: head-font, size: H.size * H.h1 * 1pt, weight: "bold", body)
  v(H.size * 0.9pt, weak: true)
  let name = if type(t) == str { plain(t) } else { t.p.map(x => plain(x.t)).join() }
  block(sticky: true, width: 100%, [#metadata(name)<toc>] + if H.heading == "band" {
    block(width: 100%, fill: accent, inset: 4pt, text(fill: white, body))
  } else if H.heading == "rule" {
    block(width: 100%, stroke: (bottom: 0.8pt + black), inset: (bottom: 3pt), body)
  } else if H.heading == "accent" { text(fill: accent, body) } else { body })
  v(H.size * 0.6pt, weak: true)
}
#let head2(t) = block(sticky: true, above: H.size * 1.1pt, below: H.size * 0.6pt, {
  sub-count.step()
  text(font: head-font, size: H.size * 1.1pt, weight: "bold", context {
    if H.numbered { heading-count.display() + "." + sub-count.display() + [#h(0.8em)] }
    cell(t)
  })
})

#let sect(s) = {
  page-mark(s)
  let k = s.kind
  if k == "h1" { head1(s.t) } else if k == "h2" { head2(s.t) } else if k == "p" {
    par(cell(s.c))
  } else if k == "list" {
    list(marker: s.at("marker", default: "•"), ..s.items.map(i => cell(i)))
  } else if k == "table" {
    let it = make-table(s)
    let cap = caption(s)
    block(above: 0.9em, below: 1em, width: 100%, {
      if cap != none { block(sticky: true, below: 0.5em, width: 100%, align(if H.center { center } else { left }, cap)) }
      if s.at("center", default: false) { align(center, it) } else { it }
    })
  } else if k == "notes" {
    set text(size: (H.size - 1) * 1pt)
    for (i, n) in s.items.enumerate() { block(above: 0.4em, below: 0.4em, grid(columns: (1.6em, 1fr), rich(s.marks.at(i)), cell(n))) }
  } else if k == "leaders" {
    for r in s.rows { block(above: 0.45em, below: 0.45em, width: 100%, [#cell(r.l)#h(3pt)#box(width: 1fr, repeat[.])#h(4pt)#cell(r.r)]) }
  } else if k == "prose-pins" {
    for r in s.rows { block(above: 0.65em, below: 0.65em, [#strong(cell(r.h)) #cell(r.d)]) }
    } else if k == "contents" {
    text(font: head-font, size: H.size * H.h1 * 1pt, weight: "bold")[Contents]
    context for h in query(<toc>) {
      let at = h.location()
      let no = if H.numbered { [#heading-count.at(at).map(str).join(".")#box(width: 0.8em)] }
      block(above: 0.55em, below: 0.55em, width: 100%, [#no#h.value #box(width: 1fr, repeat[.]) #counter(page).at(at).first()])
    }
  } else if k == "rot" {
    // The page stays upright and its content lies on its side.
    pagebreak(weak: true)
    align(center + horizon, rotate(-90deg, reflow: true, block(width: s.w * 1pt, for x in s.items { sect(x) })))
    pagebreak(weak: true)
  } else if k == "pagebreak" { pagebreak(weak: true) } else if k == "gap" { v(s.pt * 1pt) } else if k == "cols" {
    columns(s.n, gutter: 16pt, for x in s.items { sect(x) })
  } else if k == "side" {
    block(width: 100%, grid(columns: widths(s.cols), column-gutter: 12pt, align: s.at("align", default: "l").clusters().map(a => aligns.at(a) + top), ..s.items.map(c => for x in c { sect(x) })))
  } else {
    let f = (
      "pins-dual": pins-dual,
      "pins-quad": pins-quad,
      "ballmap": ballmap,
      "pins-sot": pins-sot,
      "pins-diode": pins-diode,
      "fet": symbol-fet,
      "outline-dual": outline-dual,
      "outline-quad": outline-quad,
      "outline-bga": outline-bga,
      "outline-sot": outline-sot,
      "outline-diode": outline-diode,
      "outline-module": outline-module,
      "lands": lands,
      "blocks": block-diagram,
      "graph": graph,
    ).at(k)
    let it = align(center, {
      f(s)
      if "caption" in s { block(above: 0.5em, below: 0.4em, caption(s)) }
    })
    block(width: 100%, breakable: false, above: 0.9em, below: 0.9em, if s.at("frame", default: false) and k != "ballmap" {
      block(width: 100%, stroke: 0.7pt, inset: 8pt, it)
    } else { it })
  }
}

// --- Page ----------------------------------------------------------------------------------------------------

#let page-no = context {
  let n = counter(page).display()
  let all = counter(page).final().first()
  if H.pageno == "of" { [Page #n of #all] } else if H.pageno == "slash" { [#n / #all] } else if H.pageno == "zh" { [第 #n 页 共 #all 页] } else [#n]
}
#let head-line = {
  set text(size: (H.size - 0.5) * 1pt)
  if H.header == "logo" {
    grid(columns: (1fr, auto), align: (left + horizon, right + horizon), logo(15), strong(text(size: H.size * 1.35pt, D.title)))
    v(-6pt)
    line(length: 100%, stroke: 0.8pt + accent)
  } else if H.header == "text" {
    grid(columns: (1fr, auto), D.maker.name, D.kind)
    v(-3pt)
    line(length: 100%, stroke: 0.5pt)
    v(-3pt)
    grid(columns: (1fr, auto), text(size: H.size * 1.2pt, D.subtitle), text(size: H.size * 1.2pt, D.title))
    v(-3pt)
    line(length: 100%, stroke: 0.5pt)
  } else if H.header == "band" {
    block(fill: accent, width: 100%, inset: 5pt, grid(columns: (1fr, auto), text(fill: white, weight: "bold", D.title), text(fill: white, D.subtitle)))
  } else if H.header == "right" {
    grid(columns: (1fr, auto), align: (left + bottom, right), [#D.docno], [#logo(12) \ #strong(D.title)])
  } else { grid(columns: (1fr, auto), align: (left, right), strong(D.title), D.maker.name) }
}
#let foot-line = {
  set text(size: (H.size - 1.5) * 1pt)
  line(length: 100%, stroke: 0.5pt + (if H.header in ("logo", "band") { accent } else { black }))
  v(-5pt)
  grid(columns: (1fr, 1fr, 1fr), align: (left, center, right), D.foot, if H.pageno == "mid" { page-no } else { D.maker.short }, if H.pageno != "mid" { page-no } else { D.date })
}

#set document(title: none, date: none)
#set page(
  paper: H.paper,
  margin: (x: H.margin * 1pt, top: 74pt, bottom: 58pt),
  header: head-line,
  footer: foot-line,
  foreground: if D.watermark != "" {
    rotate(-H.wmangle * 1deg, text(font: "Liberation Sans", size: D.wmsize * 1pt, weight: "bold", fill: luma(D.wmgrey).transparentize(45%), D.watermark))
  },
)
#set text(font: body-font, size: H.size * 1pt, lang: D.lang, hyphenate: false, fallback: false)
#set par(justify: H.justify, leading: 0.58em, spacing: 0.9em)
#show strong: set text(weight: "bold")

#for s in D.sections { sect(s) }
