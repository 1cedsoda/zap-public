#import "lib.typ": *

= Evaluating extraction: OCR, models and heuristics side by side <evaluation>

The question: which combination of reader, extractor and checker turns a datasheet into data a board can rest on,
at which price. The present sets cannot answer it. `gold` was tuned on, and the silver labels say what KiCad calls a
pin, not what the datasheet says: about a third of the remaining misses in `dev` are only another word.

== What a perfect label means

#decision[A label states what this document says about this orderable part][Not what is true of the part, and not what a
library calls it. Every label carries the page, the box and the text it was read from, and `not stated` is a label of
its own. Without that, neither a label nor an answer can be judged.]

No labelled set of real documents is provably free of errors. Two sets together come as close as possible:

#table(
  columns: (auto, 1fr, 1fr),
  [Set], [What it is], [How perfect],
  [`synthetic`], [Datasheets we typeset ourselves from known data, in the layouts of real ones, and copies of real
    pages in which two pins, a pitch or a limit were changed. 200 documents, also as scans with noise and skew],
    [Exact by construction. Changed copies also show whether a model reads the page or remembers the part],
  [`truth`], [200 real datasheets: 60 `dev`, 140 `test`], [Labelled twice, decided by a person, error bounded by an
    audit],
)

== The real set

Drawn at random within strata from the 945 cached documents and, where a stratum is too thin, from new ones: `test` only
from documents no extractor was ever tuned on, at most five per manufacturer in all.

#table(
  columns: (auto, 1fr),
  [Stratum], [Classes, each with at least 20 documents],
  [Part], [gull-wing IC, no-lead IC, ball grid or more than 64 pins, transistor or diode, module or connector, passive
    family],
  [Where the pins are], [table, drawing with text, picture only, scan],
  [Difficulty], [one package or several; one part or a family; English or Chinese (only 2 Chinese documents are in the
    cache, so these have to be added)],
)

Labelled per document: orderable part and package; every pin with number, name as printed, function and type; package
drawing with each dimension as minimum, nominal, maximum and its letter; the recommended land pattern; ratings with
basis and conditions; ordering rows; and which pages hold them.

With 140 test documents a score near 50 % is known to about 8 points either way. Two methods are therefore compared
on the same documents, pair by pair, which separates much smaller differences.

== How the labels are made

  + *Two blind passes.* Two labellers of different model families work from the page image alone and do not see each other,
    our extraction, KiCad or a distributor.
+ *Machine checks.* Pin numbers complete and unique, count equal to the package, dimensions consistent (pitch times
  gaps against span), the quoted text present at the quoted box.
  + *Decision.* A third agent decides every difference against an enlarged cut-out of the page and writes the reason. What
    stays open is marked `ambiguous`; every defensible reading then counts as right.
  + *Audit.* A fresh agent checks a random sample of 300 labelled facts from `test` against the page. No error in 300 bounds
    the error rate at 1 % with 95 % confidence, provided the auditor sees the errors. One error sends its class back.
+ *Freeze.* Version and hash. A later correction makes a new version, and every method is scored again.

Labelling happens in our own review page: datasheet on the left, table on the right, a click on a word fills the cell
and the anchor. That tool is the review tool of @verification, so it is built once.

== Contestants

A method is a reader, an extractor and a checker. Each part is exchangeable behind the existing `Extractor` interface.

#table(
  columns: (auto, 1fr),
  [Reader], [PDF text; Tesseract; Tesseract on cut-outs with lines removed (today); one or two open document models
    (PaddleOCR-VL and the best of the current small ones on our pages); one commercial document service; none, the page
    image goes straight to the model],
  [Extractor], [heuristics (today); language model on text; vision model on images; both],
  [Checker], [none; rules (count, geometry, numbering); second independent model; rules and library agreement],
)

Not every combination, but these, because each answers one question:

#table(
  columns: (auto, 1fr, 1fr),
  [Method], [Pipeline], [Question],
  [A], [heuristics on PDF text and OCR], [Where we stand],
  [B1 to B4], [heuristics, reader exchanged], [Is OCR the limit?],
  [C], [heuristics on the labelled text], [What would a perfect reader give? The upper bound of B],
  [D], [text of the best reader to a language model], [Is the layout logic the limit?],
  [E], [page images to a vision model], [Is a separate OCR needed at all?],
  [F], [A, and E only where A abstains], [The cheapest gain],
  [G], [E, checked by rules, asked again with the failed check], [Do checks repair a model?],
  [H], [A and E independently; equal answers stand, others go to review], [How much needs no person?],
  [I], [model finds page and column, heuristics read it], [Exact text with a model's overview],
  [Z], [model without the document], [What it knows by heart; no method, a control],
)

Public benchmarks of document parsing do not answer this: they score text and tables of general pages, not whether pin 5
of the right package variant is right. They only help to choose readers.

== Scores

- *Main number:* the share of documents delivered completely right while at most 2 % of what is delivered is wrong. It
  rewards abstaining and punishes confident errors.
- Per stage: right page found; words right in the regions that matter; pins, pinouts, package, each dimension within its
  printed tolerance, ratings with basis and conditions; anchors that point to the text.
- Coverage against precision as a curve; calibration; cost and time per document; spread over three runs.
- Per stratum, never only the mean.

== Rules of the game

- Prompts and rules are developed on `synthetic` and `dev`. `test` runs once per frozen method, printed as numbers only.
- Model name, version, prompt and settings are part of the method. Raw answers are kept, so a score can be recomputed
  without paying again.
- A pilot of 10 `dev` documents measures the real price per document before the budget is set. A hard spending limit is
  in the runner, not in a habit.
- Documents go only to providers whose terms exclude training on them, and only with a record of its rights (@licences).

  #decision[Agents label, not people][Its price: errors that all models share stay
  invisible, and methods from a labeller's family may be favoured. Therefore exact `synthetic` labels stay the yardstick
  for the labellers themselves: the same process labels 20 synthetic documents, and its measured error rate is reported
  with every result. Scores of a labeller's own family are marked. A person looks only at what stays `ambiguous`.]
#risk[Labelling is the expensive part][Large packages have hundreds of pins. Tables with more than 100 pins are labelled
completely only for 15 documents; for the others 40 random pins are labelled and the count is checked.]

== Work packages

#table(
  columns: (auto, 1fr, 1fr),
  [Package], [Content], [Done when],
  [E1], [Label format, label page, machine checks], [One document labelled from the image to the frozen file],
  [E2], [`synthetic`: generator, layouts, changed copies, noise], [200 documents; labels follow from the data],
  [E3], [Selection of the 200 real documents], [Strata filled; list with hashes; `test` disjoint from all tuning],
  [E4], [Pilot: 10 documents through the whole process], [Agreement, effort and price per document measured; the
    guideline is corrected],
  [E5], [Labels for `dev`, then `test`; audit; freeze], [Audit passed, version 1],
  [E6], [Runner with adapters, budget, cache of raw answers], [A and C reproduce; one paid method on the pilot],
  [E7], [All methods on `dev`, choice, one run on `test`], [Report with the main number per method and stratum],
  [E8], [Winner behind the engine's tiers, threshold calibrated on `dev`], [The gate holds the new numbers],
)

== The pilot, measured (28 December 2026)

Ten real datasheets from `dev`, labelled blind by two model families, decided by a third agent, audited by the other family;
20 synthetic sheets as a test of the labellers. Reports: `data/truth/pilot/REPORT.md`, `AUDIT.md`, `METHODS.md`.

#table(
  columns: (auto, 1fr),
  [Labellers], [94.5 % agreement at first; of 76 differences 63 were unclear rules and 1 a misreading. Against exact answers both
    families read 705 of 705 pin names and no number wrong. The audit found no wrong value in 296 facts, 5 clipped evidence
    boxes and 2 omissions],
  [Whole pinouts, real], [Heuristics (A) 3 of 10, text to a model (D) 8 of 10, page images to a model (E) 10 of 10, with both
    models],
  [Whole documents, real], [A 0, D 1 to 2, E 7 to 8 of 10. A model without the document (Z) gets 0 to 1 pinouts, so E reads],
  [Hard synthetic sheets, E], [1234 of 1234 pins (Claude), 1230 (GPT: two lost overbars, two `l` read as `I`)],
  [Cost of E], [25,000 to 39,000 input and 2,600 to 4,200 output tokens and about one minute per document],
)

#risk[Why these numbers are too good][The prompt's rules were written after looking at these ten sheets, ten documents prove little
(10 of 10 still allows 28 % failures), and labels, rules and judgements come from the model families that were tested. The
unseen `test` set decides.]

What follows for the methods:

- Images beat text. Two of ten pinouts exist only as pictures, and scans have no text at all; today's extractor finds nothing there.
- Agreement of A and E is of little use, because A abstains or fails too often. Two model families reading independently are the
  better second opinion: their errors differed.
- Rules repaired nothing: the errors that remain are consistent in themselves. Some come from pages never opened, so the page
  choice needs a second round when an asked value is missing.
- A model's own confidence does not separate right from wrong.

== A larger and more varied training set <training-set>

The 945 cached documents are no basis: five makers supply 60 % of them, passives and
connectors are nearly absent, 12 parts have more than 100 pins, two sheets are Chinese and both come from a paused source.

#table(
  columns: (auto, auto, 1fr, 1fr),
  [Set], [Size], [Labels], [Use],
  [`train`], [2,400 real], [Two model families read independently; what both say and the checks accept is a label, the rest is
    masked. A random sample is audited, its error rate stands beside the set], [Rules, prompts, thresholds, models],
  [`train-synthetic`], [3,000], [Exact], [As above; rare layouts and scans],
  [`dev`], [60 real], [Two labellers, decision, audit], [Choosing between methods],
  [`test`], [240 real], [As `dev`], [One run per frozen method],
)

- *Variety is a quota, not a hope.* At most 25 documents per maker in `train`, at least 150 makers; at least 150 each of passives,
  connectors and electromechanical parts, more than 100 pins, and languages other than English (Chinese, Japanese, German); at
  least 100 scans or sheets before 2000. The report names every quota that was missed.
- *Disjoint.* Split by maker and base part number as before; copies of a sheet under another name count as the same. 30 makers occur
  only in `test`, so that it shows what happens with a house style nobody has seen.
- *Masked, not guessed.* Where the two readings differ, the fact is unknown to training and to scoring. The share of masked facts per
  stratum is reported: agreement picks the easy facts, and that bias must be visible.
- *Origin per label:* `synthetic`, `kicad` (share-alike), `consensus` (which models), `hand`. Rules and prompts may use all of them.
  Training the weights of a model on `consensus` labels needs a look at the terms of the model providers first, and on documents an
  answer to what may be done with facts read from them.
- *`train-synthetic` is built* (28 December 2026, `data/truth/train-synthetic/README.md`): 12 house styles, the 48 categories of
  @taxonomy with at least 50 sheets each, five languages, a fifth worn. 144 more sheets in two further styles, `synthetic-unseen`, are kept
  out of training. The labels are too large for Git: it holds seed and hashes, `zs-synth train` makes them again.
- *Order:* documents first, without any model. Then 200 `train` documents are labelled and audited; their error rate and price decide
  about the rest.

=== From resistor to spacer <taxonomy>

"Passive" or "IC" is too coarse to steer variety. `data/truth/taxonomy.toml` names 48 categories in nine groups, from chip
resistors over memories, microcontrollers and FPGAs to connectors, fasteners and heatsinks, each with a least number of
documents in `train` and `test`. Results are reported per category, and the main figure is their mean, so that a frequent category
does not hide a weak one.

- *What is asked depends on the category.* A resistor series has no pinout but a table of sizes, values and codes; a spacer has
  thread, length and material. Each category lists its questions, and a question that does not apply is not an abstention.
- *Value tables* are a label of their own: rows by variant, columns with quantity and unit. For long tables 40 cells are drawn by a
  printed seed.
- *Mechanical facts:* mounting holes and cut-outs with position and tolerance, thread, material, finish, forces and torque, mating
  part.
- Within a category at most a fifth of the documents come from one maker.
