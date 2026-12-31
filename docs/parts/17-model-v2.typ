#import "lib.typ": *

= The second model <model-v2>

The proof of concept worked end to end, and nearly every bug it had came from meaning that lived in a
name or a heuristic: an operating range and an absolute maximum under one `vin_max`, two outlines under
`SOT-23-3`, derived values stored like facts, a table cell that became a part. This chapter fixes the contracts
of the rebuild. It keeps claims with provenance, the four answers, licence propagation, connections with a
contract suite and the neutral artifacts with targets.

== Properties have a definition <v2-schema>

Crate `zs-schema` holds the registry. A claim's `property` is the id of a definition or a source's free
attribute; nothing else can be written.

```
PropertyDef {
  id:         "supply_voltage.abs_max",   // <quantity>.<basis>, or a plain id for non-electrical facts
  quantity:   "supply_voltage",
  basis:      Some(AbsMax),               // AbsMax | Recommended | Guaranteed | Typical | Nominal
  shape:      UpperLimit,                 // UpperLimit | LowerLimit | Range | Scalar | Text | Int | Json
  unit:       Some(Volt),
  tolerance:  0.02,
  conditions: ["load_current"],           // conditions without which two values cannot be compared
  order:      [Review, Extract, Import, Grammar, Derive],
  newest_wins: false,
}
```

- Ids of the first set: `supply_voltage.abs_max`, `supply_voltage.recommended`, `output_voltage.nominal`,
  `output_current.recommended`, `ambient_temperature.recommended`, `storage_temperature.abs_max`,
  `junction_temperature.abs_max`, `dropout_voltage.typical`, `forward_voltage.typical`,
  `reverse_voltage.abs_max` and the passives' `resistance.nominal`, `capacitance.nominal`, ...
- A source maps its fields in a declared table: source field to property id and shape, or to
  `attr.<connection>.<raw>`. A free attribute belongs to its source and is never compared with another
  source's. A test walks each connection's fixtures and fails on a field that is neither mapped nor free.
- Two claims are *comparable* when they share the property and state no condition with different values. A
  value whose definition names a condition the claim does not state is *underspecified*: it can confirm, it
  cannot conflict. Only comparable values that disagree beyond the tolerance are a conflict.
- A single number for a `Range` property is normalised by the mapping (`Input Voltage: 6 V` is a range with an
  upper end), not guessed by the comparison.

== A package is an outline, a name is an alias <v2-outline>

`zs-identity` defines `Outline`: family, terminals, body, pitch, lead span, exposed pad and `Numbering`
(`CounterClockwise`, `Row`, `TabIs(n)`, `Polarized { cathode }`). The package identity's key is
`outline:<canonical form>` with rounded dimensions, and the numbering is part of it.

- `data/packages/outlines.toml` lists the known outlines with their JEDEC or IPC name, dimensions and source.
- An alias table maps names to outlines, one to many: `SOT-23-3` names TO-236 and MO-178. Resolving a name
  gives `Unique`, `Default { chosen, others, why }` or `Unknown`; stated dimensions narrow the set first. An
  assumed default is visible on the part, not silent.
- Library footprints resolve by the geometry of their pads (pitch, lead span, numbering), with the name as a
  hint. Generators take an `Outline`, never a name.

== Facts are stored, derivations are a cache <v2-cache>

The change log holds what a source, a person or the engine's identity decisions said. Everything a rule
computes (artifacts, extracted claims, answers, route lists, negative results) is in a cache that can be
deleted at any time.

```
CacheEntry {
  key:     hash(rule@version, subject, params),
  reads:   [(ReadKey, Fingerprint)],   // every read the rule made, recorded by the tracked view
  result:  Output { artifact, claims, losses } | Failed(reason),
  verified_at: Seq,
}
```

- Rules read only through a tracked view. An entry is valid when its rule version is current and every read
  still has its fingerprint; a read whose value is unchanged stops the invalidation there. There is no
  `mark_dirty`, and no code deletes an entry to refresh it.
- Extracted claims live in the entry of the extraction. The claims of a subject are its facts plus the claims
  of valid entries, so a claim of an older extractor version cannot be seen.
- Fetched documents and models are observations, not derivations: they are facts with their locator, time and
  hash. Deleting the cache never causes a download.

- Jobs are computed on all cores. A worker reads through its own handle and writes nothing; the entry is stored
  by one process, which compares its reads again first, so the order of the work cannot show in a result.
- Data of a source whose terms forbid keeping it is refused by the log, the cache and the download. If the terms
  change later, what is stored is no longer read and leaves through no exit. `zs purge --terms <id>` deletes its
  files and the cache. Its claims stay in the log unread: deleting them means replacing those log entries by
  tombstones that keep their number, rebuilding the projections and doing the same in every mirror.
- Language, revision and date of a datasheet are read from the recorded file by a rule of their own. Of several
  datasheets the newest in English is used, and no more are downloaded than it takes to have an English one.
#decision[Two stores][`facts` is the append-only log and is backed up, mirrored and merged. `cache` is
per-installation, has no history and is excluded from backups.]

== Identities are minted by content and only after confirmation <v2-identity>

- An id is `<kind>_<26 characters>`, the hash of the kind and the canonical key the identity was created with.
  Two installations that see the same part mint the same id, so shards merge without a mapping. A later key
  change does not change the id. Old ids (`part-000660`) stay as an alias and keep resolving.
- A row of an ordering table is a *mention*: a derived claim of the document, with the text, the anchor and
  the plausibility verdict. A mention is not an identity. It is promoted when a second independent root names
  the number, an offer exists or a reviewer confirms it.
- Search and `need` show mentions as such, with the document that names them.

== Extraction is measured on data it was not tuned on <v2-eval>

- Bulk labels come from KiCad and LibrePCB: symbols with a datasheet give pins, packages give pitch and
  terminal count. They are *silver* labels: disagreements are sampled and a wrong label is excluded with a
  reason. The 50 hand-checked entries stay the *gold* set.
- A stable hash of manufacturer and base part number assigns each document to `dev` (tuned on) or `held_out`.
  The tools print misses for `dev` only; for `held_out` they print numbers.
- `data/eval/thresholds.toml` holds the accepted numbers; the gate fails when one drops.
- Language, revision and date of a datasheet are facts of the document, results are reported per language, and
  the document choice prefers the newest revision in English.
- Heuristics are the first pass. An extractor that costs money or a GPU runs only on what they left open.

== The loop is the test <v2-loop>

`zs loop` runs sync, need-all and the reports on a home directory and writes `metrics.json`: answers per kind,
conflicts per property, agreement per package, accuracy, timings. `zs loop --baseline` compares with the
committed numbers and lists each part whose answer got worse. The gate runs it on recorded source answers, so
two runs differ only through the code; the live run is the same command without `--replay`.
Every run also asks for everything a second time, which must do no work, and once more without the cache, which
must give the same numbers and record no new fact.

== Storage at scale <v2-storage>

The log and the projections sit behind the store ports with one contract suite and two adapters: SQLite for an
installation, Postgres for the shared one. Opening a store does not replay the log. Reads return owned values.
Mirror shards are cut by manufacturer, with a manifest per shard, so a client fetches only what a design needs
and a changed part changes one shard.

- A shard is a function of its content: no local number, no time of writing. An unchanged one is byte-identical,
  and the hash of its manifest tells a reader that there is nothing to fetch. Packages, symbols and their files are
  in one shard `library` that goes with every other.
- `zs mirror pull` merges by key and id. Claims keep source, record and upstream, so a copy counts under the root it
  came from; of two statements of one source record the later one stands. A claim the origin withdraws is retracted
  here. Drawings are not taken over, the rules make them from the facts.
- Reviews name the installation they come from. Two reviewers who disagree are an open conflict; the value of the
  reviewer here is shown until somebody decides.
- The search index is part of the cache, one row per part, and follows the log and the cache by what they touched.

== The surface: the CAD model first, offers beside it <v2-surface>

Two references, both models for the product and neither a source: SnapMagic Search (SnapEDA) for the part page
and FindChips for the offers. SnapMagic forbids automated access (@trust, verified), FindChips is web only with
restrictive terms (@sources).

- The start page is a search field. A result row shows the part with thumbnails of symbol, footprint and 3D
  model, what is available, the quality mark and the best offer. Filters: has symbol, footprint or 3D model, in
  stock, manufacturer, package, licence.
- The part page opens with symbol, footprint and 3D model side by side and one download button that asks for the
  CAD tool. Below: the quality card, pins, specifications, offers, alternates, datasheet. Claims, lineage and
  licences stay one level deeper.
- The *quality card* lists what was checked and against what: pad geometry against the outline and the
  libraries, pin 1 and numbering, symbol pins against the pin table, body against footprint, and which values
  rest on one source or an assumption. It names failures; there is no overall score that hides them.
- A missing model is a button, not a dead end: it runs `need` and shows progress. If the answer is impossible,
  it says why and accepts a datasheet or a drawing.
- Offers compare every distributor: stock, minimum quantity, price breaks, the price at the entered quantity,
  the age of the offer. A distributor that does not answer is shown as such and never blocks the others.
- A pasted or uploaded parts list is matched line by line, shows which models are missing, downloads them as one
  library and is priced for a build quantity with shortages and alternates.
- What the references do not do: every value names its source, several independent models are compared, and the
  same data is served to agents over MCP.

Formats, in this order: KiCad, Eagle and Fusion (`.lbr`, XML), LibrePCB, EasyEDA, Altium. A format is offered
when its file opens in the tool or passes a published schema; until then it is marked experimental.

== Work packages

#table(
  columns: (auto, 1fr, 1fr),
  [Package], [Owns], [Done when],
  [V1 schema], [`zs-schema`, `zs-overlap`, the source mappings, the extractors' property ids],
    [NE555DR and AP2112K have no supply voltage conflict; every fixture field is mapped or free],
  [V2 outline], [`zs-identity` packages, `zs-gen`, the comparison by geometry],
    [Each library footprint resolves by its pads; no generator takes a name; agreement as before],
  [V3 core], [`zs-store`, `zs-derive`, ids, `zs-engine` on the new ports, migration],
    [Deleting the cache and asking again gives the same answers without network; `mark_dirty` is gone],
  [V4 mentions], [Discovery, promotion, search and review of mentions],
    [No identity rests on one datasheet table],
  [V5 evaluation], [`zs-eval`, silver set, split, thresholds, document facts],
    [Held-out numbers are committed and gated],
  [V6 loop], [`zs loop`, replay, `tools/gates.sh`], [The gate catches a seeded regression],
  [V7 storage], [SQLite and Postgres adapters, shards], [One contract suite passes on both],
  [V8 surface], [CAD formats, quality card, part page, search, distributor connections, offers, parts lists],
    [A searched part shows its three models and downloads into two CAD tools; offers of several distributors
    stand side by side; a parts list is priced],
)

== Measured (26 December 2026)

All eight packages are on `main`; the first store was migrated and stays readable as `zapsourcing-v1`.

#table(
  columns: (auto, 1fr),
  [Conflicts], [71 to 20 on the same recorded sources. The live store shows 33, because the ratings of discretes
    are now read and compared too],
  [Parts], [319 parts and 395 mentions; before, 719 "parts", of which most were rows of ordering tables. Every part
    with an offer or an import claim survived the migration],
  [Answers], [footprint 313 of 319, body 313 (31 as a box), pin table 199, symbol 234],
  [Extraction on held-out documents], [pins 28.9 to 48.7 %, whole pinouts 22.7 to 46.8 %, package 35.4 to 70.4 %, pitch
    35.8 to 70.4 %. The 98.7 % of the first chapter held only for the 50 documents the extractors were tuned on],
  [Uncertain pinouts], [Below the calibrated threshold a pinout is a proposal and no symbol is made from it. What stands
    is functionally right in 93.5 % on `dev`; on `held_out` only the label's word is known, 66.9 %],
  [Speed], [`zs show` 0.01 to 0.03 s, before 3 s and more. With a million parts: open and show under 4 ms, a filtered
    word search under 100 ms, on SQLite and Postgres],
  [Gate], [tests, clippy, the loop against its baseline, extraction thresholds and the web app in about 5 minutes],
)

#open[Open after the rebuild][A vision model for the quarter of the missing pinouts that exist only as pictures; live
runs with distributor keys; one import of the Eagle library in Altium Designer; pricing without holding the engine;
the ambient range of ESP32-C3FH4, read as -12 to 12 °C.]
