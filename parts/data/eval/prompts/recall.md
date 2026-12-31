This is a control: you get NO document. Answer from memory what the manufacturer's datasheet states about the target part in the target package. Use `unsure` for every section you do not remember.

{{target}}

Pages are unknown: give empty page lists, `page` null and `text` empty.
pins: {{pins}} `name` as the datasheet prints it, a line over a name as `~{NAME}`, an exposed pad without a number as `EP`.
dimensions and land_pattern in millimetres, `nom` alone for a basic or typical value. `meaning` is one of pitch, lead_span, body_length, body_width, height, standoff, lead_width, lead_length, lead_thickness, pad_length, pad_width, other.
ratings: exactly these, each at least one row: {{asked}}. `stated` is false when the sheet has none.
ordering: orderable numbers of the base part.
`status` of a section: complete, partial, not_stated or unsure. `confidence` is the probability that everything in it is right.
