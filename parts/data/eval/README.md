# Evaluation of the datasheet extractors

The label sets, documents lists and results named here are data and not in Git ("Data" in `parts/README.md`). The settings
are: `thresholds.toml`, `methods.toml`, `manufacturers.toml`, `prompts/`.

`cargo run --release -p zs-eval -- <command>` (a debug build takes about ten times as long):

| Command | Does | Exit |
|---|---|---|
| `fetch` | Brings the documents of `documents.jsonl` into the cache: from the live store's blobs (read only), else from their URL. `--verify` asks the gold URLs again and reports what they serve now | 1 when a document is missing |
| `check` | Compares with `thresholds.toml` | 0 met, 1 dropped, 3 documents missing, nothing measured |
| `run` | Prints the results, `--json` for programs, `--write` rewrites `RESULTS.md` | 0, 3 |
| `misses` | What is wrong in gold and dev; `--sample N` draws unjudged silver misses in hash order | 0, 3 |
| `dump <part>` | What the extractors see and say for one gold or dev document | 0 |
| `collect` | Downloads more datasheets for the silver set, then does `label` | 0 |
| `label` | Rebuilds `documents.jsonl` and `silver.jsonl` from the library checkouts, no download | 0 |

PDFs are cached in `~/.cache/zapsourcing/datasheets/<sha256>.pdf`, their page text, OCR and document facts in
`~/.cache/zapsourcing/eval` by hash and version (`ZS_EVAL_CACHE` moves both). They are the manufacturers'
and are never committed, nor is their text.

`truth ...` is the hand-made set of real datasheets: `data/truth/README.md`.

## Methods side by side

Readers that could fill B and C, with licence and size: `READERS.md`.

`zs-eval method` runs the contestants of `docs/18-evaluation.typ` on a set of `data/truth`:

| Command | Does |
|---|---|
| `method list` | Methods and models of `methods.toml` |
| `method run <methods> --set <set> [--case ..] [--model <model>] --dry-run` | The plan: calls and tokens, no call |
| `method run <methods> --set <set> --max-calls N --max-tokens IN/OUT` | Prints the plan, starts only if it fits the limits, then reports |
| `method rescore <methods> --set <set>` | Scores the kept answers again, no call. `--prompts 1` takes the answers to the first round of prompts |
| `method rules <methods> --set <set>` | The rules the kept answers fail: what `G` sends back, no call |

- **Answers** are kept in `~/.cache/zapsourcing/runs/<method>@<model>/<case>/<hash of the request>.json`, with the model as it
  answered, usage, time and the raw response; `answer.json` beside them is what the method made of it, `ledger.jsonl` has a line
  for every request that left. A prompt, setting or page image that changes makes another request.
- **Key**: read at run time by the process, from the line of whoever runs it or from `ZS_MODEL_KEY`. It is in no request
  that is hashed or kept, and is cut out of whatever a server sends back.
- **Limits**: four calls at once over all runs on this machine; a call reserves its estimate and its whole output limit before it
  starts; three HTTP 429 in a row end the run.
- **Rights**: a document is sent only with a record in `data/truth/rights.jsonl` that holds no reservation. What is listed in the
  manifest of `synthetic` is ours; a changed copy goes by the record of the datasheet it was made from.

How it is scored:

- A section (`pins`, `dimensions`, `land_pattern`, `ratings`, `ordering`, and since guideline 3 `table`, `codes`, `contacts`, `mechanical`) is delivered when the method claims to give all of it, else
  abstained from. A document is delivered in a scope of `methods.toml` when all sections of the scope are, and right when nothing
  in them is wrong, missing or too much.
- A section that the category of the part does not ask (`asks` in `data/truth/taxonomy.toml`) is left out of the scope and is no abstention. So is one that the prompt of a kept answer did not know yet: before round 5 none asked for the last four.
- Of the value tables the method is asked the same 40 cells that the label's seed draws, named by row and column. Numbers decide there, in
  codes and in mechanical facts; what the sheet says in words is counted apart (`table.words`, `codes.words`, `mechanical.words`), as are `roles`,
  `pins.group`, `pins.use` and `pins.alternates`.
- Of a changed copy (`partial:` in its remarks) only the section it labels is scored; it counts in no scope that has others.
- Main number: documents completely right, from the confidence on at which at most 2 % of the delivered ones are wrong. The threshold is
  chosen on the same documents; take it from another set before believing it.
- `pins` compares names by the guideline's equalities, `pins.strict` by character, `pins.without_overbars` as if none were
  printed. Each reading of an ambiguous label is right; an unreadable one counts neither for nor against a method.
- `dimensions` is right within what is printed: numbers both give are equal (0.006 mm for inch rounding), a single number may lie
  between the limits. `.exact` wants the same minimum, nominal and maximum. `.other` is counted but decides nothing.
- `ratings` needs the limits, and the conditions that hold a number or a pin, whatever they are called; this decides about the
  section. `ratings.limits` is the limits alone. Conditions in words decide nothing: `ratings.words` counts them among the rows
  with right limits where label or answer has some, `ratings.with_words` is limits, numbers and words together.
- `found.*`: pages with the facts that the extractor got; `named.*`: pages the answer lists, right ones of all it lists.
- `anchor.*`: of the right answers, those that point to the label's page and box.

## Files

- `documents.jsonl`: URL, hash, manufacturer, language, revision and date of each document, and the part whose
  labels it is measured against. Language, revision and date are read by `zs_extract::facts`, not by hand.
- `silver.jsonl`: the labels, derived from the KiCad libraries (CC BY-SA 4.0 with the KiCad exception) and the
  LibrePCB base library (CC0).
- `manufacturers.toml`: which datasheet host belongs to whom. Distributors and archives are left out.
- `judgements.toml`: disagreements in dev judged against the PDF. `label_wrong` and `label_not_of_document` take
  the label out; `spelling` and `extractor_wrong` leave it in. `sampled` ones were drawn at random and give the
  estimate of wrong labels.
- `thresholds.toml`: the accepted numbers. `downloads.json`: what became of the URLs in the last `collect`.

## Sets

- **gold**: the 50 hand-checked parts in `data/gold`. The extractors were tuned on them.
- **dev** and **held_out**: silver labels. SHA-256 of `<manufacturer>|<base part number>` modulo 100 below 30 is
  held out. A silver part with the base number of a gold part is dev whatever its hash. One document per base
  part number and one part per document, so a family with fifty symbols counts once.
- Nothing prints a held-out miss, and `dump` refuses held-out parts. Judgements on held-out parts are an error.

A document is usable when it is a PDF of at most 1,000 pages that names the base part number (in its file name
when it is a scan without text). That drops generic symbols whose datasheet is another part's.

## Labels

- Pins: the symbol's numbers and names, through `extends`, with hidden and stacked pins (`[1,3-5]`); De Morgan
  drawings and pins without a name (`~`) are left out, and so is the exposed pad, which datasheets number
  differently. A symbol with a number its footprint lacks has no labels.
- Package: the footprint's name, dropped when its count is not that of the pads. Pitch: from the pads, dropped
  when it contradicts the name. A footprint drawn for one part (`Converter_DCDC_TRACO_TMR`) names no package
  and has neither. Diodes and bridges have no pin labels: their numbers are KiCad's convention.

- Values: JLCPCB's attributes of the loop's parts (`~/.cache/zapsourcing/replay/poc`, read only), mapped by the
  tables of `zs-schema`, against the datasheet JLCPCB links, one part per document and base number. They are
  supplier data: neither the labels nor the URLs are in this repository, only counts and the judgements, which
  quote the datasheet. Without the recorded answers `check` measures the rest and exits 3.

## What the value labels are worth

- They do not come from our extractors, but they are second hand: somebody typed them from this datasheet, from
  another maker's or from the family. The sample and the comparison with gold in `RESULTS.md` say how often they
  are wrong. For an operating temperature the distributor often writes the storage or junction range.
- They have no basis. That `Operating Temperature` is `ambient_temperature.recommended` is our mapping, so an
  extractor that read the same numbers as a maximum rating or of the junction is counted neither right nor wrong.
- A supply label is mostly one number, the upper end; the lower end is not checked. An op-amp's output current is
  a short-circuit current and left out. Limits such as `supply_voltage.abs_max` and storage temperatures have no
  distributor field: only gold labels them.
- `held_out` is too small to show anything but a collapse (a few dozen labels of readable properties), because
  most of these parts are siblings of gold parts and so dev. It is also not sealed as the silver set is: `zs loop`
  prints conflicts of exactly these parts.
- The parts were chosen for the proof of concept: many clones of a few LDOs, op-amps and small discretes.
## Comparison

- `pins`: a pin counts when label and extraction share one function. Overbars (`~{X}`, `X#`, `/X`, `nX`, `X_N`), case,
  spaces and separators do not matter, `PB6/XTAL1` counts through either function or a KiCad alternate, and
  KiCad's `+` and `-` are the op-amp inputs of any channel. `pins_strict` is the rule of the gold set.
  A terminal the datasheet spells out is the symbol's abbreviation: Gate, Drain, Source, Base, Collector, Emitter,
  Anode, Cathode (K, and C in a part that has an A), Ground, Input, Output, and `RF IN` for `IN`. `COMMON` and
  different supply names (VDD, VCC, V+) stay different.
- `pinouts`: parts whose labelled pins are all right.
- `package`: the extracted name can mean the outline the footprint's name resolves to. A label whose name leaves
  the outline open or is not in `data/packages/outlines.toml` is compared by what it states (word, count, exposed
  pad, body, pitch), never by an assumed default. In gold: the same canonical name.
- `package_family`: only word and terminal count; QFN, DFN and SON are one family, and the count of tabbed
  packages (SOT-223, TO-252) is not compared. `terminals`: only the count.
- `pitch`: within 0.01 mm.

- `<metric>.answered`: how often there is an answer at all; `<metric>.precision`: how often an answer is right.
  For `pins` the unit is the labelled pin, for `pinouts` the part: a pin table counts as right when every labelled
  pin is. For values the surest answer counts, not any that fits.
- `class:<metric>` and `manufacturer:<metric>`: the mean of the percentages of the classes of part (gull-wing IC,
  no-lead IC, BGA, other leaded IC, discrete, module or connector) and of the manufacturers with at least three
  documents. Discretes are told by the library, the rest by the package.

The runs differ in what the extractors are told: the part number (`mpn`), also the pin count (`count`), also the
package (`package`, as the engine does). A symbol name is often not an orderable number, so in `mpn` and `count`
a datasheet with several packages can be read correctly and still miss the label's package.

## What each change to the extractors gained

`dev`, run `count`: labelled pins of 7,430, pinouts of 571, package of 425, pitch of 362. Every rule was tuned on
`dev` only; `held_out` was read three times (before, after the change of the ruler, at the end). Each rule has to follow
from how a sheet is laid out: none names a part or a maker's document. The pin naming rule of the comparison is a
change of the ruler, not of the extractors, and is therefore in the first row.

| Step (2026-12-26) | pins | pinouts | package | pitch |
|---|---|---|---|---|
| Before, with the present ruler | 2820 | 138 | 191 | 168 |
| Pin lists without a table header (`1 = OUT, 2 = GND`, `Drain` over `Pin 5-8`), multiplexing tables (`80 LQFP`, `ALT0`), package names, the pitch from the drawing's `e` or `14X 1.27` | 4157 | 218 | 233 | 248 |
| Columns under upright heads, running text inside a table, prose in the name column | 4393 | 228 | 233 | 248 |
| Transistor leads in perspective, `Pin / Function` boxes of modules, the family member's own table | 4621 | 267 | 233 | 248 |
| Dual-row drawings proved by their grid, tables in two halves | 4852 | 277 | 233 | 248 |
| The part's own package column (ordering row, legend of the codes, count), ball maps, footnotes end a table | 5063 | 285 | 233 | 248 |
| Package words of `data/packages`, a table completed from an agreeing drawing | 5424 | 295 | 300 | 264 |
| The row that names the part decides on the package; spellings of TI, Infineon, Diodes; no assumed pitch | 5434 | 297 | 322 | 262 |
| Body width, pin tables split by a group's title, code legend for the package | 5565 | 302 | 333 | 262 |
| Group titles, index letters, pads without a number, the list beside the wanted package, a column with too many leads is another package's | 5581 | 309 | 333 | 262 |
| `SO6L`, `TO247-3`; a name with an outline goes before a bare word | 5581 | 309 | 338 | 264 |
| Halves beside running text, `Pin Symbol` as one column | 5620 | 310 | 338 | 264 |

An ambiguous package name yields no pitch: that costs 12 pitches in dev that had been right by the family's usual one.

### What is left in dev

261 of 571 pinouts are not completely right (`count`): 116 without an answer, 145 with at least one pin that
differs from the label. Whether a page holds the label's numbers and names as text was measured (each name within a
line or two of its number); the split of the wrong ones is by reading the list of misses.

- 65 (25 %): the text has fewer than two in five of the labelled pins beside their numbers. The pins are in a picture
  (MOSFET outlines without numbers, DirectFET, displays, photodiodes, transformers, converters); two are scans. Only
  a reader of images gets further.
- 51 (20 %): no answer although some (23) or most (28) of the pins are in the text, each in a layout of its own: names set
  in a schematic, a mirrored drawing, a table without a header.
- About 90 (a third): the answer is what the sheet says and the label has another word (`IN` for `+Vin`, `G` for `GND2`,
  `DS` for `Source`, `VCC` for `VDD`). No extractor can win these; they bound `pinouts` at about 84 %.
- About 55 (a fifth): really wrong or incomplete: a table of another variant, names over several lines
  (MSP430 signal tables), a package that the part number alone leaves open.

## Functionally the same pin

The comparison above accepts spellings and nothing else, so an answer that has the sheet's word where the library has
another (`+Vin` for `IN`, `GND1` for `G`) counts as wrong. Of the 143 pinouts in dev (`count`) that differ from their
label:

- A random 38 of them were compared with the page of the PDF on 2026-12-26: 29 name every pin as the sheet does (76 %,
  95 % interval 61 to 87 %). With the 312 that agree, 92.6 % of the 455 pinouts are functionally right (88 to 96 %).
- All 143 were compared with the text of the sheet: 91 are right, which gives 88.6 %. `functional.toml` lists them with
  the names; an unlisted difference is wrong. The confidence is fitted on this reading, the stricter of the two.

The judge knew label and answer, and agreeing answers were taken as right without looking.
`held_out` has no such reading, since nobody may look at it.

## Confidence and the threshold

A pin table, package or pitch carries a confidence made of facts that can be checked: is the numbering complete, is the
pin count known, do table and drawing agree, does another reading differ, does the table go on past the count, are
there several number columns or packages, do the names look like pins. The weights are in
`data/extract/confidence.toml`, the curve in `CALIBRATION.md`; `zs-eval calibrate --write` fits both. Every probability
used for the curve and the threshold comes from a model that did not see the part's manufacturer.

A pin table below the threshold is a proposal: `extract.datasheet` states it as `pin_table.proposal`, it waits in the
review queue, and nothing is generated from it. A linked library symbol that names every pin alike, or a person,
confirms it. The dev set cannot measure the symbol's part, because its labels are such symbols.

No threshold makes 90 % of the packages right in the run without a pin count, so packages below 0.8 go to review as
other values do. A pitch is right in 91 to 95 % of the cases at any confidence.

## Ratings of discretes

`discretes.rs` reads transistors, rectifiers, switching and Zener diodes. A value whose definition asks for a condition is
left out when the sheet's row does not give it. In dev 241 of 255 answers agree with the distributor. Read on the
sheets' rows, the others are mostly the same rating under another condition (on-resistance at another gate voltage or the
typical value, power on another board). Not read: TVS and ESD diodes (stand-off, clamping, pulse), LEDs, passives.
