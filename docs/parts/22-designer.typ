#import "lib.typ": *

= Together with the designer <marriage>

ZapSourcing and ZapDesigner are two sides of one repository. ZapDesigner is the program one designs with, ZapSourcing the world
of parts behind it.

#decision[One repository, still two sides][Code that both need lies in ZapDesigner's pure crates, knowledge about parts in
ZapSourcing. `tools/check_layers.py` holds it: of the `zap-*` crates only the program `zap` may use a `zs-*` crate, never the
language, the solvers or the editor.]

== Who owns what

#table(
  columns: (1fr, 1fr),
  [ZapDesigner: the design], [ZapSourcing: the world of parts],
  [Language, std, generic components, package generators], [Which parts exist, under stable ids, by maker],
  [Requirement of an instance, "satisfies", selection over the whole board], [Pins, limits, packages with source, page and licence],
  [Lock, BOM, `zap ready`], [Series, maker aliases, alternates by data],
  [Rules that judge a part in its circuit], [Datasheets, extraction, review, conflicts],
  [Formats, numbers, distributor protocols (`zap-distributors`)], [Terms of sources and what may be passed on],
)

- A build asks nobody. The parts side is asked when somebody adds a part or fetches offers; what came lies in `lib/`, `supply/` and
  the lock.
- What std has checked by hand (`std::parts`), the library does not offer a second time.

== What crosses the border <border>

*A part as Zap source.* `zs library` writes every part as a module with an index; `zap library search|add --source zapsourcing` and
the parts view of the editor read them.

```
component AP2112K_3_3TRG1_Diodes_Incorporated(
  part: PartId = PartId { manufacturer: "Diodes Incorporated", mpn: "AP2112K-3.3TRG1", datasheet: ".." },
  package: Package = Sot23(5),
  pads: {Pin: PadId} = {vin: 1, gnd: 2, en: 3, vout: 5},
  unconnected: PadId = 4,
) {
  require(vin, voltage: <= 6.5V, level: abs_max, because: "ds page 3: Supply Voltage")
  limits(datasheet("ds page 3"))
  provenance(source: "zapsourcing", id: "part_7qff9c872hcbngw8fv0tntsv8h", .., status: checked)
}
```

- *The id is ZapSourcing's*, and the name carries the maker where a number has several.
- *A generator before copper:* where std can draw the outline, the package is `Sot23(5)`, or `GullWing { .. }` with its dimensions;
  else its pads are written out.
- *Only what is known.* A conflict or a value from one weak source is left out and named in a comment.
- *Meaning.* A linear regulator says `regulates`, a diode `rectifies`, so the rules judge them as parts of std.

== Risks

- An extracted value can be wrong with every formality in order. `imported`, `checked` and `verified` are therefore different, and a
  release refuses what nobody confirmed.
- std draws the land patterns of both sides, so a mistake there is in every library. `crates/parts/zs-check/examples/land_report.rs`
  compares them with KiCad's; no-lead packages with an odd number of pins have no drawing, and their pads are written out.
