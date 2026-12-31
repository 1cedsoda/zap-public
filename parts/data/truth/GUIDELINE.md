# How to label a datasheet

Guideline version: `3` (goes into `provenance.guideline`). File format: FORMAT.md. What the pilot changed and why: `pilot/REPORT.md`.

You get a directory with `target.json`, `pages/*.png` and this file. **A label states what this document says about the
target part in the target package**, not what is true and not what you know. Use nothing else: no web, no library, no
memory of the part, no text layer, no other labels. If you recognise the part, still read every character.

## Working order

1. Read `target.json`: part, package, category and what it `asks`, class, ratings asked, and which pins (`pins_sampled`; `null` means
   all). Copy `category` and `class` into the file.
2. Look at **every** page once and write the page lists.
3. Label pins, package drawing, land pattern, ratings, ordering, in that order, then what else the category asks: `table` and
   `codes`, `contacts`, `mechanical`. A section that is not asked is left out, also when the sheet has it; without a question for
   pins `pins` is `[]` and `pin_pages` lists only what `nodes` are read from. An asked section the sheet has nothing about is
   `{"not_stated": true}`.
4. Enlarge everything small: `zs-eval truth crop <case> <page> <x0,y0,x1,y1> [--dpi 600]`. Always do it for dimension
   tables, for letters in drawings, for overbars and for names set upright.
5. Run `zs-eval truth validate <file>` and look again at the page for every message. Change a label only because of
   what the page shows, never to silence a message; if the page is right, say so in `provenance.remarks`.

## Facts: value, place, text

- `value` is normalised as told below; `text` is what is printed, character by character, in reading order.
- `bbox` is in PDF points from the top left: pixel times 72 / dpi of the image; a cut-out prints its own offset. The box
  holds the quoted text and as little else as possible. A few points more do not matter.
  A page whose text runs sideways is measured as the page image shows it, not as you turn it to read.
- For a table row quote the cells you used and write ` … ` for what you left out: `VCC … -0.3 … 6 … V`. The box then
  spans the row.
- A value read from a drawing without text is quoted as the characters you see. If there are none (a mark, a band), describe
  nothing: quote the nearest label that carries the meaning (`Cathode Band`).
- Quote at most one row or sentence.
- **not_stated**: you looked at every page and the document does not say it. "See package drawing 98ASA00222D", a
  link, or a dash in the cell is `not_stated`.
- **unreadable**: the value is printed, but a watermark or a fault of the scan hides characters of it at every enlargement:
  `{"unreadable": true, "page": 9, "bbox": […]}` with the box of the place. A partly covered character is read when only one
  character fits what is left of it. If the same value stands legibly elsewhere in the document under the same conditions, label
  and quote it there; a value at one voltage does not replace the hidden one of a row for a range of voltages.
  Never measure the drawing, conclude from other values or guess. One hidden part (the minimum of a range) makes the whole
  value unreadable. It is not scored.
- **You could not find it**: look at the pages again; `not_stated` needs every page.
- `null` for `type`, `function`, `standard`, `terminals`, `packing` means the same as `not_stated`; prefer `not_stated`.
- **ambiguous**: the document allows two or more readings and none is ruled out by the rules here. List all of them, give
  the reason, point at the first. Not for your own doubt.

## When the document contradicts itself

First rule that decides wins:

1. A statement about the target's own variant wins over one about the family. What the target's number says by the printed part-number
   code is such a statement: a general "±50 ppm, see options" gives way to the code that stands for ±10 ppm.
2. An erratum or revision note in the same document wins over what it corrects.
3. Pin **numbers and names**: the pin table wins over the drawing when they differ only in **spelling** (`/CE` in the
   drawing, `CE` with a bar in the table: take the table). When they give a pin a **different function or number**, the
   name is `ambiguous`; its type and function are only where the readings give different values for them too.
4. **Dimensions**: the table wins over numbers in the drawing and over the first page ("4 mm x 4 mm" is no dimension of the
   drawing).
5. **Ratings**: the ratings table wins over the feature list and running text.
6. Otherwise `ambiguous`.

## Where a fact belongs

A sheet states facts about different things. Label each once, on the level where it is printed:

- **A series, several products or versions**: only what holds for the target. A sheet for housing, contact and header has one of them
  as the target; the others appear only as `mating_part`. Alternatives that the target's number does not decide are a `list`.
- **The whole part**: the normal case, no `on`.
- **One unit, one side, one piece of it**: "per channel", "input", "each switch", "housing". The thing gets an entry in `nodes`, and the
  rating or mechanical fact points to it with `on`. "Total" is the whole part.

`nodes` holds what an `on` points to, and the roles of terminals wherever the sheet makes them clear:

- One node per unit whose terminals the sheet tells apart (each amplifier of two, each contact set of a relay, the coil), `count` 1. Equal
  units without terminals of their own are one node with their `count`. A bank or side is a `group`, a piece or a hole a `feature`.
- `trait` and `role` come from `nodes.toml`, only when the **sheet** shows them: a terminal's name, its description, a circuit symbol, a
  table. Not from what such a part usually looks like. A role without a terminal of its own is left out. No fitting trait, no node.
- `id`: the trait (`coil`), with several `contact-1`, `contact-2` in the order of their lowest terminal; for a piece its printed name in
  lower case (`housing`). A hole is `hole` with the trait `bore`.

## Page lists

A page counts when a labeller needs it for the target: `pin_pages` every table or drawing that ties numbers to names for the
target package (also the second one that repeats it, also each page of a table that goes on), the outline drawing only when it
alone gives a terminal's number, and for terminals without numbers every page that tells which end is which; `drawing_pages`
the outline drawing, its dimension table, and the land pattern; `rating_pages` tables of absolute maximum, recommended or
operating conditions of the part; `ordering_pages` tables that name orderable numbers.

`table_pages`: the value tables and the explanation of the part-number code. `mechanical_pages`: every page with a mechanical fact of
the target. Circuit diagrams and contact tables are `pin_pages`.
**Every page a value of the section is quoted from is in its list too**, such as the tape-and-reel page that gives the packing;
only `family_as_printed` and `standard` add none. Otherwise tables of contents, revision histories, tape and reel, and pages of
other packages do not count. Sorted, each page once.

## Pins

- **Number** as printed (`1`, `A7`). Without any numbers in the document: the letter or name of the terminal as printed
  (`G`, `K`, `Cathode`). Numbers printed only in the outline drawing count; join them to the names by position. Where only
  some leads carry a number (`1`, `4`, `8`), count the leads between them and check the count at the next number. A terminal with
  neither number nor name has the number `unnamed` (then `unnamed2`) and the name `not_stated`; do not conclude its name from the
  others.
- One entry per terminal. `GROUND 2, 3, 4` is three entries with the same name, page and box.
- **Name** as printed, in the case printed, from the column or drawing of the target package:
  - Overbar over a part of a name: `~{CE}`, `R/~{W}`. Marks that are printed as characters stay: `CS#`, `/CE`, `nRST`, `RST_B`.
  - Subscripts and superscripts inline without marks: V with small CC is `VCC`; V with small in is `Vin`.
  - Line breaks inside a name are dropped, a hyphen that only splits the word too: `PTD6/` + `LLWU_P15` is `PTD6/LLWU_P15`.
  - Footnote marks are not part of the name: `NC(1)` with note 1 below the table is `NC`.
  - `NC`, `N.C.`, `DNC`, `-` and similar are names. An empty name cell is `not_stated`.
- **Multiplexed pins**: the name is the column headed pin name (or signal name). All functions printed in that one cell stay,
  in order, with the printed separator. Functions in further columns (`ALT0`, `ALT1`) are left out. Without a name column:
  the first function column (`Default` before `ALT0`).
- **Stacked pins** (several terminals on one net, `VDD 4, 12, 20`): one entry each. A lead that is missing in the outline has
  no entry, and its number is skipped.
- **Exposed pad**, tab, die pad: one entry when the document shows one. Number as printed; `EP` when it has none, several
  are `EP1`, `EP2` from pin 1 on clockwise in the top view. It is not counted in `target.terminals`. Name as printed in the pin
  table or next to the pad (`Exposed Pad`, `GND`); a pad that only running text or a note mentions has the name `not_stated`. A
  tab or pad that carries the number of a lead (`2, TAB`), or that a drawing shows as one piece of metal with a lead, is that
  lead and no entry of its own.
- **Type**: the cell of the type or I/O column (`AIO`, `P`), else `not_stated`, also for a dash. Do not derive it. If a pin has
  two rows and only one states a type, that is the type.
- **One description for several pins** (one cell for several numbers, `IN1, IN2: …`, a list of signals without numbers) belongs
  to every pin it names. One printed for a single member of a group does not belong to the others: `not_stated`.
- **Function**: the description cell up to the first full stop, semicolon or line break that ends a phrase, at most 12 words.
  A sign standing alone (`–`, `/`) is no word. Overbars are written as in names. No description: `not_stated`.
- **Which variant**: when columns or drawings differ per package or part, only the target's. The target's package code
  (`package_code`) or outline name tells which. If the document never says which column is the target's and they differ,
  `ambiguous`.
- **More than 100 terminals**: label exactly the numbers in `pins_sampled` (40, drawn by hash with the printed seed), set
  `pins_complete` to `false` and copy the list. Then count all terminals of the target package in the table or map; if
  the count is not `target.terminals`, write `pin count: <n>` into `remarks`.

Parts whose terminals are not simply numbered:

- **Named by the drawing only**: the name is number and name at once. Several of one name are `DC-`, `DC-#2`, `DC-#3`, row by row from the
  top left of the drawing that shows the terminals; all have the name `DC-`.
- **Two numbers at one terminal** (`11 (7)`): the one outside the brackets; which one counts otherwise stands in `remarks`.
- **Pegs, posts, bosses and support pins** that only hold the part are no pins. Their holes are mechanical facts. A **soldered tab of a
  shield or a holding tab** is an entry, not counted in `target.terminals`: its printed number or name, else `SH`, or `SH1`, `SH2` from
  the top left on, with the name `not_stated`.
- **Several units** have one list of pins; the units are `nodes`.
- **A ball map** gives number (row letter, column number) and name; a table beside it wins as usual. A map cut into pieces is one map. An
  empty place is no ball.
- **Further columns** are labelled when the category asks `functions`: `alternates` holds
  every function printed in a column or cell of its own, with its heading (`ALT1`, `AF7`); the heading is empty in a list without one. Cells
  with a dash are left out. What the sheet has nothing about is `not_stated`. `group` is the bank, port or power group the row states (`NVCC_LCD`, `1B`).
- **Configurable pins**: `use` is `user` when the sheet offers the pin for free use, `dedicated` when it cannot be used otherwise
  (supply, configuration), `both` when it serves start-up first and is free afterwards. Only by a statement of the sheet.
- **The pinout is in another file** ("see the pinout spreadsheet"): `pins` is `[]` and `pins_not_stated` is `true`. A table that explains
  names without saying which ball has them is no pinout.
- **No terminals at all**: `target.terminals` is 0, `pins` is `[]`, `package_as_printed` is empty, `family_as_printed` is `not_stated`.

## Package

- `family_as_printed`: the title of the outline drawing as far as it names the package, with lead count, size and lead form;
  without figure number, words like `Package Dimensions`, and a drawing number that stands apart from the name. A package code
  printed in the title beside the name belongs to it, also in brackets: `TSSOP (PW)`. Without a drawing,
  or if the title names no package (`Outline Dimensions`): the package name in the ordering table, else where the document gives it.
- `standard`: the outline standard the drawing names (`JEDEC MO-178`), with its variation. Not the vendor's drawing number.
- `dimensions`: every dimension of the target package in the drawing or its table that has one of the meanings below,
  **once per symbol**. Tape, reel, marking and stencil are left out. No drawing in the document: an empty list. Also:
  - No row for a frame of a geometric tolerance (a letter in it that has a row in the dimension table is `other`), for a symbol
    without a number, for what is cut off before assembly (a bar that holds the leads during shipment) and for a dimension that
    starts at it, except the free lead. None for a limit that a note names only to say what another dimension leaves out (mould
    flash, protrusions). A size of the part itself in a note beside the drawing (`Pin diameter 1.0 mm`) is a row.
  - **What a dimension measures is told by the ends of its line**, not by its letter or the size of its number. If the number does
    not fit the line, the ends still decide; say so in `remarks`.
  - A meaning may occur more than once: every dimension that measures it has it (`b` and `b1`, both lengths of a stepped pad).
  - Without symbols, a number printed twice for two features or two directions is two rows, also when the values are equal; for the
    same feature in two views it is one. `4X 0.5` at one line is one row.
  - A square sign (`□ 2.7`) fills both `pad_length` and `pad_width` with the one number; as `other` it is one row.

| meaning | what it measures |
|---|---|
| `pitch` | centre to centre of neighbouring terminals (`e`, `BSC`); a pitch in the second direction is `other`; with three leads the step along the body from one lead to the next, also when that one is on the other side, and the double step (`e1`) is `other` |
| `lead_span` | lead tip to lead tip across the body (`E`, `HE`); with leads on four sides both spans; no-lead parts have none |
| `body_length` | body along the row that holds pin 1, also when that is the shorter side; for a square body the first letter, usually `D`, and without letters the direction of the row of pin 1 (ball row A); with two terminals along the line through both |
| `body_width` | body across it in the plane of the board; plastic body without leads (`E1` where `E` is the span); diameter of a round body |
| `height` | seating plane to top (`A`), not the body alone (`A2` is `other`); for a through-hole part drawn without a seating plane, the body in the direction of the leads |
| `standoff` | seating plane to underside (`A1`) |
| `lead_width` | terminal width (`b`), ball diameter |
| `lead_length` | the part of the terminal that is soldered (`L`), not the overall length (`L1` is `other`); for through-hole and axial leads the free lead from the body to its end or to the shipping bar |
| `lead_thickness` | (`c`); for no-lead parts the metal of the terminals (`A3`) |
| `pad_length`, `pad_width` | exposed pad (`D2`, `E2`), its length in the direction of `body_length`, also when that is the shorter side; the width of a tab where it projects from the body is `other`, also when tab and pad are one piece; in `land_pattern` the copper pad of a terminal, length away from the body, and the copper under an exposed pad is `other` |
| `other` | every further dimension with a symbol or a number, angles too (unit `°`) |

- `symbol`: the letter at the dimension line, also when it leads to a note that holds the number; `null` when the number itself
  stands at the line.
- **Minimum, nominal, maximum** as printed. `BSC`, `REF`, `TYP` or a bare number is `nom` alone. `0.8 MAX` is `max` alone.
  `1.27 ±0.05` is min 1.22, nom 1.27, max 1.32. A general tolerance note is not applied. Never fill a gap.
- **Millimetres and inches**: if the document gives millimetres anywhere for the dimension, label those (`unit` `mm`), even if
  inches are the controlling dimension. Only inches or mils: label them as printed; do not convert. Where one row holds both,
  quote the millimetre cells.
- `land_pattern`: the recommended board layout for the target, same rules; `pitch`, `pad_length`, `pad_width`, the rest `other`.
  Solder mask and stencil openings are left out. A drawing of the copper for this package counts also when it is called an
  example; the layout of a demo or evaluation board never does. None in the document: `not_stated`.

## Ratings

Only the quantities and bases in `ratings_asked`; for each at least one entry, `not_stated` if the sheet has none.

| basis | table |
|---|---|
| `abs_max` | absolute maximum ratings, limiting values |
| `recommended` | recommended or normal operating conditions; for a quantity they lack, or without such a table, the operating range on the first page or in the conditions of the characteristics |
| `guaranteed` | minimum or maximum column of the characteristics; the typical column is not copied into `typ` |
| `typical` | typical column |
| `nominal` | what the part is sold as: its value, rated voltage, coil voltage; from the target's row of a value table, its code, or the title |

- Labels keep the sheet's sign, unit and number: `500 mV` stays 500 with `mV`. `±20` is min -20, max 20. A single upper
  limit fills `max` alone. A value that is a formula (`VDD + 0.3`) is `not_stated`, with the formula in `remarks`.
- One entry per row and set of conditions of the sheet. A quantity with two conditions gives two entries.
- `conditions`: what stands in the row or its group heading, as `name`, `value`, `unit` (`TA`, `25`, `°C`). A condition in
  words has the name `note` and the words as value. Not a condition: the table's general heading (`TA = 25 °C unless otherwise
  noted`), the name of the parameter (`Reverse supply voltage`, `Average charge current`), and words that only say which variant
  the row is for.
- A **footnote** is a condition only if it says when the printed value holds (temperature, time, pulse, mounting, another
  voltage). A test standard, advice, a pointer, or leave to exceed the value is none.
- A row whose footnote restricts it to another variant is left out.
- A table for one built-in block (converter, reference, USB regulator) rates the block and not the part: its rows are left out.
- A forward and a reverse limit in two rows are two entries; the negative one goes into `min`.
- Operating **junction and storage** in one row (`TJ, Tstg`): two entries, same text and box.

`target.json` lists the quantities with their bases (`ratings_asked`, from `classes.toml`).

What they mean where sheets differ:

- `supply_voltage`: every supply in the general operating conditions (`VCC`, `VDD`, `VIN`) and every pin the document says the
  part can run from (a battery terminal), but not the input of one built-in block. Several supplies: one entry each, with the
  condition `pin` = name as printed; a single supply has no `pin`, also when several supply pins share its row.
- `output_current` of an IC: the rated continuous output of a regulator, driver or switch. Logic, memories, sensors and
  controllers: `not_stated`, unless the operating conditions give an output current. A charger: the charge current. Other paths
  and modes (discharge, reverse operation) are left out.
- `drain_current`, `collector_current`, `forward_current`: continuous, not pulsed.
- `surge_current`: the non-repetitive single pulse (`IFSM`).
- `reverse_voltage`: the repetitive peak or DC blocking voltage.
- `junction_temperature`: `TJ`; a temperature called only "operating temperature" is `ambient_temperature`. If it stands in the
  absolute maximum table and nowhere else, `ambient_temperature` is still labelled, from there.
- `junction_temperature` and `storage_temperature` outside an absolute maximum table (thermal data, general specifications) are
  `abs_max` too; a junction range among the operating conditions is not: `not_stated`.
- `on_resistance`: maximum at each gate voltage of the table.
- `power_dissipation`: the total at each temperature given; RF input power of a passive counts.
- `drain_source_voltage`, `gate_source_voltage`, `collector_emitter_voltage`, `gate_emitter_voltage`, `emitter_base_voltage`,
  `off_state_voltage`: the blocking voltages of the absolute maximum table. `forward_voltage`, `reverse_current`, `saturation_voltage`,
  `on_state_voltage`, `gate_trigger_current`, `gate_trigger_voltage`, `holding_current`, `cutoff_voltage`, `zero_gate_drain_current`, `dark_current`:
  one entry per row of the characteristics, with its test conditions. `on_state_current`: average or RMS, said in a `note`.
- `output_voltage`: of a converter, the range or value it delivers. `rated_voltage`, `rated_current`: what the sheet calls rated; an AC and
  a DC value are two entries with a `note`.
- `resistance`, `capacitance`, `inductance`, `impedance`, `frequency`: the value of the target. If the sheet only prints the rule of a value code (two
  digits and the number of zeros), apply the rule and quote it. `tolerance`: `±5 %` is min -5, max 5; `±0.3 nH` keeps its unit.
- `resistance_temperature_coefficient`, `frequency_tolerance`, `frequency_stability`: both signs, unit as printed (`ppm/°C`, `ppm`). `b_constant`:
  with its two temperatures as conditions. `load_capacitance`, `drive_level`, `dissipation_factor`, `equivalent_series_resistance`,
  `leakage_current`, `ripple_current`, `dc_resistance`, `leakage_inductance`, `turns_ratio`, `self_resonant_frequency`: as named.
- `turns_ratio` is the second winding over the first and has the unit `""`: `1:2.5` is 2.5, `10:1` is 0.1.
- `saturation_current` and `rated_current` of an inductor: the first by the drop of the inductance, the second by the heating, however the
  sheet calls them; the criterion (`30 % drop`, `ΔT = 40 K`) is a `note`.
- `working_voltage`: the highest continuous voltage. `varistor_voltage`, `standoff_voltage`, `breakdown_voltage`, `clamping_voltage`, `sparkover_voltage`,
  `zener_voltage`, `zener_impedance`: with the test current as a condition. `pulse_current`, `pulse_power`, `pulse_energy`: with the pulse shape as a `note`.
  `junction_capacitance`: with voltage and frequency.
- `breaking_current`: the largest current a fuse interrupts or a resettable one survives, with its voltage. `melting_integral`: `I²t`.
  `hold_current`, `trip_current`: at the temperature given.
- `operating_frequency`: the band the part is made for. `gain`, `insertion_loss`, `sound_pressure_level`, `sensitivity`, `signal_to_noise_ratio`: in the
  printed unit (`dBi`, `dBFS`), frequency and distance as conditions. `supply_current`: one entry per mode.
- `luminous_intensity`, `luminous_flux`, `wavelength`, `viewing_angle`: at the current given. Of `wavelength` peak and dominant are two entries, said in
  a `note`; so are two values by two measuring standards. A colour temperature is no wavelength.
- `current_transfer_ratio`: with forward current and voltage. `insulation_voltage`: between which parts and for how long is a `note`;
  `insulation_resistance` alike.
- `memory_size`: as printed (`64 Mbit`, not the organisation). `clock_frequency`: the highest, one entry per mode with its own limit.
  `write_endurance`, `data_retention`: with their temperature.
- `coil_voltage`, `coil_resistance`, `coil_power`: of the target's coil. `operate_voltage`: the voltage at which it surely switches (`max`),
  `release_voltage`: at which it surely lets go (`min`). Given as a part of the rated voltage they are percent: `≥ 0.1 Un` is min 10, unit `%`,
  with the `note` `Un`. The lower end of the coil's operating range, in the coil table too, is the `operate_voltage` (`max`), unless the
  sheet states a pick-up voltage of its own.
  `contact_current`, `contact_voltage`: rated; one entry per load category (`AC1`) or resistive and inductive load.
  `switching_voltage`, `switching_current`, `switching_power`: the largest that may be switched. `contact_resistance`: the initial one.
  One cell for two quantities (`Rated / max. switching voltage: 250 V / 400 V`) gives an entry for each, both with the same quote.
- `rated_torque`, `stall_torque`, `stall_current`, `no_load_speed`, `no_load_current`: of a motor, at its rated voltage. `thermal_resistance`: of a heatsink in
  still air, or with the air speed as a condition; a bare value (`24 K/W`) is `typical`, also as the basis of a table's column.

## Ordering

Every listed number of the **same device**: rows that differ from the target only in package, packing, temperature grade, lead
finish or marking. Another electrical value (output voltage, sensitivity, memory size) is another device and left out, because
it cannot replace the target. At most the first 30 rows, starting with the target's row. `number` as printed without footnote
marks. A cell that covers several rows applies to each. A number scheme without listed numbers gives only the target.
`package_as_printed` is the whole cell, also where it holds the count. `terminals` only when printed in the row or in the
package name (`VQFN (RGE) | 24` is 24). Package and packing that the table lacks are taken from where the document states them
for the part or its package.

## Value tables

A value table has one row per **order code, size, value, variant, number of positions or coil**, and the target or its series is among
them. Label each such table. No value table: parameters in the rows (ratings, characteristics), dimensions by symbol, order codes with nothing but packing and marking, other
products, a parameter printed against a test condition. The target's own row counts twice: it also gives the ratings, dimensions and ordering
that are asked.

- **Key**: the column a buyer chooses by, the order code before all others. If two columns name the row together (type and
  resistance), join them with ` | `. Where two columns hold order codes (one-way and two-way type, with and without a boss), the key is the
  column that holds the target; the other is an ordinary column in words.
- **Columns**: every printed column that is no key, in order. `heading` is the printed heading, heading rows joined by a space, without unit
  and footnote mark. `quantity` a name from FORMAT.md or `null`. `unit` and `conditions` are what the head says (`at 70 °C`; in a matrix the value of the
  second axis). A minimum and a maximum column are two columns; their numbers go into `min` and `max`.
- **Cells**: a cell that spans several rows or columns holds for each of them, with the same place. Whether it spans is told by the lines;
  without lines, by its position in the middle. A value on the line of one row holds for that row alone, and the empty cells below it are
  `not_stated`. If nothing decides, `ambiguous`.
  - A column whose head names two quantities (`Rated / max. voltage`) stays one column with the quantity `null`; its cells are a `list`.
  - A head that is a letter of the drawing (`H`) stays the heading; its `quantity` is what the drawing shows the letter to be (`height`).
  - The unit of the head is applied to the value, `text` quotes the cell alone. A factor (`x 1000`) is applied too.
  - `1 to 10 MΩ`, `1R-10M`: one amount in the unit of the **larger** number: 0.000001 to 10. `72/90` or `±1 %, ±5 %`: a `list` in the printed order.
    `≤ ±300`: min -300, max 300. `<`, `max.`: `max`. `125 ±10 %`: 125 alone; the tolerance stays in `text`, nothing is calculated.
  - A comma before the decimals and a space or apostrophe between thousands are not part of the number: `0,5` is 0.5, `12 000` is 12000.
  - A bare number is `nom`, unless the heading or the cell says minimum or maximum. An empty cell or a dash is `not_stated`. "On request" and the like are words. A mark (`●`) is the word its legend gives, else `yes`.
- **Rows**: a table that goes on over pages is one table; the repeated head is no row, a heading between rows neither.
- **More than 40 cells** in all value tables together: count columns and rows per page, run `zs-eval truth cells <case> <id>:<columns>:<page>=<rows>,…`,
  and label the 40 cells it prints; `complete` is `false`, `extent` and `at` say what you counted. List only rows with a drawn cell. Key and heading are
  labelled as always.

## Part-number codes

`codes` splits the **target's** number by the sheet's own explanation ("how to order", "part numbering", suffixes explained in words).

- One position per explained piece, in order, so that `before` and `code` joined give the number. An unexplained piece belongs to the one before
  it. A piece the target leaves out has the code `""`.
- The name of the series is the first position (`series`); it means `not_stated`, unless the explanation says what it stands for.
- `options`: all printed ones, the target's first. If the sheet says what a missing letter means (`blank: bulk`), that is an option with the
  code `""`. With more than 20, or options cut off by `…`, only the target's and `complete` `false`.
- `means` is a number where the sheet prints one (`J: ±5 %` is min -5, max 5), else its words. A code made by a rule (`three digits`): only
  the target's, with the printed value of the same code, else the rule in words.
- An explanation without any code of the target (it is a plain name), or none at all: `not_stated`.

## Contacts

What a relay or switch joins, by terminal numbers as in `pins`. Coil, lamp and diode are no contacts.

- One entry per position. `name` as printed (`ON`, `1`); of a relay `at rest` and `energised`, of a latching one `reset` and `set`, of a button `at rest`
  and `pressed`, unless the sheet has names of its own.
- `joined`: groups of terminals that are connected in this position; `[]` when none is. `always`: what the drawing connects in every position
  (two legs of one terminal); not repeated below, `null` when there is nothing.
- `returns`: `true` when it springs back from here (`(ON)`, `MOM`), else `false`, also for the rest position; `null` when the sheet does not tell.
- A diagram shows the part at rest unless it says otherwise. The other position follows from the symbol of a changeover, make or
  break contact. A position that is only mentioned and shown nowhere has `joined` `not_stated`.
- Several contact forms in one sheet: only the target's.

## Mechanical facts

Every fact of the target with one of the names below, one entry per place and condition. Not asked for one by one: what the sheet does not
have is left out. **Not here**: what `package` or `land_pattern` holds. A part with terminals has its body and leads there; a part without
(`target.terminals` 0) has all its sizes here and an empty `package.dimensions`.

| quantity | what it is |
|---|---|
| `length`, `width`, `height`, `thickness`, `diameter`, `inner_diameter` | of the part or of the piece in `on`; length is the longest side or runs along the axis; height is away from the board or panel |
| `hole_diameter`, `spacing` | of a hole in the part, board or panel (`on` says which), also the drill for its terminals; the distance of its centre from what `from` names |
| `cutout_length`, `cutout_width`, `panel_thickness`, `board_thickness` | the opening it is mounted in; the plate or board it fits |
| `thread`, `thread_length`, `thread_pitch` | the printed designation in words (`M3`, `4-40 UNC`), usable length, pitch where it is printed as a number |
| `operating_force`, `insertion_force`, `withdrawal_force`, `retention_force`, `contact_force`, `load` | forces; printed in grams they get the unit `gf` |
| `tightening_torque`, `operating_torque`, `holding_torque` | torques |
| `travel`, `pretravel`, `rotation_angle`, `detents`, `pulses_per_turn` | of an actuator or encoder |
| `mechanical_life`, `electrical_life`, `mating_cycles` | counts; the load is a condition |
| `positions`, `rows`, `poles`, `throws` | counts of the target |
| `mass` | weight |
| `wire_gauge`, `wire_area`, `wire_diameter`, `stripping_length` | the wires it takes; gauge in words (`AWG 28 to 24`); the diameter over the insulation has the note `insulation` |
| `material`, `contact_material`, `finish`, `colour`, `flammability`, `hardness`, `ingress_protection` | in words as printed, of the piece in `on` |
| `drive`, `head`, `contact_form`, `mounting` | in words: `Torx T10`, `countersunk`, `2 Form C`, `snap-in` |
| `mating_part`, `fits` | numbers of counterparts that the sheet names; what is put into it (`18650`, `TO-220`) |

- `basis`: `nominal`, unless the sheet calls the value a maximum rating (`abs_max`), a recommendation (`recommended`), a limit it
  guarantees (`guaranteed`: `min.`, `max.`) or typical (`typical`).
- Minimum, nominal, maximum as for dimensions: `Ø1.3 +0.1` is nom 1.3, max 1.4; a general tolerance is not applied.
- A position of a hole is a `spacing` with `from`: the other hole, an edge, pin 1. Two directions are two entries, with the note `x` or `y` as in the
  drawing.
- Drawing against table: the table wins. Two printed weights, one "estimated": both, with the word as a `note`.
- Alternatives (two platings): the target's by its code, else a `list`.
- One text with two facts (`AL 1100 T=1.2`) gives an entry for each, both with the same quote: `material` `AL 1100`, `thickness` 1.2.
- A size without a name above (the gap between two fins, a radius, a chamfer) is left out; do not put it under the nearest name.

## Chinese sheets

Labels stay in the printed language: names, functions and `text` are not translated. Full-width characters are written as their
ASCII forms (`（１）` is `(1)`). In a bilingual sheet take the English cell; if the two languages contradict each other in a value,
`ambiguous`. `document.language` is the language of the running text (`zh`, `en`). Terms: 引脚/管脚 pin, 封装 package, 极限参数
absolute maximum, 推荐工作条件 recommended operating conditions, 订购信息 ordering information, 典型值 typical, 最大值 maximum,
空脚/悬空 not connected.

## Not a difference

Two labellers who differ only in these agree; `zs-eval truth diff` knows them: page and box of the same value; white space;
the kind of dash, quote, multiplication, degree, micro and ohm sign; full-width against ASCII; subscript notation (`V_{CC}`,
`VCC`); the unit's prefix (`500 mV`, `0.5 V`); a condition's unit inside its value; the order of rows; case and final full stop
of `function`; the final full stop of a condition; `null` against `not_stated`; the case of words in tables and mechanical facts; the order of a list, of joined terminals and of
alternate functions; the place of an `unreadable` value; which of the
two is body length and which is width, for a square body or a ball grid whose lines carry no letters. Everything
else is a difference: upper and lower case of names, overbar against `#`, `EP` against a printed number, millimetres against
inches.

## Worked example 1: a table with small print

Invented sheet "XR7301", 6 pages. Page 1: *XR7301, 300 mA regulator*. Page 2: a drawing and this table, with a line over
SHDN, and columns for two packages:

| SOT-23-5 | DFN-6 | Name | Type | Description |
|---|---|---|---|---|
| 1 | 6 | VIN | P | Supply input. Bypass with 1 µF. |
| 2 | 2, EP | GND (1) | P | Ground. |
| 3 | 4 | S̅H̅D̅N̅ | I | Shutdown, active low; do not float. |
| 4 | 3, 5 | NC | - | No connection |
| 5 | 1 | VOUT | O | Output |

The target is XR7301-33M5 in SOT-23-5, so the DFN column and its pad do not exist for us. "(1)" is a footnote. The drawing on
page 5 has millimetres and inches; we take millimetres. Page 6, the DFN drawing, is in no list. There is no land pattern. The
sheet gives a storage range and no ambient range: `not_stated`.

```json
{"version": 1, "case": "example-xr7301",
 "document": {"sha256": "00", "url": null, "pages": 6, "language": "en", "revision": "1.2"},
 "manufacturer": "example",
 "category": "regulator_linear", "class": "ic", "target": {"part": "XR7301-33M5", "package_as_printed": "SOT-23-5", "terminals": 5, "package_code": "M5"},
 "labels": {
  "pin_pages": [2], "drawing_pages": [5], "rating_pages": [3], "ordering_pages": [4],
  "pins": [
   {"number": "1", "name": {"value": "VIN", "page": 2, "bbox": [60, 300, 210, 312], "text": "1 … VIN"},
    "type": {"value": "P", "page": 2, "bbox": [230, 300, 240, 312], "text": "P"},
    "function": {"value": "Supply input", "page": 2, "bbox": [260, 300, 420, 312], "text": "Supply input."}},
   {"number": "2", "name": {"value": "GND", "page": 2, "bbox": [60, 314, 210, 326], "text": "2 … GND (1)"},
    "type": {"value": "P", "page": 2, "bbox": [230, 314, 240, 326], "text": "P"},
    "function": {"value": "Ground", "page": 2, "bbox": [260, 314, 420, 326], "text": "Ground."}},
   {"number": "3", "name": {"value": "~{SHDN}", "page": 2, "bbox": [60, 328, 210, 340], "text": "3 … SHDN"},
    "type": {"value": "I", "page": 2, "bbox": [230, 328, 240, 340], "text": "I"},
    "function": {"value": "Shutdown, active low", "page": 2, "bbox": [260, 328, 420, 340], "text": "Shutdown, active low;"}},
   {"number": "4", "name": {"value": "NC", "page": 2, "bbox": [60, 342, 210, 354], "text": "4 … NC"},
    "type": {"not_stated": true},
    "function": {"value": "No connection", "page": 2, "bbox": [260, 342, 420, 354], "text": "No connection"}},
   {"number": "5", "name": {"value": "VOUT", "page": 2, "bbox": [60, 356, 210, 368], "text": "5 … VOUT"},
    "type": {"value": "O", "page": 2, "bbox": [230, 356, 240, 368], "text": "O"},
    "function": {"value": "Output", "page": 2, "bbox": [260, 356, 420, 368], "text": "Output"}}],
  "pins_complete": true,
  "package": {
   "family_as_printed": {"value": "SOT-23-5", "page": 5, "bbox": [60, 60, 200, 74], "text": "SOT-23-5"},
   "standard": {"value": "JEDEC MO-178 AA", "page": 5, "bbox": [60, 500, 300, 512], "text": "JEDEC MO-178 AA"},
   "dimensions": [
    {"symbol": "A", "meaning": "height", "value": {"value": {"min": null, "nom": null, "max": 1.45, "unit": "mm"}, "page": 5, "bbox": [60, 300, 300, 312], "text": "A … 1.45"}},
    {"symbol": "A1", "meaning": "standoff", "value": {"value": {"min": 0.0, "nom": null, "max": 0.15, "unit": "mm"}, "page": 5, "bbox": [60, 314, 300, 326], "text": "A1 0.00 … 0.15"}},
    {"symbol": "b", "meaning": "lead_width", "value": {"value": {"min": 0.3, "nom": null, "max": 0.5, "unit": "mm"}, "page": 5, "bbox": [60, 328, 300, 340], "text": "b 0.30 … 0.50"}},
    {"symbol": "D", "meaning": "body_length", "value": {"value": {"min": 2.8, "nom": 2.9, "max": 3.0, "unit": "mm"}, "page": 5, "bbox": [60, 342, 300, 354], "text": "D 2.80 2.90 3.00"}},
    {"symbol": "E", "meaning": "lead_span", "value": {"value": {"min": 2.6, "nom": 2.8, "max": 3.0, "unit": "mm"}, "page": 5, "bbox": [60, 356, 300, 368], "text": "E 2.60 2.80 3.00"}},
    {"symbol": "E1", "meaning": "body_width", "value": {"value": {"min": 1.5, "nom": 1.6, "max": 1.7, "unit": "mm"}, "page": 5, "bbox": [60, 370, 300, 382], "text": "E1 1.50 1.60 1.70"}},
    {"symbol": "e", "meaning": "pitch", "value": {"value": {"min": null, "nom": 0.95, "max": null, "unit": "mm"}, "page": 5, "bbox": [60, 384, 300, 396], "text": "e 0.95 BSC"}},
    {"symbol": "L", "meaning": "lead_length", "value": {"value": {"min": 0.3, "nom": 0.45, "max": 0.6, "unit": "mm"}, "page": 5, "bbox": [60, 398, 300, 410], "text": "L 0.30 0.45 0.60"}}]},
  "land_pattern": {"not_stated": true},
  "ratings": [
   {"quantity": "supply_voltage", "basis": "abs_max", "conditions": [], "value": {"value": {"min": -0.3, "typ": null, "max": 6.5, "unit": "V"}, "page": 3, "bbox": [60, 100, 400, 112], "text": "VIN … -0.3 … 6.5 … V"}},
   {"quantity": "supply_voltage", "basis": "recommended", "conditions": [], "value": {"value": {"min": 2.5, "typ": null, "max": 5.5, "unit": "V"}, "page": 3, "bbox": [60, 220, 400, 232], "text": "Input voltage … 2.5 … 5.5 … V"}},
   {"quantity": "ambient_temperature", "basis": "recommended", "conditions": [], "value": {"not_stated": true}},
   {"quantity": "junction_temperature", "basis": "abs_max", "conditions": [], "value": {"value": {"min": null, "typ": null, "max": 150, "unit": "°C"}, "page": 3, "bbox": [60, 114, 400, 126], "text": "Junction temperature … 150 … °C"}},
   {"quantity": "storage_temperature", "basis": "abs_max", "conditions": [], "value": {"value": {"min": -65, "typ": null, "max": 150, "unit": "°C"}, "page": 3, "bbox": [60, 128, 400, 140], "text": "Storage temperature … -65 … 150 … °C"}},
   {"quantity": "output_current", "basis": "recommended", "conditions": [], "value": {"value": {"min": null, "typ": null, "max": 300, "unit": "mA"}, "page": 3, "bbox": [60, 234, 400, 246], "text": "Output current … 300 … mA"}}],
  "ordering": [
   {"number": {"value": "XR7301-33M5", "page": 4, "bbox": [60, 100, 200, 112], "text": "XR7301-33M5"},
    "package_as_printed": {"value": "SOT-23-5", "page": 4, "bbox": [210, 100, 300, 112], "text": "SOT-23-5"},
    "terminals": {"value": 5, "page": 4, "bbox": [210, 100, 300, 112], "text": "SOT-23-5"},
    "packing": {"value": "3000/reel", "page": 4, "bbox": [310, 100, 400, 112], "text": "3000/reel"}}]},
 "provenance": {"guideline": "3", "labellers": [{"name": "example", "model": null, "version": null, "date": "2026-12-28"}]}}
```

## Worked example 2: a picture, no numbers of pads, a contradiction

Invented sheet "QN40N03", 3 pages, a transistor in "DFN3x3-8L". Page 1 has a picture of the underside with 1 to 8 and the letters
S S S G D D D D, and a large pad marked D without a number; the text beside it says "Pin 4: Source, Pin 3: Gate". Picture and
text give pins 3 and 4 a different function, and no rule decides: both are `ambiguous`. The pad is `EP`. On page 3 the
dimensions stand at the lines, in inches with millimetres in brackets: `symbol` is `null`, millimetres are labelled. The rating
"ID 40 A (TC = 25 °C), 25 A (TC = 100 °C)" gives two entries. The sheet names no storage range of its own but one row "TJ, Tstg
-55 to 150": two entries with one box. No ordering table: the number and package in the title are the only row.

```json
{"version": 1, "case": "example-qn40n03",
 "document": {"sha256": "01", "url": null, "pages": 3, "language": "en", "revision": null},
 "manufacturer": "example",
 "category": "mosfet_jfet", "class": "mosfet", "target": {"part": "QN40N03", "package_as_printed": "DFN3x3-8L", "terminals": 8, "package_code": null},
 "labels": {
  "pin_pages": [1], "drawing_pages": [3], "rating_pages": [2], "ordering_pages": [1],
  "pins": [
   {"number": "1", "name": {"value": "S", "page": 1, "bbox": [300, 200, 312, 220], "text": "S"}, "type": {"not_stated": true}, "function": {"not_stated": true}},
   {"number": "2", "name": {"value": "S", "page": 1, "bbox": [320, 200, 332, 220], "text": "S"}, "type": {"not_stated": true}, "function": {"not_stated": true}},
   {"number": "3", "name": {"ambiguous": ["S", "Gate"], "reason": "picture: S, text beside it: Gate", "page": 1, "bbox": [340, 200, 352, 220]}, "type": {"not_stated": true}, "function": {"not_stated": true}},
   {"number": "4", "name": {"ambiguous": ["G", "Source"], "reason": "picture: G, text beside it: Source", "page": 1, "bbox": [360, 200, 372, 220]}, "type": {"not_stated": true}, "function": {"not_stated": true}},
   {"number": "5", "name": {"value": "D", "page": 1, "bbox": [360, 120, 372, 140], "text": "D"}, "type": {"not_stated": true}, "function": {"not_stated": true}},
   {"number": "6", "name": {"value": "D", "page": 1, "bbox": [340, 120, 352, 140], "text": "D"}, "type": {"not_stated": true}, "function": {"not_stated": true}},
   {"number": "7", "name": {"value": "D", "page": 1, "bbox": [320, 120, 332, 140], "text": "D"}, "type": {"not_stated": true}, "function": {"not_stated": true}},
   {"number": "8", "name": {"value": "D", "page": 1, "bbox": [300, 120, 312, 140], "text": "D"}, "type": {"not_stated": true}, "function": {"not_stated": true}},
   {"number": "EP", "name": {"value": "D", "page": 1, "bbox": [325, 160, 345, 175], "text": "D"}, "type": {"not_stated": true}, "function": {"not_stated": true}}],
  "pins_complete": true,
  "package": {
   "family_as_printed": {"value": "DFN3x3-8L", "page": 3, "bbox": [60, 60, 200, 74], "text": "DFN3x3-8L"},
   "standard": {"not_stated": true},
   "dimensions": [
    {"symbol": null, "meaning": "pitch", "value": {"value": {"min": null, "nom": 0.65, "max": null, "unit": "mm"}, "page": 3, "bbox": [100, 200, 170, 212], "text": "[0.65]"}},
    {"symbol": null, "meaning": "body_length", "value": {"value": {"min": 2.9, "nom": 3.0, "max": 3.1, "unit": "mm"}, "page": 3, "bbox": [100, 100, 170, 112], "text": "[3.00±0.10]"}},
    {"symbol": null, "meaning": "body_width", "value": {"value": {"min": 2.9, "nom": 3.0, "max": 3.1, "unit": "mm"}, "page": 3, "bbox": [200, 150, 270, 162], "text": "[3.00±0.10]"}},
    {"symbol": null, "meaning": "height", "value": {"value": {"min": null, "nom": null, "max": 0.8, "unit": "mm"}, "page": 3, "bbox": [300, 150, 370, 162], "text": "[0.80 MAX]"}}]},
  "land_pattern": [
    {"symbol": null, "meaning": "pitch", "value": {"value": {"min": null, "nom": 0.65, "max": null, "unit": "mm"}, "page": 3, "bbox": [100, 500, 170, 512], "text": "[0.65]"}},
    {"symbol": null, "meaning": "pad_width", "value": {"value": {"min": null, "nom": 0.4, "max": null, "unit": "mm"}, "page": 3, "bbox": [200, 500, 270, 512], "text": "[0.40]"}}],
  "ratings": [
   {"quantity": "drain_source_voltage", "basis": "abs_max", "conditions": [], "value": {"value": {"min": null, "typ": null, "max": 30, "unit": "V"}, "page": 2, "bbox": [60, 100, 400, 112], "text": "VDS … 30 … V"}},
   {"quantity": "gate_source_voltage", "basis": "abs_max", "conditions": [], "value": {"value": {"min": -20, "typ": null, "max": 20, "unit": "V"}, "page": 2, "bbox": [60, 114, 400, 126], "text": "VGS … ±20 … V"}},
   {"quantity": "drain_current", "basis": "abs_max", "conditions": [{"name": "TC", "value": "25", "unit": "°C"}], "value": {"value": {"min": null, "typ": null, "max": 40, "unit": "A"}, "page": 2, "bbox": [60, 128, 400, 140], "text": "ID … TC=25°C … 40 … A"}},
   {"quantity": "drain_current", "basis": "abs_max", "conditions": [{"name": "TC", "value": "100", "unit": "°C"}], "value": {"value": {"min": null, "typ": null, "max": 25, "unit": "A"}, "page": 2, "bbox": [60, 142, 400, 154], "text": "TC=100°C … 25"}},
   {"quantity": "power_dissipation", "basis": "abs_max", "conditions": [{"name": "TC", "value": "25", "unit": "°C"}], "value": {"value": {"min": null, "typ": null, "max": 28, "unit": "W"}, "page": 2, "bbox": [60, 156, 400, 168], "text": "PD … TC=25°C … 28 … W"}},
   {"quantity": "junction_temperature", "basis": "abs_max", "conditions": [], "value": {"value": {"min": -55, "typ": null, "max": 150, "unit": "°C"}, "page": 2, "bbox": [60, 170, 400, 182], "text": "TJ, Tstg … -55 to 150 … °C"}},
   {"quantity": "storage_temperature", "basis": "abs_max", "conditions": [], "value": {"value": {"min": -55, "typ": null, "max": 150, "unit": "°C"}, "page": 2, "bbox": [60, 170, 400, 182], "text": "TJ, Tstg … -55 to 150 … °C"}},
   {"quantity": "on_resistance", "basis": "guaranteed", "conditions": [{"name": "VGS", "value": "10", "unit": "V"}, {"name": "ID", "value": "20", "unit": "A"}], "value": {"value": {"min": null, "typ": null, "max": 6.5, "unit": "mΩ"}, "page": 2, "bbox": [60, 300, 400, 312], "text": "VGS=10V, ID=20A … 6.5 … mΩ"}}],
  "ordering": [
   {"number": {"value": "QN40N03", "page": 1, "bbox": [60, 60, 200, 74], "text": "QN40N03"},
    "package_as_printed": {"value": "DFN3x3-8L", "page": 1, "bbox": [60, 80, 200, 94], "text": "DFN3x3-8L"},
    "terminals": {"value": 8, "page": 1, "bbox": [60, 80, 200, 94], "text": "DFN3x3-8L"},
    "packing": {"not_stated": true}}]},
 "provenance": {"guideline": "3", "labellers": [{"name": "example", "model": null, "version": null, "date": "2026-12-28"}]}}
```

## Worked example 3: a value table and a part-number code

Invented sheet "KR series", 2 pages, chip resistors; category `resistor_chip`, which asks no pins. Page 1 has the table below, its unit row in
the head; "200" stands in one cell over the two lower rows. Page 2 explains `KR 0805 J 472 T`: size; `F: ±1 %, J: ±5 %`; "three digits, 472 =
4.7 kΩ"; `T: reel, blank: bulk`. The tolerance of the last size, "J, F", is a list. There is no drawing, so the ordering row is the target alone.

| Size | Power at 70 °C (W) | Max. working voltage (V) | Resistance range | Tolerance |
|---|---|---|---|---|
| 0603 | 0.1 | 75 | 10 Ω to 1 MΩ | ±5 % |
| 0805 | 0.125 | 200 | 1 Ω to 10 MΩ | ±5 % |
| 1206 | 0.25 | 200 | – | ±5 %, ±1 % |

```json
{"version": 1, "case": "example-kr0805",
 "document": {"sha256": "02", "url": null, "pages": 2, "language": "en", "revision": null},
 "manufacturer": "example", "category": "resistor_chip", "class": "resistor",
 "target": {"part": "KR0805J472T", "package_as_printed": "0805", "terminals": 2, "package_code": "0805"},
 "labels": {
  "pin_pages": [], "drawing_pages": [], "rating_pages": [1, 2], "ordering_pages": [2], "table_pages": [1, 2],
  "pins": [], "pins_complete": true,
  "package": {"family_as_printed": {"value": "0805", "page": 1, "bbox": [60, 214, 90, 226], "text": "0805"}, "standard": {"not_stated": true}, "dimensions": []},
  "land_pattern": {"not_stated": true},
  "ratings": [
   {"quantity": "resistance", "basis": "nominal", "conditions": [], "value": {"value": {"min": null, "typ": 4.7, "max": null, "unit": "kΩ"}, "page": 2, "bbox": [60, 140, 200, 152], "text": "472 = 4.7 kΩ"}},
   {"quantity": "tolerance", "basis": "nominal", "conditions": [], "value": {"value": {"min": -5, "typ": null, "max": 5, "unit": "%"}, "page": 2, "bbox": [60, 120, 200, 132], "text": "J: ±5 %"}},
   {"quantity": "power_dissipation", "basis": "abs_max", "conditions": [{"name": "TA", "value": "70", "unit": "°C"}], "value": {"value": {"min": null, "typ": null, "max": 0.125, "unit": "W"}, "page": 1, "bbox": [100, 214, 150, 226], "text": "0.125"}},
   {"quantity": "working_voltage", "basis": "recommended", "conditions": [], "value": {"value": {"min": null, "typ": null, "max": 200, "unit": "V"}, "page": 1, "bbox": [160, 220, 210, 234], "text": "200"}},
   {"quantity": "resistance_temperature_coefficient", "basis": "guaranteed", "conditions": [], "value": {"not_stated": true}},
   {"quantity": "ambient_temperature", "basis": "recommended", "conditions": [], "value": {"not_stated": true}}],
  "ordering": [
   {"number": {"value": "KR0805J472T", "page": 2, "bbox": [60, 80, 200, 92], "text": "KR 0805 J 472 T"}, "package_as_printed": {"value": "0805", "page": 2, "bbox": [60, 80, 200, 92], "text": "0805"}, "terminals": null,
    "packing": {"value": "reel", "page": 2, "bbox": [60, 160, 200, 172], "text": "T: reel"}}],
  "table": [
   {"id": "p1-1", "key": "size", "complete": true,
    "columns": [
     {"heading": "Power at 70 °C", "quantity": "power_dissipation", "basis": "abs_max", "unit": "W", "conditions": [{"name": "TA", "value": "70", "unit": "°C"}]},
     {"heading": "Max. working voltage", "quantity": "working_voltage", "basis": "recommended", "unit": "V", "conditions": []},
     {"heading": "Resistance range", "quantity": "resistance", "basis": "nominal", "unit": null, "conditions": []},
     {"heading": "Tolerance", "quantity": "tolerance", "basis": "nominal", "unit": null, "conditions": []}],
    "rows": [
     {"key": "0603", "cells": [
      {"value": {"min": null, "nom": 0.1, "max": null, "unit": "W"}, "page": 1, "bbox": [100, 200, 150, 212], "text": "0.1"},
      {"value": {"min": null, "nom": null, "max": 75, "unit": "V"}, "page": 1, "bbox": [160, 200, 210, 212], "text": "75"},
      {"value": {"min": 0.00001, "nom": null, "max": 1, "unit": "MΩ"}, "page": 1, "bbox": [220, 200, 320, 212], "text": "10 Ω to 1 MΩ"},
      {"value": {"min": -5, "nom": null, "max": 5, "unit": "%"}, "page": 1, "bbox": [330, 200, 400, 212], "text": "±5 %"}]},
     {"key": "0805", "cells": [
      {"value": {"min": null, "nom": 0.125, "max": null, "unit": "W"}, "page": 1, "bbox": [100, 214, 150, 226], "text": "0.125"},
      {"value": {"min": null, "nom": null, "max": 200, "unit": "V"}, "page": 1, "bbox": [160, 220, 210, 234], "text": "200"},
      {"value": {"min": 0.000001, "nom": null, "max": 10, "unit": "MΩ"}, "page": 1, "bbox": [220, 214, 320, 226], "text": "1 Ω to 10 MΩ"},
      {"value": {"min": -5, "nom": null, "max": 5, "unit": "%"}, "page": 1, "bbox": [330, 214, 400, 226], "text": "±5 %"}]},
     {"key": "1206", "cells": [
      {"value": {"min": null, "nom": 0.25, "max": null, "unit": "W"}, "page": 1, "bbox": [100, 228, 150, 240], "text": "0.25"},
      {"value": {"min": null, "nom": null, "max": 200, "unit": "V"}, "page": 1, "bbox": [160, 220, 210, 234], "text": "200"},
      {"not_stated": true},
      {"value": {"list": [{"min": -5, "nom": null, "max": 5, "unit": "%"}, {"min": -1, "nom": null, "max": 1, "unit": "%"}]}, "page": 1, "bbox": [330, 228, 400, 240], "text": "±5 %, ±1 %"}]}]}],
  "codes": {"number": "KR0805J472T", "positions": [
   {"code": "KR", "before": "", "meaning": "series", "complete": true, "options": [{"code": "KR", "means": {"not_stated": true}}]},
   {"code": "0805", "before": "", "meaning": "size", "complete": true, "options": [
    {"code": "0805", "means": {"value": {"words": "0805"}, "page": 2, "bbox": [60, 100, 200, 112], "text": "0805"}},
    {"code": "0603", "means": {"value": {"words": "0603"}, "page": 2, "bbox": [60, 100, 200, 112], "text": "0603"}},
    {"code": "1206", "means": {"value": {"words": "1206"}, "page": 2, "bbox": [60, 100, 200, 112], "text": "1206"}}]},
   {"code": "J", "before": "", "meaning": "tolerance", "complete": true, "options": [
    {"code": "J", "means": {"value": {"min": -5, "nom": null, "max": 5, "unit": "%"}, "page": 2, "bbox": [60, 120, 200, 132], "text": "J: ±5 %"}},
    {"code": "F", "means": {"value": {"min": -1, "nom": null, "max": 1, "unit": "%"}, "page": 2, "bbox": [60, 120, 200, 132], "text": "F: ±1 %"}}]},
   {"code": "472", "before": "", "meaning": "value", "complete": false, "options": [{"code": "472", "means": {"value": {"min": null, "nom": 4.7, "max": null, "unit": "kΩ"}, "page": 2, "bbox": [60, 140, 200, 152], "text": "472 = 4.7 kΩ"}}]},
   {"code": "T", "before": "", "meaning": "packing", "complete": true, "options": [
    {"code": "T", "means": {"value": {"words": "reel"}, "page": 2, "bbox": [60, 160, 200, 172], "text": "T: reel"}},
    {"code": "", "means": {"value": {"words": "bulk"}, "page": 2, "bbox": [60, 160, 200, 172], "text": "blank: bulk"}}]}]}},
 "provenance": {"guideline": "3", "labellers": [{"name": "example", "model": null, "version": null, "date": "2026-12-28"}]}}
```

## Worked example 4: a relay

Invented sheet "RX2", 2 pages. Page 1: the coil table; the row `RX2-12` has 12 V, 270 Ω, and the head says "must operate max. 75 % of the coil
voltage"; "2 A at 250 VAC, resistive"; "Contact: AgNi". Page 2: a wiring diagram with the numbers 1 to 8 (coil 1 and 8; 3-4-2 and 6-5-7 as changeover
contacts, resting on 2 and 7), and a drilling plan: "8 x Ø1.0", 7.62 between the rows. The two contacts are two units. What is asked and missing is
`not_stated`; "2 A" belongs to the whole part because nothing says "per contact". There is no part-number code beyond the table.

```json
{"version": 1, "case": "example-rx2",
 "document": {"sha256": "03", "url": null, "pages": 2, "language": "en", "revision": null},
 "manufacturer": "example", "category": "relay_contactor", "class": "relay",
 "target": {"part": "RX2-12", "package_as_printed": "THT", "terminals": 8, "package_code": null},
 "labels": {
  "pin_pages": [2], "drawing_pages": [2], "rating_pages": [1], "ordering_pages": [1], "table_pages": [1], "mechanical_pages": [1, 2],
  "pins": [
   {"number": "1", "name": {"not_stated": true}, "type": null, "function": null},
   {"number": "2", "name": {"not_stated": true}, "type": null, "function": null},
   {"number": "3", "name": {"not_stated": true}, "type": null, "function": null},
   {"number": "4", "name": {"not_stated": true}, "type": null, "function": null},
   {"number": "5", "name": {"not_stated": true}, "type": null, "function": null},
   {"number": "6", "name": {"not_stated": true}, "type": null, "function": null},
   {"number": "7", "name": {"not_stated": true}, "type": null, "function": null},
   {"number": "8", "name": {"not_stated": true}, "type": null, "function": null}],
  "pins_complete": true,
  "package": {"family_as_printed": {"not_stated": true}, "standard": null, "dimensions": []},
  "land_pattern": [
   {"symbol": null, "meaning": "other", "value": {"value": {"min": null, "nom": 7.62, "max": null, "unit": "mm"}, "page": 2, "bbox": [300, 300, 340, 312], "text": "7.62"}}],
  "ratings": [
   {"quantity": "coil_voltage", "basis": "nominal", "conditions": [], "value": {"value": {"min": null, "typ": 12, "max": null, "unit": "V"}, "page": 1, "bbox": [120, 200, 150, 212], "text": "12"}},
   {"quantity": "coil_resistance", "basis": "nominal", "conditions": [], "value": {"value": {"min": null, "typ": 270, "max": null, "unit": "Ω"}, "page": 1, "bbox": [160, 200, 220, 212], "text": "270 ±10 %"}},
   {"quantity": "coil_power", "basis": "nominal", "conditions": [], "value": {"not_stated": true}},
   {"quantity": "operate_voltage", "basis": "guaranteed", "conditions": [{"name": "note", "value": "of the coil voltage", "unit": null}], "value": {"value": {"min": null, "typ": null, "max": 75, "unit": "%"}, "page": 1, "bbox": [60, 160, 300, 172], "text": "must operate max. 75 %"}},
   {"quantity": "release_voltage", "basis": "guaranteed", "conditions": [], "value": {"not_stated": true}},
   {"quantity": "contact_current", "basis": "nominal", "conditions": [{"name": "voltage", "value": "250", "unit": "VAC"}, {"name": "note", "value": "resistive", "unit": null}], "value": {"value": {"min": null, "typ": 2, "max": null, "unit": "A"}, "page": 1, "bbox": [60, 300, 300, 312], "text": "2 A at 250 VAC, resistive"}},
   {"quantity": "contact_voltage", "basis": "nominal", "conditions": [], "value": {"value": {"min": null, "typ": 250, "max": null, "unit": "VAC"}, "page": 1, "bbox": [60, 300, 300, 312], "text": "250 VAC"}},
   {"quantity": "switching_voltage", "basis": "abs_max", "conditions": [], "value": {"not_stated": true}},
   {"quantity": "switching_current", "basis": "abs_max", "conditions": [], "value": {"not_stated": true}},
   {"quantity": "switching_power", "basis": "abs_max", "conditions": [], "value": {"not_stated": true}},
   {"quantity": "contact_resistance", "basis": "guaranteed", "conditions": [], "value": {"not_stated": true}},
   {"quantity": "insulation_voltage", "basis": "guaranteed", "conditions": [], "value": {"not_stated": true}},
   {"quantity": "ambient_temperature", "basis": "recommended", "conditions": [], "value": {"not_stated": true}}],
  "ordering": [
   {"number": {"value": "RX2-12", "page": 1, "bbox": [60, 200, 110, 212], "text": "RX2-12"}, "package_as_printed": {"not_stated": true}, "terminals": null, "packing": null}],
  "table": [
   {"id": "p1-1", "key": "order_code", "complete": true,
    "columns": [
     {"heading": "Coil voltage", "quantity": "coil_voltage", "basis": "nominal", "unit": "V", "conditions": []},
     {"heading": "Resistance", "quantity": "coil_resistance", "basis": "nominal", "unit": "Ω", "conditions": []}],
    "rows": [
     {"key": "RX2-5", "cells": [
      {"value": {"min": null, "nom": 5, "max": null, "unit": "V"}, "page": 1, "bbox": [120, 186, 150, 198], "text": "5"},
      {"value": {"min": null, "nom": 47, "max": null, "unit": "Ω"}, "page": 1, "bbox": [160, 186, 220, 198], "text": "47 ±10 %"}]},
     {"key": "RX2-12", "cells": [
      {"value": {"min": null, "nom": 12, "max": null, "unit": "V"}, "page": 1, "bbox": [120, 200, 150, 212], "text": "12"},
      {"value": {"min": null, "nom": 270, "max": null, "unit": "Ω"}, "page": 1, "bbox": [160, 200, 220, 212], "text": "270 ±10 %"}]}]}],
  "codes": {"not_stated": true},
  "nodes": [
   {"id": "coil", "level": "unit", "trait": "coil", "count": 1, "roles": [
    {"role": "start", "terminals": {"value": ["1"], "page": 2, "bbox": [100, 100, 110, 112], "text": "1"}},
    {"role": "end", "terminals": {"value": ["8"], "page": 2, "bbox": [100, 200, 110, 212], "text": "8"}}]},
   {"id": "contact-1", "level": "unit", "trait": "contact", "count": 1, "roles": [
    {"role": "common", "terminals": {"value": ["4"], "page": 2, "bbox": [160, 100, 170, 112], "text": "4"}},
    {"role": "normally_closed", "terminals": {"value": ["2"], "page": 2, "bbox": [120, 100, 130, 112], "text": "2"}},
    {"role": "normally_open", "terminals": {"value": ["3"], "page": 2, "bbox": [140, 100, 150, 112], "text": "3"}}]},
   {"id": "contact-2", "level": "unit", "trait": "contact", "count": 1, "roles": [
    {"role": "common", "terminals": {"value": ["5"], "page": 2, "bbox": [160, 200, 170, 212], "text": "5"}},
    {"role": "normally_closed", "terminals": {"value": ["7"], "page": 2, "bbox": [120, 200, 130, 212], "text": "7"}},
    {"role": "normally_open", "terminals": {"value": ["6"], "page": 2, "bbox": [140, 200, 150, 212], "text": "6"}}]}],
  "contacts": {"always": null, "positions": [
   {"name": "at rest", "returns": false, "joined": {"value": [["4", "2"], ["5", "7"]], "page": 2, "bbox": [90, 90, 180, 220], "text": "1 … 8"}},
   {"name": "energised", "returns": true, "joined": {"value": [["4", "3"], ["5", "6"]], "page": 2, "bbox": [90, 90, 180, 220], "text": "1 … 8"}}]},
  "mechanical": [
   {"on": null, "quantity": "contact_material", "basis": "nominal", "conditions": [], "from": null, "value": {"value": {"words": "AgNi"}, "page": 1, "bbox": [60, 320, 200, 332], "text": "Contact: AgNi"}},
   {"on": null, "quantity": "hole_diameter", "basis": "nominal", "conditions": [], "from": null, "value": {"value": {"min": null, "nom": 1.0, "max": null, "unit": "mm"}, "page": 2, "bbox": [300, 320, 360, 332], "text": "8 x Ø1.0"}}]},
 "provenance": {"guideline": "3", "labellers": [{"name": "example", "model": null, "version": null, "date": "2026-12-28"}]}}
```

## Worked example 5: a part without terminals

Invented sheet "HS spacers", 1 page; category `fastener_spacer_insert`, no class. A drawing shows a hexagonal body with a thread at each end, "SW 5.5" across the
flats and "8 min." for the depth of the thread. The table has the lengths. "Brass, nickel plated. Tightening torque 0.6 Nm max. General tolerance
±0.2": the last is not applied. `HS-M3-10` has no printed explanation: `codes` is `not_stated`. All sizes are mechanical facts. The spacer of 6 mm cannot replace
the target, so it is in the table and not in `ordering`.

```json
{"version": 1, "case": "example-hs-m3",
 "document": {"sha256": "04", "url": null, "pages": 1, "language": "en", "revision": null},
 "manufacturer": "example", "category": "fastener_spacer_insert",
 "target": {"part": "HS-M3-10", "package_as_printed": "", "terminals": 0, "package_code": null},
 "labels": {
  "pin_pages": [], "drawing_pages": [1], "rating_pages": [], "ordering_pages": [1], "table_pages": [1], "mechanical_pages": [1],
  "pins": [], "pins_complete": true,
  "package": {"family_as_printed": {"not_stated": true}, "standard": null, "dimensions": []},
  "land_pattern": {"not_stated": true},
  "ratings": [],
  "ordering": [
   {"number": {"value": "HS-M3-10", "page": 1, "bbox": [60, 414, 130, 426], "text": "HS-M3-10"}, "package_as_printed": {"not_stated": true}, "terminals": null, "packing": null}],
  "table": [
   {"id": "p1-1", "key": "order_code", "complete": true,
    "columns": [
     {"heading": "Thread", "quantity": "thread", "basis": "nominal", "unit": null, "conditions": []},
     {"heading": "L", "quantity": "length", "basis": "nominal", "unit": "mm", "conditions": []}],
    "rows": [
     {"key": "HS-M3-6", "cells": [
      {"value": {"words": "M3"}, "page": 1, "bbox": [140, 400, 170, 412], "text": "M3"},
      {"value": {"min": null, "nom": 6, "max": null, "unit": "mm"}, "page": 1, "bbox": [180, 400, 210, 412], "text": "6"}]},
     {"key": "HS-M3-10", "cells": [
      {"value": {"words": "M3"}, "page": 1, "bbox": [140, 414, 170, 426], "text": "M3"},
      {"value": {"min": null, "nom": 10, "max": null, "unit": "mm"}, "page": 1, "bbox": [180, 414, 210, 426], "text": "10"}]}]}],
  "codes": {"not_stated": true},
  "nodes": [{"id": "thread", "level": "feature", "trait": "thread", "count": 2, "roles": []}],
  "mechanical": [
   {"on": "thread", "quantity": "thread", "basis": "nominal", "conditions": [], "from": null, "value": {"value": {"words": "M3"}, "page": 1, "bbox": [140, 414, 170, 426], "text": "M3"}},
   {"on": "thread", "quantity": "thread_length", "basis": "guaranteed", "conditions": [], "from": null, "value": {"value": {"min": 8, "nom": null, "max": null, "unit": "mm"}, "page": 1, "bbox": [200, 200, 240, 212], "text": "8 min."}},
   {"on": null, "quantity": "length", "basis": "nominal", "conditions": [], "from": null, "value": {"value": {"min": null, "nom": 10, "max": null, "unit": "mm"}, "page": 1, "bbox": [180, 414, 210, 426], "text": "10"}},
   {"on": null, "quantity": "width", "basis": "nominal", "conditions": [], "from": null, "value": {"value": {"min": null, "nom": 5.5, "max": null, "unit": "mm"}, "page": 1, "bbox": [200, 220, 240, 232], "text": "SW 5.5"}},
   {"on": null, "quantity": "material", "basis": "nominal", "conditions": [], "from": null, "value": {"value": {"words": "Brass"}, "page": 1, "bbox": [60, 500, 300, 512], "text": "Brass"}},
   {"on": null, "quantity": "finish", "basis": "nominal", "conditions": [], "from": null, "value": {"value": {"words": "nickel plated"}, "page": 1, "bbox": [60, 500, 300, 512], "text": "nickel plated"}},
   {"on": null, "quantity": "tightening_torque", "basis": "abs_max", "conditions": [], "from": null, "value": {"value": {"min": null, "nom": null, "max": 0.6, "unit": "Nm"}, "page": 1, "bbox": [60, 514, 300, 526], "text": "Tightening torque 0.6 Nm max."}}]},
 "provenance": {"guideline": "3", "labellers": [{"name": "example", "model": null, "version": null, "date": "2026-12-28"}]}}
```
