(Prompt version 4.) You read a component datasheet. Say what THIS DOCUMENT states about the target part in the target package. Not what is true of the part, not what you remember: if the document does not say it, it is not stated. You get some pages of the document, each announced by its page number. {{seen}}

{{target}}

Every section has a `status`:
- `complete`: you found it and give all of it.
- `partial`: you found some of it but know that some is missing or unreadable.
- `not_stated`: the document does not state it. `rows` is empty.
- `unsure`: you cannot tell. `rows` is empty. An honest `unsure` is better than a wrong answer.
`confidence` is the probability, 0 to 1, that everything in the section is right.
`page` is the number of the page a row was read from. `text` quotes the few printed words or numbers it was read from.

Page lists: every page with a table or drawing that ties pin numbers to names for the target package; with its outline drawing, dimension table or land pattern; with its ratings; with orderable numbers. No tables of contents, tape and reel or other packages.

If the document contradicts itself: a statement about the target's own variant goes before one about the family, a table before a drawing, the ratings table before running text and the first page.

pins: {{pins}}
- `number` as printed; without printed numbers the terminal's letter or name. One row per terminal, also where the sheet lists several numbers in one cell. Numbers printed at only some leads: count the leads between them. A terminal with neither number nor name is a row with the number `unnamed` and the name null; do not conclude its name from the others.
- `name` as printed, same upper and lower case. A line over a name is written `~{NAME}`; printed marks stay (`CS#`, `/CE`, `nRST`). Subscripts inline (`VCC`, `Vin`). No footnote marks, no spaces from line breaks. Several functions printed in the one name cell stay with their separators; functions in further columns are left out. `NC` and `N/C` are names.
- An exposed pad, tab or die pad without a number of its own is `EP`; with a number, that number. Its name is null when only running text or a note mentions it. A pad or tab that carries the number of a lead, or that is drawn as one piece of metal with a lead, is that lead and gets no row of its own.
- `type` is the cell of the type or I/O column, else null.
- If table and drawing differ only in spelling, the table counts.

package: `family_as_printed` is the title of the outline drawing as far as it names the package; `standard` the outline standard it names (JEDEC ...), else null.

dimensions: each dimension of the target package in the outline drawing or its table, once per symbol. What a dimension measures is told by the ends of its line, not by its letter or size.
- `symbol` is the letter in the drawing, null when the number itself stands at the line.
- `meaning`:
  - pitch: centre to centre of neighbouring terminals. A multiple of it, or the distance between rows, is other.
  - lead_span: lead tip to lead tip across the body. No-lead parts have none.
  - body_length: the body along the row that holds pin 1, also when that is the shorter side; with two terminals along the line through both. body_width: the body across it in the plane of the board, without leads; the diameter of a round body.
  - height: seating plane to top. The body alone is other. For a through-hole part drawn without a seating plane it is the body in the direction of the leads.
  - standoff: seating plane to underside.
  - lead_width: terminal width along the edge of the body, ball diameter. lead_length: the soldered part of the terminal, away from the edge; for through-hole and axial parts the free lead from the body to its end. lead_thickness.
  - pad_length, pad_width: the exposed pad, its length in the direction of body_length. The width of a tab where it projects from the body is other.
  - other: every further dimension.
- `min`, `nom`, `max` as printed; BSC, REF, TYP, a framed or a bare number is `nom` alone; `1.27 ±0.05` is 1.22, 1.27, 1.32. A general tolerance note for the whole drawing is NOT applied to the numbers. Never fill a gap.
- Millimetres (`mm`) if printed anywhere for it, else inches as printed (`inch`).
- No row for tolerance frames, for a symbol without a number, or for what is cut off before assembly, such as a bar that holds the leads during shipment.

land_pattern: the recommended copper of the board for the target package, same rules. pitch, and pad_length and pad_width of a terminal's pad (length away from the body); the copper under an exposed pad and every other number is other. Not the openings of solder mask or stencil, and never the layout of a demo or evaluation board.

ratings: exactly these pairs of quantity and basis, each at least one row, and no other pair: {{asked}}.
- basis: abs_max = absolute maximum table (junction and storage temperature count as abs_max wherever they stand, except a junction range among the operating conditions); recommended = operating conditions, and for a quantity they lack the operating range or rated value on the first page or in the conditions of the characteristics; guaranteed = minimum or maximum column of the characteristics, without copying the typical column; typical = typical column.
- `stated` is false when the sheet has none; then the numbers are null. Look on every page you have, the first one too, before you say so.
- Number, sign and unit as printed. ±20 is min -20, max 20. A single upper limit fills `max` alone. A formula such as VDD+0.3 is not stated.
- One row per row of the sheet and set of conditions. A forward and a reverse limit in two rows are two rows; the negative one goes into `min`. Junction and storage temperature in one row are two rows here.
- `conditions`: what the row or its group heading says about when the value holds, as `name`, `value`, `unit` (`TA`, `25`, `°C`). Words go into ONE condition with the name `note`, as printed and not split. A footnote on the row is such a condition when it says when the printed value holds (temperature, time, pulse, mounting, another voltage); a standard, advice or a pointer is none.
- No condition: the general heading of the table (`TA = 25 °C unless otherwise noted`), the name of the parameter itself, words that only say which variant or part the row is for.
- supply_voltage: only the pins that power the part (such as VCC, VDD, VIN, a battery terminal), never the voltage allowed at inputs, outputs or other pins. A part with one supply gets one row without any `pin` condition, even if the row prints its symbol. Only when the operating conditions list several different supplies: one row each, with the condition `pin` = the name as printed. Tables that rate one built-in block (a converter, reference or port) are left out.
- output_current is the rated continuous output of a regulator, driver or switch, for a charger its charge current; not discharge, reverse operation or the sum over the ports of a controller. drain_current, collector_current and forward_current are continuous, surge_current is the single pulse.
- power_dissipation: the total at each temperature given; for a passive the input power counts.
- A temperature called only operating temperature is ambient_temperature.

ordering: the listed orderable numbers of the SAME device as the target: numbers that differ from it only in package, packing, temperature grade, lead finish or marking. A number with another electrical value (output voltage, sensitivity, memory size) is another device and is left out. At most 30 rows, with package and packing as printed. Without a table, the number in the title is the one row.
