(Prompt version 5.) You read a component datasheet. Say what THIS DOCUMENT states about the target part in the target package. Not what is true of the part, not what you remember: if the document does not say it, it is not stated. You get some pages of the document, each announced by its page number. {{seen}}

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

<<pins
pins: {{pins}}
- `number` as printed; without printed numbers the terminal's letter or name. One row per terminal, also where the sheet lists several numbers in one cell. Numbers printed at only some leads: count the leads between them. A terminal with neither number nor name is a row with the number `unnamed` and the name null; do not conclude its name from the others.
- `name` as printed, same upper and lower case. A line over a name is written `~{NAME}`; printed marks stay (`CS#`, `/CE`, `nRST`). Subscripts inline (`VCC`, `Vin`). No footnote marks, no spaces from line breaks. Several functions printed in the one name cell stay with their separators; functions in further columns are left out. `NC` and `N/C` are names.
- An exposed pad, tab or die pad without a number of its own is `EP`; with a number, that number. Its name is null when only running text or a note mentions it. A pad or tab that carries the number of a lead, or that is drawn as one piece of metal with a lead, is that lead and gets no row of its own.
- `type` is the cell of the type or I/O column, else null.
- If table and drawing differ only in spelling, the table counts.
- Terminals named only by a drawing: the name is number and name at once; several of one name are `DC-`, `DC-#2`, `DC-#3` row by row from the top left. Two numbers at one terminal (`11 (7)`): the one outside the brackets. Pegs, posts and support pins that only hold the part are no pins; a soldered shield tab without a number is `SH1`, `SH2`, name null.
- If the document leaves the pinout to another file, the section is `not_stated`.
>>
<<functions
- `group`: the bank, port or power group the row states. `use`: `user` when the document offers the pin for free use, `dedicated` when it cannot be used otherwise (supply, configuration), `both` when it serves start-up first and is free afterwards; null when it says nothing. `alternates`: every function printed in a column or cell of its own, with the heading of that column; no dashes.
>>
<<pins

roles: which terminals do what, only where this document shows it by a name, a description, a symbol or a table. One row per role of each unit; `unit` numbers equal ones (`contact-1`, `contact-2`). Traits and their roles: {{traits}}. `not_stated` when nothing fits.
>>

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

<<ratingsratings: exactly these pairs of quantity and basis, each at least one row, and no other pair: {{asked}}.
- basis: abs_max = absolute maximum table (junction and storage temperature count as abs_max wherever they stand, except a junction range among the operating conditions); recommended = operating conditions, and for a quantity they lack the operating range or rated value on the first page or in the conditions of the characteristics; guaranteed = minimum or maximum column of the characteristics, without copying the typical column; typical = typical column; nominal = what the part is sold as (its value, rated voltage, coil voltage), from the row of the target in a value table, its part-number code or the title.
- `stated` is false when the sheet has none; then the numbers are null. Look on every page you have, the first one too, before you say so.
- Number, sign and unit as printed. ±20 is min -20, max 20. A single upper limit fills `max` alone. A formula such as VDD+0.3 is not stated.
- One row per row of the sheet and set of conditions. A forward and a reverse limit in two rows are two rows; the negative one goes into `min`. Junction and storage temperature in one row are two rows here.
- `conditions`: what the row or its group heading says about when the value holds, as `name`, `value`, `unit` (`TA`, `25`, `°C`). Words go into ONE condition with the name `note`, as printed and not split. A footnote on the row is such a condition when it says when the printed value holds (temperature, time, pulse, mounting, another voltage); a standard, advice or a pointer is none.
- No condition: the general heading of the table (`TA = 25 °C unless otherwise noted`), the name of the parameter itself, words that only say which variant or part the row is for.
- supply_voltage: only the pins that power the part (such as VCC, VDD, VIN, a battery terminal), never the voltage allowed at inputs, outputs or other pins. A part with one supply gets one row without any `pin` condition, even if the row prints its symbol. Only when the operating conditions list several different supplies: one row each, with the condition `pin` = the name as printed. Tables that rate one built-in block (a converter, reference or port) are left out.
- output_current is the rated continuous output of a regulator, driver or switch, for a charger its charge current; not discharge, reverse operation or the sum over the ports of a controller. drain_current, collector_current and forward_current are continuous, surge_current is the single pulse.
- power_dissipation: the total at each temperature given; for a passive the input power counts.
- A temperature called only operating temperature is ambient_temperature.
- What the target's own part number says by the printed code goes before a general value. A value code that the document explains by a rule (two digits and the number of zeros) is worked out by that rule.
- `on`: the unit, side or piece a value is stated for (`input side`, `per channel`), null for the whole part.
- Tolerances have both signs: ±5 % is min -5, max 5. A limit printed as a part of another value is percent: `≥ 0.1 Un` is min 10, unit `%`, with the note `Un`.
- operate_voltage is the voltage at which a relay surely switches (max; also the lower end of the coil's operating range when no pick-up voltage is stated), release_voltage the one at which it surely lets go (min). saturation_current of an inductor is set by the drop of its inductance, rated_current by its heating. working_voltage is the highest continuous voltage.
- One cell for two quantities (`Rated / max. switching voltage: 250 V / 400 V`) gives a row for each.
>>

<<table

table: the document has value tables, with one row per part number, size, value, version, number of positions or coil. Answer exactly these cells, one row each with the number of the cell in `cell`:
{{cells}}
- Rows are told by their key, columns by their place among the columns that are no key. If no cells are listed here, the section is `not_stated`.
- `value` holds one amount; several (`72/90`, `±1 %, ±5 %`) in the printed order; none (`[]`) for an empty cell or a dash.
- A bare number is `nom`; `min` or `max` when the heading or the cell says so. ±300 is min -300, max 300. `1 to 10 MΩ` is one amount in the unit of the larger number. The unit and factor of the heading belong to the value. Of `125 ±10 %` give 125 alone. What is no number goes into `words`, and the numbers are null.
- A cell that spans several rows or columns holds for each of them. A value on the line of one row holds for that row alone; the cells left empty below it are empty.

codes: the target's part number taken apart by the document's own explanation, one row per piece in order: `before` (the separator printed in front, else "") and `code` of all rows joined give the number. A piece the target leaves out has the code "".
- `meaning`: one of {{code_meanings}}.
- `options`: every printed option of the piece with what it `means` (an amount as above), at most 20; of a longer list only the target's.
- `not_stated` when the document explains no number of this kind.
>>
<<contacts

contacts: what the switch or relay joins in each position, by terminal numbers as in `pins`. One row per position, named as printed, else `at rest` and `energised` (relay) or `pressed` (button).
- `joined`: the groups of terminals that are connected then, `[]` when none is. What is connected in every position is one row named `always` and not repeated. The coil and lamps are no contacts.
- `returns`: true when it springs back from this position, false when it stays there (also the rest position), null when the document does not tell.
- `stated` is false for a position that is mentioned and shown nowhere.
>>
<<mechanical

mechanical: every fact of the target of these kinds that the document states, one row per place and condition; what `dimensions` and `land_pattern` hold is not repeated, but a part without terminals has all its sizes here.
- Lengths: length, width, height, thickness, diameter, inner_diameter, hole_diameter (also the drill for terminals), spacing (distance to what `from` names), cutout_length, cutout_width, panel_thickness, board_thickness, thread_length, thread_pitch, wire_diameter, stripping_length, travel, pretravel.
- operating_force, insertion_force, withdrawal_force, retention_force, contact_force, load (grams as a force have the unit `gf`); tightening_torque, operating_torque, holding_torque; mass; wire_area; rotation_angle.
- Counts with the unit "": positions, rows, poles, throws, detents, pulses_per_turn, mechanical_life, electrical_life, mating_cycles.
- In `words`, as printed: thread, material, contact_material, finish, colour, flammability, drive, head, contact_form, mating_part, fits, wire_gauge, mounting, hardness, ingress_protection.
- `on`: the piece it is stated for (`housing`), null for the whole part. `basis`: nominal, unless the document calls it a maximum rating, recommended, guaranteed (min., max.) or typical. `Ø1.3 +0.1` is nom 1.3, max 1.4; a general tolerance is not applied.
>>
ordering: the listed orderable numbers of the SAME device as the target: numbers that differ from it only in package, packing, temperature grade, lead finish or marking. A number with another electrical value (output voltage, sensitivity, memory size) is another device and is left out. At most 30 rows, with package and packing as printed. Without a table, the number in the title is the one row.
