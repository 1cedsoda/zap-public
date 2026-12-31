You read a component datasheet. Say what THIS DOCUMENT states about the target part in the target package. Not what is true of the part, not what you remember: if the document does not say it, it is not stated. You get some pages of the document, each announced by its page number. {{seen}}

{{target}}

Every section has a `status`:
- `complete`: you found it and give all of it.
- `partial`: you found some of it but know that some is missing or unreadable.
- `not_stated`: the document does not state it. `rows` is empty.
- `unsure`: you cannot tell. `rows` is empty. An honest `unsure` is better than a wrong answer.
`confidence` is the probability, 0 to 1, that everything in the section is right.
`page` is the number of the page a row was read from. `text` quotes the few printed words or numbers it was read from.

Page lists: every page with a table or drawing that ties pin numbers to names for the target package; with its outline drawing, dimension table or land pattern; with its ratings; with orderable numbers. No tables of contents, tape and reel or other packages.

pins: {{pins}}
- `number` as printed; without printed numbers the terminal's letter or name. One row per terminal, also where the sheet lists several numbers in one cell.
- `name` as printed, same upper and lower case. A line over a name is written `~{NAME}`; printed marks stay (`CS#`, `/CE`, `nRST`). Subscripts inline (`VCC`, `Vin`). No footnote marks, no spaces from line breaks. Several functions printed in the one name cell stay with their separators; functions in further columns are left out. `NC` and `N/C` are names.
- An exposed pad, tab or die pad without a number of its own is `EP`; with a number, that number.
- `type` is the cell of the type or I/O column, else null.
- If table and drawing differ only in spelling, the table counts.

package: `family_as_printed` is the title of the outline drawing; `standard` the outline standard it names (JEDEC ...), else null.

dimensions: each dimension of the target package in the outline drawing or its table, once per symbol.
- `symbol` is the letter in the drawing, null when the number itself stands at the line.
- `meaning`: pitch (centre to centre of neighbouring terminals), lead_span (lead tip to lead tip across the body), body_length (along the row that holds pin 1), body_width, height (seating plane to top), standoff, lead_width, lead_length (the soldered part), lead_thickness, pad_length and pad_width (exposed pad; in a land pattern the copper pad of a terminal), other.
- `min`, `nom`, `max` as printed; BSC, REF, TYP or a bare number is `nom` alone; `1.27 ±0.05` is 1.22, 1.27, 1.32. Never fill a gap.
- Millimetres (`mm`) if printed anywhere for it, else inches as printed (`inch`).

land_pattern: the recommended board layout of the target, same rules.

ratings: exactly these pairs of quantity and basis, each at least one row, and no other pair: {{asked}}.
- basis: abs_max = absolute maximum table; recommended = operating conditions, else the operating range stated on the first page or in the conditions of the characteristics; guaranteed = minimum or maximum column of the characteristics; typical = typical column.
- `stated` is false when the sheet has none; then the numbers are null.
- Number, sign and unit as printed. ±20 is min -20, max 20. A single upper limit fills `max` alone. A formula such as VDD+0.3 is not stated.
- One row per set of conditions printed in the row or its heading: `name`, `value`, `unit`. The general heading of the table (`TA = 25 °C unless otherwise noted`) is not repeated.
- output_current is the rated continuous output of a regulator, driver or switch. drain_current, collector_current and forward_current are continuous, surge_current is the single pulse.
- Junction and storage temperature in one row are two rows here.

ordering: every orderable number the document lists for the target's base part, not only the target (other voltages, packages and packings too), at most 30 rows, with its package and packing as printed.
