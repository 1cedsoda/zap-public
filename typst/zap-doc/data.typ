// The data set, and what everything else of the package reads from it.

#import "words.typ": fill, word

#let format = 1
#let sans = ("IBM Plex Sans", "Noto Sans SC")
#let mono = ("IBM Plex Mono", "Noto Sans SC")
#let accent = rgb("#1f5fbf")
#let line-color = luma(205)

// The data of one context. `file` makes the path of a file of the data set from its name.
#let project(file) = {
  let manifest = json(file("zap.json"))
  assert(
    manifest.format == format,
    message: "the data has format " + str(manifest.format) + " and this package reads " + str(format),
  )
  let names = (:)
  for d in json(file(manifest.designators)) { names.insert(d.path, d.print) }
  (manifest: manifest, file: file, names: names)
}

// The answer of the query `name` (`bom`, `nets`, `positions`, `instances`, ..).
#let query(p, name) = json((p.file)(p.manifest.queries.at(name))).at("items")

// The title of the design. Needs context unless `lang` is given.
#let design-title(p, lang: auto) = {
  let lang = if lang == auto { text.lang } else { lang }
  let title = p.manifest.title.at(lang, default: p.manifest.title.en)
  if title == "" { p.manifest.project } else { title }
}

// The designators printed on the board for design paths, sorted as people count (R2 before R10).
#let designators(p, paths) = {
  let key(name) = {
    let found = name.match(regex("^(.*?)(\d+)$"))
    if found == none { (name, 0) } else { (found.captures.at(0), int(found.captures.at(1))) }
  }
  paths.map(path => p.names.at(path, default: path)).sorted(key: key)
}

// ---- drawings ---------------------------------------------------------------------------------------------------

#let _drawing(p, file, alt, mirror, args) = {
  let drawn = image((p.file)(file), alt: alt, ..args)
  if mirror { scale(x: -100%, drawn) } else { drawn }
}

#let _board(p) = {
  assert(p.manifest.board != none, message: "the design has no board")
  p.manifest.board
}

// The names of the modules that have a schematic, the root first.
#let modules(p) = p.manifest.schematics.map(s => s.module)

#let _or-empty(value) = if value == none { "" } else { value }
#let _sheet(p, module) = {
  let found = p.manifest.schematics.find(s => module in (s.module, s.file) or module in s.instances)
  assert(found != none, message: "no schematic `" + module + "`; there are " + modules(p).join(", "))
  found
}

