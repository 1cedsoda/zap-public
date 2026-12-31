#import "lib.typ": *

= Many taxonomies, one part <taxonomies>

The system has to describe a chip resistor, a microcontroller, an O-ring and whatever a catalogue like McMaster-Carr's holds. One
tree for all of it is never finished, because every category brings its own parameters.

#decision[No tree of our own as the truth][The goal is to mix and match taxonomies. A schema is
a module like a connection. A part can be classified in several at once, and all of them point to the same quantities.]

== What the largest open one shows

ETIM 11 (5,737 classes, 18,083 features; Open Data Commons Attribution Licence) was measured on 28 December 2026:

- 100 features make up 31 % of all pairs of class and feature, 1,000 make up 56 %. 10,069 features occur in one class only, but are
  only 12.5 % of the pairs: a small shared core and a very long tail.
- With classes added in random order, about 86 % of the features of the last 100 were already known from the others.
- No class is named transistor, microcontroller, integrated circuit, crystal or heat sink. It has 161 kinds of valve. No single
  taxonomy will do.

== Four layers

#table(
  columns: (auto, 1fr, 1fr),
  [Layer], [What it is], [Who changes it],
  [Quantities], [`zs-schema`: length, voltage, torque, ... with dimension, basis and conditions. The hub every schema maps to], [Rarely; by
    review],
  [Traits], [Reusable blocks with parameters, on the part or on one of its nodes (@levels): `terminals`, `thread`, `coil`, `contact`, `material`, `seal`, `two_terminal`,
    `supply`, `memory_array`, `outline`. A part has several, also the same one more than once (a relay with two contacts)], [Seldom],
  [Schemas], [ETIM, KiCad's libraries, a distributor's attributes, a customer's own list, ours: classes, features, allowed values,
    parents. Kept unchanged, with version and licence], [Whoever owns them],
  [Mappings], [From a class to traits and from a feature to `trait.parameter`, with relation, unit and basis], [Everybody, as claims with
    evidence],
)

- *A class is a name for a combination of traits.* Relay: `coil` + `contact` (1..n) + `terminals` + `outline`. Standoff: `thread` (2) +
  `length` + `material`. A new category usually needs a new combination and no code.
- *Relations are honest:* `exact`, `narrower`, `broader`, `derived` (with a formula) or `unmapped`. Two features named "voltage" are not
  the same because of the name; basis and conditions decide, as for claims (@v2-schema).
- *Open at the end.* What nobody mapped stays a free parameter of its schema, searchable and shown. It becomes part of a trait when
  independent makers or schemas use it with the same dimension and meaning.
- *Classification is a claim.* It has a source, can be disputed and can be true in several schemas. Two classes whose traits exclude each
  other are a conflict.

== Parameters live on levels, roles connect them <levels>

A regulator and a microcontroller both have pins. What a pin is does not depend on the category; what the pins do for the part does.
So a trait sits on a node, not only on the part:

#table(
  columns: (auto, 1fr, 1fr, 1fr),
  [Node], [Same for every part], [LDO], [Microcontroller],
  [Terminal], [number, name, electrical type, voltage limits, pad], [`VIN`, `VOUT`, `EN`, `GND`], [`PA0` with `digital_io`,
    `analog_input`, alternate functions],
  [Group], [members, order, shared limits], [input, output], [port A, supply domain, bus],
  [Unit], [repeated function], [one regulator; two in a dual LDO], [ADC1, UART2, timer],
  [Part], [supply, temperatures, outline], [`linear_regulator`: output voltage, dropout, noise], [`processor`, `memory`: clock, flash,
    RAM],
  [Variant], [ordering number, package, packing], [3.3 V or 5 V, SOT-23-5], [flash size, pin count],
)

- *Roles bind levels.* `linear_regulator` declares the roles `input`, `output`, `ground` and optionally `enable`, `feedback`. For this part
  `input` is pin 1. Dropout voltage is then not a loose number, but a relation between two roles under a load current.
- *The general comes from the general.* `linear_regulator` is a kind of `regulator`, which has input and output; a switching regulator
  adds a switch node. A question for "regulators" finds both, a question for dropout only those that have it.
- *Limits are inherited downwards and overridden:* part, group ("all 5 V tolerant pins"), terminal. The place where the datasheet states a
  value is kept.
- *Not only electrical:* a relay's `contact` binds three terminals, a gear's `teeth` and `bore` are features on the body, a standoff has two
  `thread` nodes, one at each end.
- *A named piece is a node too.* "Material of the inlay" and "thickness of the comb" are material and thickness of another node (trait
  `component`), not new parameters.
- *What a pin can become is not what it is.* UART1's output can be switched to three pins of a microcontroller. A role binds terminals and
  has no word for "one of these"; until it has, the choice stands only in the pin's `alternate_functions`.
- *Checks come for free:* a `linear_regulator` without a terminal for `output` is incomplete; a role bound to a pin of type "not connected"
  is a conflict. ZapDesigner can use roles to check a circuit.

=== A value has roles too

A number never stands alone. Its position is a role inside a statement, as `input` is a role inside a regulator, but on another axis:

#table(
  columns: (auto, 1fr, 1fr),
  [Axis], [Values], [Example: dropout voltage],
  [Subject], [a node, or a pair of its roles], [from `input` to `output`],
  [Quantity], [free of use and basis: voltage, length, ...], [voltage],
  [Basis], [`abs_max`, `recommended`, `guaranteed`, `typical`, `nominal`, `by_design`, `derived`, or not stated], [`guaranteed`],
  [Conditions], [other parameters or quantities with a value or a range], [output current 0.35 A],
  [Position], [`min`, `typ`, `nominal`, `max`, `step`, `unspecified`; beside them a tolerance, allowed values and the span of a series],
    [`max`],
)

- *One statement* is subject + quantity + basis + conditions + {position: number}. A position that is missing is unknown, not zero and not
  unlimited. `min` ≤ `typ` ≤ `max`, by magnitude where a sheet prints negative limits.
- *Result and condition are uses, not quantities.* 0.35 A is the result in "output current" and the condition in "dropout at 0.35 A"; both
  are the parameter `regulator.output_current`.
- *Two bases do not contradict each other*, with one exception: a typical value outside a guaranteed limit is a doubt. The first real
  regulator read had one (200 mV guaranteed in the text, 550 mV typical in the table).
- *Ids stay readable.* `supply_voltage.abs_max` splits into quantity and basis, its shape gives the position. All 48 measured properties of
  `zs-schema` go to the axes and back unchanged. The other way loses what the id has no room for: typical and maximum of one basis,
  tolerance, span, allowed values. The loss is named, not silent.

#open[Limits that depend on another value][`VDD + 0.3 V` and `0.7 VCC` stand in the sheets of both CMOS parts read. A position holds a
number. It should also be able to hold a factor and an offset to another parameter of the same part.]

== What it gives

- The same part shown, filtered and exported in the view of any schema, with the fields that could not be translated named.
- Filters come from the traits of the parts found, not from a fixed page per category: a search over screws offers thread, over
  regulators output voltage, over both only what both have.
- The questions of an extraction follow from the traits (@taxonomy), so a datasheet of an unknown category can still be read.
- Mixing on purpose: ETIM for hardware, ours for semiconductors, a customer's list on top, with a stated order when they disagree.

== Learning mappings

A model proposes a mapping from names, descriptions, units and allowed values. It is not believed: units must agree, value ranges must
be plausible, and on parts known in both schemas the values must match. What passes is a claim with its evidence, what does not goes to
review. Parameters of our own come from the makers' datasheets collected for @evaluation, not from distributors' catalogues.

== Sources of schemas

#table(
  columns: (auto, 1fr, auto),
  [Schema], [State on 28 December 2026], [Use],
  [ETIM 11], [Open licence with attribution (*verified* in its licence page); downloaded with features, values, units, synonyms], [Yes],
  [KiCad libraries], [Library and footprint names as classes; CC BY-SA], [Yes],
  [UNSPSC, ECLASS, IEC CDD], [ECLASS needs a licence for the full content; the others not checked], [Later],
  [DigiKey], [Categories and parameters through its API, under the user's key], [Tenant],
  [LCSC, JLCPCB], [Paused; `robots.txt` excludes the category pages. The attribute names already in the store stay local], [Test only],
  [Mouser], [Does not answer automated requests; its API terms are unread], [No],
  [FindChips], [Parametric search answers 403], [No],
  [McMaster-Carr], [`robots.txt` excludes the catalogue and forbids AI training on the content], [Goal of breadth, no source],
)

ETIM is loaded as it is. Its owners ask that no dialects arise, and our mapping lies beside it.

== Proof <taxonomy-proof>

Built as `crates/parts/zs-taxonomy` and `data/taxonomy`, measured on 28 December 2026. Not connected to the engine.

=== Categories set aside

Ten were drawn by a fixed seed before any trait was written, five of ours and five classes of ETIM. The traits were frozen (tag
`taxonomy-frozen`), then the ten were added as data.

#table(
  columns: (1fr, auto, auto, auto),
  [Class of ETIM], [Features], [Placed before], [Placed after],
  [Washer], [10], [8], [9],
  [Blind rivet], [11], [4], [9],
  [Wind driven ventilation], [15], [4], [9],
  [Three-way needle valve], [26], [3], [17],
  [Half-round plastic rod], [6], [5], [6],
  [*Together*], [*68*], [*24*], [*50*],
)

- It took 10 new traits beside 93, 3 new parameters on old traits and one new quantity (volume flow). The quantity is one line of Rust, so
  the goal of no code was missed by one line: quantities are a table in code.
- Our five categories have combinations now, but no feature list of their own, so no share was measured for them.

=== ETIM as a whole

#table(
  columns: (1fr, auto, auto),
  [Pairs of class and feature], [Electronics and hardware (351 classes)], [All (5,732 classes)],
  [`exact`], [44.1 %], [24.9 %],
  [`narrower`], [6.2 %], [1.2 %],
  [`broader`], [2.9 %], [1.3 %],
  [`derived`], [1.2 %], [0.3 %],
  [`unmapped`, with a reason], [1.8 %], [3.2 %],
  [no rule], [43.7 %], [69.1 %],
)

"All" uses proposals nobody looked at for the classes outside the scope. The five classes set aside are not in either column.

- *Precision by hand,* second sample, after the kinds of error of the first were corrected: 145 of 150 in scope, 93 of 100 in classes no
  rule was written for (`exact`: 74 of 77). The first sample had 128 of 150 and 86 of 100. The samples overlap in features and one reader
  judged both, from names, units and value lists; the 93 of 100 is the more honest number.
- *Splitting position and basis off the names hardly shrinks the list:* 18,079 features become 17,973 by name and dimension alone, 17,704
  without position and basis, 17,032 without conditions. Of the 6,955 numeric ones 6,211 remain. The long tail is made of real subjects
  and not of spelling.
- *A name is not enough.* "Rated current" is the contact's in a relay and the position's in a connector. A rule therefore can depend on the
  traits of the class (`with`).
- *What stays without a rule* is mostly lists of options and accessories as yes/no features, and `Model` or `Type` with values that mix
  several properties.

=== Real parts

Six datasheets of the training set were written down by hand (`data/taxonomy/examples`): a linear regulator, a microcontroller, a trimmer, a
serial memory, a heatsink and a header.

- 123 statements have a place, 55 entries stay open; one of them stands for 15 rows of bus timing. Not read: the clock, supply current and
  pin tables of the microcontroller, the drawing of the memory.
- One gap was closed on the way: the state a value holds in (read, standby, new, after test) had no place as a condition.
- Often open: thermal shutdown, leakage, protection against discharge, times of an operation, angles of travel.
- *Round trip:* the header through ETIM's connector class and back keeps 4 of 27 statements whole and 1 in part. ETIM 11 has no fitting class for
  the other five. Of the 22 lost, 12 have no feature there, 6 have one for another basis, position, word or node, and 4 had no place in
  ours either.

#open[Still to do][200 datasheets from all 48 categories; so far six parts from six. A dual regulator, a relay with two changeover contacts and
a standoff are missing, because no such sheet of the training set was free to open. The 48 categories include bins ("amplifier,
comparator or reference"), which are not one combination of traits.]
