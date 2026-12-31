# Label file, version 1 (shared contract of the truth and the synthetic set)

One JSON file per case, `data/truth/<set>/<case>.json`; a case is one document read for one orderable part in one package.

- `case`: stable id. `document`: { sha256, url|null, pages, language, revision }. `manufacturer`.
- `target`: { part (as printed), package_as_printed, terminals, package_code|null }: what is asked. Given to every labeller and method.
- `labels`, each value a *fact*: { value, page, bbox [x0,y0,x1,y1] in PDF points from the top left, text (as printed) } or
  { not_stated: true } or { ambiguous: [value, ...], reason, page, bbox } or { unreadable: true, page, bbox } (printed, but hidden
  by a watermark or the scan; excluded from scoring):
  - `pin_pages`, `drawing_pages`, `rating_pages`, `ordering_pages`: page lists (1-based), complete.
  - `pins`: [{ number, name (as printed; overbar as ~{X}; several functions as printed), type|null, function|null }]; exposed pad as number "EP"
    unless the document numbers it. `pins_complete`: bool; if false `pins_sampled`: the numbers that were drawn at random.
  - `package`: { family_as_printed, standard|null, dimensions: [{ symbol (letter in the drawing), meaning (pitch, lead_span, body_length,
    body_width, height, standoff, lead_width, lead_length, lead_thickness, pad_length, pad_width, other), min, nom, max, unit }] }.
  - `land_pattern`: the same dimension list, or not_stated.
  - `ratings`: [{ quantity, basis (abs_max, recommended, guaranteed, typical), min, typ, max, unit, conditions: [{ name, value, unit }] }].
    Which quantities are asked depends on the class of part and is listed in the guideline; all others are left out.
  - `ordering`: [{ number, package_as_printed, terminals|null, packing|null }].
- `provenance`: who labelled, model and version, date; differences and how each was decided; guideline version.

## Encoding

Enforced by `crates/parts/zs-eval/src/truth/format.rs`; an unknown field is an error. `GUIDELINE.md` ends with five complete files.

- Top level: `version` (1), `case`, `document`, `manufacturer`, `target`, `labels`, `provenance`.
- What identifies a row is plain, what was read in it is a fact, so that `not_stated` keeps its row:
  - pin: { number, name: fact, type: fact|null, function: fact|null }
  - dimension: { symbol|null, meaning, value: fact of { min, nom, max, unit } }; `land_pattern` is a list of them or
    { not_stated: true }
  - rating: { quantity, basis, conditions: [{ name, value (a string), unit|null }], value: fact of { min, typ, max, unit } }
  - ordering row: { number: fact, package_as_printed: fact, terminals: fact|null, packing: fact|null }
  - `package.family_as_printed` is a fact, `package.standard` a fact or null.
- `target.terminals` does not count the exposed pad, also where the document numbers it.
- `text` may leave something out with ` … `.
- `provenance`: { guideline, labellers: [{ name, model|null, version|null, date }], decisions: [{ field, chosen (a, b, ambiguous,
  other, none), by, reason, a, b }], remarks: [string] }; the last two may be absent.

## Sections of guideline 3

Still version 1: every field below is optional, and files without them stay valid. Which sections a case has follows from
`category` (`asks` in taxonomy.toml): `table` asks for `table` and `codes`, `mechanical` and `contacts` for the sections of that name.
`functions` asks for `group`, `use` and `alternates` of the pins. An asked section is there or `{ not_stated: true }`; one that is not asked is absent. A category that does not ask `pins` has `pins` [].

- Top level: `category` (taxonomy.toml), `class` (classes.toml: which ratings; one of the category's `classes`, absent where it has
  none).
- `labels.table_pages`, `labels.mechanical_pages`: with `table`/`codes` and with `mechanical`. The places of `contacts` and `nodes` are in
  `pin_pages`.
- **amount**: { min, nom, max, unit } or { words } or { list: [amount, ...] }. A count has the unit "". Units: whatever
  `quantities.toml` knows; they are compared by dimension. `basis` has a fifth value, `nominal`: what the part is sold as.
- `labels.pins_not_stated`: true when the sheet leaves the pinout to another file; `pins` is [] then.
- pin: also `group` (fact: bank or port), `use` (fact: user, dedicated, both), `alternates` (fact of [{ heading, name }]). `SH`, `SH1`, ... are
  soldered shield tabs; like `EP` they are not counted in `target.terminals`.
- rating: also `on` (id of a node).
- `labels.table`: [{ id, key, columns: [{ heading, quantity|null, basis|null, unit|null, conditions }], rows: [{ key, at, cells: [fact of
  amount | null] }], complete, extent }].
  - `id` is `p<page>-<n>`: the n-th table from the top left of the page it begins on. `key`: order_code, size, value, variant,
    positions, coil. Headings and row keys are plain strings; several key columns are joined with ` | `.
  - `cells` follow `columns` (key columns are none of them); null is a cell that was not drawn.
  - `complete`: every cell is labelled. Else each table has `extent` ([{ page, rows }]), each row `at` ([page, row on that page]), and
    exactly the drawn cells are labelled: of all cells of all tables of the case, `<table id>|<page>|<row on that page>|<column>` counted from 1,
    the 40 with the smallest `stable("<case>|<name>")` (`split.rs`). `zs-eval truth cells` prints them.
- `labels.codes`: { number, positions: [{ code, before, meaning, options: [{ code, means: fact of amount }], complete }] }. `before` is the
  separator printed in front; all `before` + `code` in order make `number`. `meaning`: series, size, value, tolerance, voltage, packing,
  plating, version, temperature, positions, colour, other. `complete`: all printed options are listed.
- `labels.contacts`: { always: fact of [[terminal, ...], ...] | null, positions: [{ name, returns: true|false|null, joined: fact of
  [[terminal, ...], ...] }] }. `returns`: springs back from here.
- `labels.nodes`: [{ id, level (unit, group, feature), trait, count, roles: [{ role, terminals: fact of [terminal, ...] }] }]; traits and
  roles are those of `nodes.toml`.
- `labels.mechanical`: [{ on (id of a node)|null, quantity, basis, conditions, from (what a position is measured from)|null, value: fact of
  amount }]. Quantities are those of `quantities.toml`, a number or words as it says there.
- Column quantities: those of `quantities.toml`, the meanings of a dimension, and the ratings of `zs-schema`.
