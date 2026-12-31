# The set `truth`: labels of real datasheets

The labels, the documents lists and the reports named here are data and not in Git ("Data" in `parts/README.md`). In Git are
the format, the guideline and the lists of categories, classes, quantities, roles and strata.

The plan is `docs/18-evaluation.typ`, the file format `FORMAT.md`, the rules for labellers `GUIDELINE.md`. Documents, page
images and cut-outs stay in `~/.cache/zapsourcing`; only labels, hashes and links are committed.

`cargo run -p zs-eval -- truth <command>`:

| Command | Does |
|---|---|
| `select --pilot`, `select --set <name>` | Draws the documents of a set and says why; checks each target against its page. `--stratum <name>` lists the first ones of a stratum. Exit 1 when a target is missing or a stratum short |
| `rights [--set <name>]` | Asks the documents' hosts for robots.txt and reservations and writes `rights.jsonl`. Exit 1 on a reservation |
| `pack <case>`, `pack --all <set>` | What a labeller gets, in `~/.cache/zapsourcing/truth/<case>/` |
| `crop <case> <page> <x0,y0,x1,y1> [--dpi]` | A cut-out in points from the top left |
| `cells <case> <id>:<columns>:<page>=<rows>,...` | Which 40 cells of long value tables to label |
| `validate <file> [--pdf]` | The machine checks. Errors are slips (exit 1), notes want a second look |
| `diff <a> <b> [--out]` | Every difference as an entry of `decisions.json`, cut-outs beside it, agreement per field |
| `merge <a> <b> <decisions> [--out]` | The final file, `data/truth/<set>/<case>.json`, with both labellers and every decision |

To decide, fill in `chosen` (`a`, `b`, `ambiguous`, `other` with the right cell in `value`, `none` to drop a row), `reason` and `by`.
`merge` refuses an open, unknown or outdated decision. When two rows were paired wrongly, add an entry for the whole row
(`"field": "ratings/drain_current.abs_max#1"`, `a` and `b` null) with `none` or `other`; it stands for the cells of that row.

`pack`, `crop` and `validate` find the synthetic cases (`syn-001`), those of the labeller check (`check-01`; `pack --all labeller-check`)
and the changed copies by themselves, once `zs-synth` has built them.

## Files

- `strata.toml`: sets, strata, quotas. The strata are guessed by script, partly from the library label; that only sorts
  candidates. `corrected.toml` holds what an eye saw instead, `rejected.toml` the documents passed over, with reasons.
- `pilot.toml`: targets, written by hand from each document's ordering information.
- `pilot/`: the ten final label files; `REPORT.md`, what the pilot found; `AUDIT.md`, the independent check of the labels; `METHODS.md`,
  how the methods do on them and who is right where they differ.
- `taxonomy.toml`: the 48 categories, what each asks and which classes it has. `classes.toml`: ratings asked per class of part.
- `quantities.toml`: mechanical quantities, facts in words, and the spellings of units. `nodes.toml`: traits and the roles of terminals.
- `seen.toml`: collected sheets that were opened before the sets were drawn; they never go into `test`.
- `COLLECTION.md`: the documents collected for `train`, `dev` and `test`: numbers, gaps, how good the guesses are, bias.
  `documents.jsonl` lists them, `makers.toml` the sites searched, `test-makers.toml` the makers only `test` may have,
  `open.jsonl` the `train` documents that may be opened, `strata-check.toml` what an eye saw in them.
- `rights.jsonl`: one record per document. No reservation found is not a licence.

## Resolution

Pages are rendered at 200 dpi (a letter page is 1700 x 2200 pixels), cut-outs at 400. In the ten pilot documents the line boxes
of the text layer have a median of 7 to 14 points, 95 % of the words are higher than 5.0 points and 99 % than 4.4. Seen on
the smallest ones at 110, 150 and 200 dpi: tables read well from 150 on; the hairline letters of old drawings (4.4 points,
Mini-Circuits) can be mistaken for each other even at 200, more so as a viewer scales the page down (to about 160 dpi in ours).
More pixels per page would be scaled away, so small letters need a cut-out, which the guideline demands.
