#import "lib.typ": *

= Datasheets <datasheets>

The datasheet is where almost all per-part truth lives, and it is text and drawings, not data. It is handled as
an *episode*: the raw input is kept as it came, and every fact read out of it points back at it.

== Documents and revisions

- A document is an identity; each revision is its own identity with a content hash.
- Sources of documents: offer links, manufacturer sites (fetched or browser), tenant uploads (confidential),
  manufacturer publishing.
- Related documents are the same kind: application notes, errata, PCN letters, reference designs, model
  archives.

== Extraction

Extraction proposes; it never writes truth.

+ Layout and table recovery per page (text layer when present, vision otherwise).
+ Targeted extractors, each a rule with a version: pin table and pin functions, package drawing dimensions,
  recommended land pattern, absolute maximum ratings, recommended operating conditions, electrical
  characteristics with conditions, ordering table, curves (as sampled points with axes and units).
+ Output is Zap source plus claims: a `component` with pins, meanings and guarded specs, a `package` reference,
  each value with its anchor (page, table, row) and confidence (zapdesigner `docs/05-parts.typ`: "Fields and pin
  specs proposed by an agent from a datasheet, with page references, for a person to approve").

Each extracted value passes the type check of its std definition; what fails is left out and reported.

== Checks as tests

#table(
  columns: (auto, 1fr),
  [Check], [Fails when],
  [Terminal count], [Pins mapped to terminals do not match the package outline.],
  [Pattern], [The generated footprint and the recommended land pattern differ beyond tolerance.],
  [Pin 1], [Footprint, 3D body and drawing disagree on pin 1 or orientation.],
  [Ratings], [A recommended range lies outside the absolute maximum, or units do not parse.],
  [Second source], [Extracted parametrics contradict distributor parametrics.],
  [Family], [A part differs from its series siblings where the series says they agree.],
)

== Review

Values below a confidence threshold, and every conflict, go to a review queue. A reviewer (person or
authorized agent) sees the value, the anchor rendered from the page and the competing claims, and decides; the
decision is a claim with a reason. The verification ladder of ZapDesigner applies to the result: `imported`,
`checked` (automatic checks passed), `verified` (a person confirmed it).

#risk[Drawings are hard][Pin tables extract well; package drawings with dimension tables, tolerances and
variant columns do not, yet footprints depend on them. S07 prototypes extraction on 200 real datasheets before
the rest of the pipeline is built, and measures accuracy per extractor.]

#note[Erasure][A tenant's confidential document can be erased; its text goes, a tombstone stays, and claims
that came from it are retracted.]
