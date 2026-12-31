#import "lib.typ": *

= Targets: one part, many consumers <targets>

ZapSourcing serves more than ZapDesigner. The web demo comes first, then Zap, and after that KiCad,
Altium, EasyEDA, Eagle, or whatever a team uses. So the part world must not be shaped like any one of them.
Every consumer is a *target*: an adapter that turns the same neutral artifacts into what that consumer
reads, reports what it could not carry over, and passes the licence check on the way out. The web demo is
the first target, Zap the second, KiCad the third; none of them is special in the core.

This is the business of Ultra Librarian and SamacSys today: one model per part, exported to many CAD tools
(@prior). The difference here is that the model is derived and checked, not drawn by hand, and that the
export is a derivation rule with provenance and licence like everything else.

== Three layers

#table(
  columns: (auto, 1fr, auto),
  [Layer], [Content], [Knows targets],
  [Facts], [Identities and claims, typed by the Zap std vocabulary (units, value sets, meanings, conditions,
    category interfaces) (@claims, @model)], [no],
  [Neutral artifacts], [Package, footprint, symbol, body, pin map, part record: the `zs-ir` types, derived by
    the engine (@derivation) from any source], [no],
  [Targets], [One adapter per consumer and format version: emit, fidelity report, naming and library
    layout, licence check], [yes, only here],
)

#decision[Zap std is the vocabulary, Zap source is a target][This sharpens the decision of @model. Zap's std
still types every fact: units, tolerances, meanings and category interfaces are Zap's, and no second
vocabulary exists. But extraction and import no longer write Zap source directly; they write claims and
neutral artifacts, and the Zap target emits Zap source from them. Reason: if Zap source were the hub, every
other target would go through Zap's language and its release train, and ZapSourcing could not serve a KiCad
user before Zap supports everything KiCad needs.]

#risk[Two models drift][`zs-ir` and Zap's package and footprint model could diverge. Counter: `zs-ir` holds
only geometry, pin mapping and fields, never semantics; values inside it use Zap's unit and value types; the
Zap target is lossless by contract and its test (IR to Zap source to `zap check`) runs on every reference
part.]

== The neutral artifacts

The IR is a superset of what the targets need: anything one target can express and another cannot is
kept, and the poorer target reports the loss. It is versioned (`zs-ir` 0, 1, ...) and serialized as JSON for
the web and for tests.

#table(
  columns: (auto, 1fr),
  [Artifact], [Content],
  [`Package`], [Family and parameters (pitch, body, terminals, exposed pads), standard names (IPC-7351,
    JEDEC, EIAJ where known), terminal list; the input to generators],
  [`Footprint`], [Pads (rect, rounded rect, circle, oval, trapezoid, custom polygon) with number, position,
    rotation, layers by *role* (copper, paste, mask) on a side, drill and plating, mask and paste expansion,
    thermal relief hints; outlines by role (silkscreen, fabrication, courtyard, keepout, assembly); pin 1;
    origin; the generator and parameters it came from, if any, so a parametric target can keep them],
  [`Symbol`], [Units with body and pins; pin number, name, electrical type, direction, side, position, length;
    alternate pin functions; hidden power pins; De Morgan alternates; field positions],
  [`Body`], [STEP and GLB by hash, or a primitive with `degraded: true`; transform to the footprint origin],
  [`PinMap`], [Symbol pins to package terminals to footprint pads, many to many (exposed pad, multiple GND
    pins)],
  [`PartRecord`], [Fields every target maps: MPN, manufacturer, description, value, datasheet link,
    orderable codes per distributor, lifecycle, the licence and notices],
)

Layers are named by role, never by a tool's layer name (`F.Cu`, `Top Layer`). The mapping from role to
layer is a target's business.

== The target interface

```rust
pub trait Target {
    fn id(&self) -> &'static str;             // "web", "kicad", "eagle", "librepcb", "easyeda"
    fn label(&self) -> &'static str;          // the tool's name as users know it
    fn format(&self) -> &'static str;
    fn evidence(&self) -> Vec<Evidence>;      // what the output was checked with
    fn capabilities(&self) -> Capabilities;   // custom pads, alternate pins, parametric, 3D formats
    fn plan(&self, part: &PartBundle, profile: &Profile) -> Fidelity;
    fn write_library(&self, library: &Library, profile: &Profile) -> Vec<File>;

    // Provided: one part is a library of one.
    fn emit(&self, part: &PartBundle, profile: &Profile) -> Result<Emission, Refusal>;
    fn descriptor(&self) -> Descriptor;       // for a download menu, with the experimental flag
}

pub struct Fidelity { pub losses: Vec<Loss> }          // what is dropped or approximated, and where
pub fn targets() -> Vec<Box<dyn Target>>;
```

- *Every emission is a derivation rule* (`target.kicad.footprint@1` for KiCad format 9): memoized by input
  hashes and target version, with provenance; changing a target re-emits only its outputs.
- *The profile is the user's taste*: naming style, library split (one library per category or per
  project), field names (`LCSC` for the JLC plugins), grid, density level, fab profile. Same part, two
  profiles, two hashes.
- *Fidelity is a value, not a log line.* A loss names the element and the reason ("alternate pin functions
  dropped: target has none"). A profile may forbid certain losses; then the answer is Impossible instead of a
  silent downgrade, in the terms of @derivation.
- *Licence is checked per emission* (@licences). Share-alike inputs stay share-alike in the output; a
  `user-import-only` input is never emitted for anyone else; every export carries its notices file.

=== Many parts, one library

`library::export(target, items, profile)` writes one library for a list of parts, for example a project's
BOM. A footprint or 3D model that several parts share is written once. Two different things with one name
are told apart by manufacturer, then by a content hash. The result does not depend on the order of the
list, so equal lists give equal bytes. A part whose losses the profile forbids is left out and listed under
`refused`; the others are still written. `NOTICES.txt` lies beside the library. The caller checks the
licences first and passes the notices in.

=== Evidence, and what experimental means

Every target says what its output was checked with: the format's own tool opened it (`Tool`), it is valid
against the vendor's schema (`Schema`), another vendor's importer read it (`Importer`), our own reader gave
the same part back (`RoundTrip`), or it equals reviewed files (`Golden`).

#decision[Without the tool or its schema, a format is experimental][A target with neither `Tool` nor `Schema`
evidence carries `experimental: true` in its descriptor, and a download menu shows that. Reason: our reader
shares the misunderstandings of our writer, and a foreign importer may be more lenient than the tool.]

=== Previews

`svg::symbol` and `svg::footprint` draw the IR as a standalone SVG on the server, for lists and for places
without JavaScript. `Preview::THUMB` leaves out names and numbers, `Preview::FULL` shows them. Colours,
layers and the view box follow the web renderers (@web).

=== The quality card

`zs_check::card::quality_card` lists what was checked on one part: pads against the package drawing and
against each library, pin 1 and numbering, the symbol against the pin table, pin map, body against pads,
courtyard, silkscreen, and which inputs were assumed or have one source only. Every item has a status
(passed, failed, not checked, assumed), what it was compared with, the measured numbers and the elements
concerned.

#decision[No overall score][A check that could not run is `not_checked` with the missing input named, never
passed. One number would hide exactly that. A failed item is a difference to look at, not always an error of
ours: libraries disagree with each other, too.]

On the KiCad test footprints of `zs-check` the courtyard and silkscreen limits give one finding, and it is
real: the 3215 crystal has its ink 0.015 mm from the pads.

== Targets

#table(
  columns: (auto, 1fr, auto, auto),
  [Target], [Output], [Status of facts], [When],
  [Web], [The IR as JSON for the interim renderers (@web), plus GLB bodies], [ours], [built],
  [Zap], [`component` and package source in std style, `because` and `provenance(..)`; lossless by contract],
    [ours], [built],
  [KiCad], [`.kicad_sym`, `.kicad_mod`, STEP and VRML, library tables; format versions as separate targets.
    ZapDesigner's `zap-io-kicad` (S-expression writer, units) is reused where it fits], [formats: known from
    the libraries we import], [built],
  [Eagle / Fusion Electronics], [One `.lbr`, XML of version 7.7.0], [format *verified* against `eagle.dtd`;
    not opened in Eagle or Fusion], [built],
  [LibrePCB], [`.lplib` directory, file format 2], [*verified* with `librepcb-cli` 2.1.1], [built],
  [EasyEDA Standard], [One JSON document per symbol and footprint], [format documented; not opened in
    EasyEDA], [built, experimental],
  [Altium], [No target of its own; the Eagle library through Altium's import wizard], [importer documented;
    import *unverified*], [see below],
  [Plain exchange], [STEP per body, CSV of fields, IPC-7351 names], [ours], [any time],
)

=== What the formats rest on

Sources read on 26 December 2026.

- *Eagle*: `eagle.dtd` 7.7.0 (CadSoft 2016, CC BY-ND 3.0). Its header allows programs that read or write the
  format, provided EAGLE 7.7.0 can read the files without errors *(verified)*. We read the copy in a
  #link("https://raw.githubusercontent.com/drtrigon/eagle/master/doc/eagle.dtd")[public mirror], not one from
  Autodesk. A test validates the output against it. That Fusion Electronics opens the file is *unverified*.
- *LibrePCB*: its own command line tool opens the library with all elements. Element identifiers are derived
  instead of random: a package keeps its identifier as long as its name and geometry stay the same.
- *EasyEDA*: the Standard edition's format is
  #link("https://docs.easyeda.com/en/DocumentFormat/EasyEDA-Format-Standard/index.html")[documented by the
  vendor] *(verified)*. EasyEDA was not run, so the target is experimental. The Pro edition has a
  #link("https://prodocs.easyeda.com/en/format/index/")[format of its own], which is not written.
- *Altium*: the
  #link("https://www.altium.com/documentation/altium-designer/design-tools-interfacing/eagle-import")[EAGLE
  importer] takes XML files saved by versions 6.4 to 9.4 and turns an `.lbr` into `.SchLib` and `.PcbLib`
  *(verified in the documentation)*. The
  #link("https://www.altium.com/documentation/altium-designer/design-tools-interfacing")[KiCad importer] is
  documented up to KiCad 8, and our KiCad files are newer. We found no official specification of the binary
  formats, without searching exhaustively.

#decision[Altium through the Eagle library][The 7.7.0 `.lbr` lies in the range Altium documents, so it is the
route we offer. We write no native Altium files: nothing here could open them, and an unchecked binary file is
worse than a documented import. Open: one import in Altium Designer by hand, comparing pads, pins and the pin
map of the six reference parts.]

Delivery is separate from format: a single download, a library package for a project's whole BOM, an API or
MCP call, or a live library that a tool reads directly. Whether KiCad's database and HTTP libraries can serve
as such a live library is unverified and checked when the KiCad target is built.

== Round trips prove the IR

KiCad and LibrePCB are sources and KiCad is a target, so the IR is tested by round trip: import a KiCad
footprint and symbol, emit them again through the KiCad target, compare. Geometry must agree within
tolerance; every difference is either a bug or a listed, explained loss. The same 15 reference parts
(@reference) are golden tests for every target. A new target is done when it passes its round trip
(where it is also a source) or its golden tests, and its fidelity reports name every loss on the reference
parts.

Six parts are the golden set of the file targets today: SOT-23-5, SOIC-8, VQFN-16 with exposed pad, 0402,
SMA diode and a USB-C receptacle with slots. The tests with the real tools run where `ZS_LIBREPCB_CLI` and
`ZS_KICAD_CLI` name them, and are skipped elsewhere.

#note[What adding a format costs][One module implementing `Target`, golden files, a terms check for the format,
and evidence. No change to facts, artifacts, sources or the other targets. If it needs more, the boundary is
wrong.]
