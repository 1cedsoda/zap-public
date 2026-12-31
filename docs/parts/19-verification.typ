#import "lib.typ": *

= Verification: many models, one part <verification>

A part no longer has the footprint. In the live store 280 of 319 parts have two or three footprints (ours, KiCad,
LibrePCB), and package outlines have up to 53 library footprints below them. Today a fixed order picks one, and a part
counts as `verified` as soon as a reviewer stated any one value and nothing conflicts. Both are too weak.

== Three questions, kept apart

+ *Correct:* does this model fit the manufacturer's drawing?
+ *Suitable:* which of the correct ones fits this design (density, soldering, licence, CAD tool)?
+ *Consistent:* do symbol, footprint and 3D model fit each other?

#decision[Different is not wrong][Two footprints for one package can both be right: reflow or hand soldering, more or less
density, with or without thermal vias. A difference becomes a conflict only when one breaks a hard requirement.]

== The reference is the drawing, not the majority

Agreement between libraries is weak evidence. Our generator's tolerances were set by comparing with KiCad, and libraries
copy from the same standard and from each other, so three matching footprints may be one opinion. Evidence is therefore
counted by origin:

#table(
  columns: (auto, 1fr),
  [Origin], [Counts as],
  [Manufacturer's package drawing and recommended land pattern], [The reference],
  [Standard outline (JEDEC, IPC)], [Reference for the outline if the manufacturer names it],
  [KiCad, our generator], [One origin until a comparison with drawings shows them to be independent],
  [LibrePCB], [Its own origin],
  [Assembled and measured board], [The strongest],
)

== Variants instead of a list

Models of one kind are grouped by geometry: pads by number, position, size and shape within a tolerance, after removing
rotation and origin. Each group is one *variant* with its members, licence and purpose (`nominal`, `least`, `most`,
`hand solder`, `thermal vias`, `manufacturer`). The part page shows two or three variants, not twenty files. 3D models are
grouped by body, lead position and height; a coloured copy is the same variant.

== Hard requirements

#table(
  columns: (auto, 1fr),
  [Footprint], [Pad count and numbering, tab and exposed pad included. At the smallest and at the largest size the
    drawing allows, every lead lands on its pad with toe, heel and side fillet. Pads do not bridge. Holes fit the pin],
  [Symbol], [Every pin number of the package once, names and functions as in the datasheet, no pin hidden silently;
    power, input and output types plausible],
  [3D model], [Scale, origin and rotation; body and height within the drawing's limits; each lead tip above its pad and at
    board level; pin 1 at pin 1],
  [Set], [Symbol pin to pad to lead without a gap, for the same package variant],
)

== Levels, per artifact and never for the part as a whole

#table(
  columns: (auto, 1fr, 1fr),
  [Level], [Meaning], [Who],
  [`unchecked`], [Nothing or not everything required was tested], [–],
  [`consistent`], [All hard requirements that need no reference pass], [Machine],
  [`matches_drawing`], [Passes against dimensions with an anchor in this part's datasheet, read by two independent ways or
    confirmed by a person], [Machine],
  [`reviewed`], [A named person compared it with the page and signed], [Person],
  [`proven`], [Used on an assembled board, with a reference to it], [User],
  [`refuted`], [Breaks a hard requirement; kept with the reason, never offered], [Either],
)

- A record names the content hash of the model, the datasheet and its revision, the checks and their versions. If one of
  them changes, the level falls back; it is not carried over.
- A variant shares its level among members with the same geometry. A package drawing used by many parts is checked once.
- A part shows the weakest level among what the user is about to download, and says which piece it is.

== Choosing

Among variants without a failed requirement: the highest level, then the design's profile (density, soldering), then the
licence the user can accept, then the CAD tool's own library. Symbol, footprint and 3D model are chosen as a set. The
choice says why, can be changed, and is pinned by hash in the design, so a later better model never changes a board
silently.

== Is the verifier any good?

A checker that never fails anything looks perfect. It is measured like the extractors:

- *Seeded faults:* correct models with one fault: mirrored, two pins swapped, 0.5 for 0.65 mm pitch, tab numbered 2 or 4,
  wrong row span, exposed pad missing, 3D model rotated by 90° or in inches, sibling package of the same name.
- *Known good:* models confirmed against the labelled drawings of @evaluation.
- *Numbers:* faults caught per class, false alarms, and how many parts need a person. Swapped pins, mirroring and wrong
  pitch must be caught in every case where a drawing was read.

== The person's work

A queue ordered by demand times risk: parts in somebody's parts list first, power and high pin counts before resistors.
One screen per decision: the drawing, the model laid over it to scale, the failed or missing check, and three answers
(right, wrong because, cannot tell). Two people for parts with mains, batteries or more than 100 pins. A decision covers
the variant, not one file.

== Work packages

#table(
  columns: (auto, 1fr, 1fr),
  [Package], [Content], [Done when],
  [Q1], [Levels per artifact; the present part-wide `verified` is replaced], [One reviewed value no longer verifies a
    symbol],
  [Q2], [Grouping into variants with purpose], [The duplicates of the live store collapse; every group explained],
  [Q3], [Fillet check at the drawing's limits], [Runs on all parts with read dimensions],
  [Q4], [3D: scale, position, lead contact, pin 1 from STEP], [The now unchecked 3D items get a result],
  [Q5], [Seeded faults and known-good set in the gate], [Catch rate and false alarms per class are thresholds],
  [Q6], [Choice of a set with profile and reason; pinning], [Changing the profile changes the footprint, not the lock],
  [Q7], [Review screen and queue, shared with the label page], [A person clears a proposal without leaving the screen],
)
