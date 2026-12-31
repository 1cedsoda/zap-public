#import "lib.typ": *

= Overlapping sources and aggregators <overlap>

Every fact about a part arrives several times: from the manufacturer, from four distributors, from two
aggregators that copied the distributors, from an extraction and from a library. Some agree, some are rounded,
some are stale, some are wrong, and some are about a different part than they claim. And for a long time part of
the world will reach us only through other platforms. This chapter is how the system lives with that.

== Kinds of overlap

#table(
  columns: (auto, 1fr, 1fr),
  [Kind], [Example], [Handling],
  [Redundant], [Four distributors state the same package], [One value, several witnesses],
  [Copied], [An aggregator repeats DigiKey's value], [One witness, not two (lineage)],
  [Less precise], [Distributor "-40 .. 85 °C" vs datasheet "-40 .. 85 °C at `V_IN` 2.5 .. 5.5 V"], [Refinement,
    not a conflict],
  [Different form], [`100nF`, `0.1µF`, `100 nF ±10%`], [Normalized before comparison],
  [Different conditions], [Two quiescent currents at different temperatures], [Two specs, not a conflict],
  [Stale], [Lifecycle "active" from a feed that lags a PCN], [Valid time and owner decide],
  [True conflict], [Pin 3 is `EN` in one source and `NC` in another], [Conflict object, review if it matters],
  [Wrong subject], [A source attached a sibling part's values to this MPN], [Identity issue: split, not a
    value fight (@identity)],
)

== Comparing values: narrowing, not equality

Values are Zap value sets, so comparison uses the same lattice as the compiler (zapdesigner
`docs/04-fields.typ`, "Specs are a type system that narrows"):

- *Agree:* equal after normalization (units, rounding to the property's precision, condition vocabulary).
- *Refine:* one value lies within the other under the same or stricter conditions. The narrower one is more
  informative; both stay as witnesses.
- *Compatible:* the intersection is not empty but neither contains the other. The reducer may use the
  intersection; a check reads the conservative side.
- *Conflict:* the intersection is empty, or discrete values differ.

Each property declares its comparison: tolerance, precision, which conditions must match, whether it is
discrete. Free attributes compare only after normalization and are never more than `compatible` or `conflict`.

== Lineage: independent witnesses

A claim records where its value came from, as far as the source tells us:

```
lineage: [ Witness { source: "nexar", upstream: "digikey", fetched_at, upstream_id? } ]
```

Corroboration counts *independent roots*. Three aggregators repeating one distributor are one witness. Where a
source does not reveal its upstream, the system infers it: identical values with identical rounding and
identical errors across sources point to a common root, and are counted once until shown otherwise.

#decision[Confidence counts roots, not rows][Confidence of a value is a function of the reliability of each
independent root, the evidence kind (stated by the owner, extracted, inferred), the age, and agreement between
roots. Volume of repetition adds nothing.]

== Reliability per source and property

Sources are not uniformly good: a distributor may be excellent on packaging and poor on pin counts. Reliability
is measured per source × property against a gold set: reviewed values, signed manufacturer data, the reference
parts (@reference), and fab results. The measurement is an activity statistic like the ones that drive the
integration ladder (@connections), and it feeds the reducers and the confidence model. A source whose
reliability drops (a feed that went bad) loses weight automatically and the drop is reported.

== Deduplication and storage

- A claim's fingerprint is its subject, property, normalized value and conditions. Identical fingerprints
  collapse into one value with a witness list; the raw rows stay in the change sequence for audit.
- Unchanged re-syncs add a witness timestamp, not a row.
- Only the reduced value, its witnesses and open conflicts are in the hot projection; the full history lives in
  the sequence and in columnar archives.

== Conflict policy

Per property, in order:

+ The *owner* wins for the fields it owns (manufacturer: pinout, lifecycle; distributor: price, stock).
+ Otherwise the *most specific* value from a reliable root (refinement beats vagueness).
+ Otherwise the *independent majority* weighted by reliability.
+ Otherwise *newest valid time*.
+ If the top candidates still conflict, a conflict object.

Severity follows what depends on the property. A conflict on a pinout, a package or an absolute maximum blocks
`verified` and is shown in the compiler's result for every design that uses the part; a conflict in a
description or a weight is listed and waits.

== Aggregators as upstreams

Aggregators are connections like any other (@connections), with three properties of their own: they repeat
others, they resolve identity themselves, and their terms often restrict storing what they return.

#table(
  columns: (auto, 1fr, 1fr),
  [Aggregator], [What it would give], [Use (terms unverified)],
  [Nexar / Octopart], [Identities and offers across distributors, parametrics, datasheet links], [Identity
    discovery and live supply with the tenant's key],
  [SiliconExpert, Accuris (formerly IHS), Z2Data], [Lifecycle, compliance, cross-references, risk scores],
    [Tenant connections for companies that already license them],
  [FindChips, TrustedParts], [Offers and stock], [Live supply],
  [SnapMagic, Ultra Librarian, SamacSys], [Symbols, footprints, 3D], [User imports or a written partner
    agreement (@trust)],
  [LCSC / JLC], [Catalog, stock, assembly library], [Seed and assembly availability],
)

#decision[Use, do not absorb][What an aggregator returns is cached under its terms, usually per tenant and with
a lifetime, and attributed. It may seed and corroborate; it never becomes the only root of a public fact or
the only route to an artifact class.]

#decision[Their identity resolution is an observation][An aggregator's statement "these MPNs are one part" or
"this is an alternate" enters as a match candidate or a relation claim with the aggregator as source, never as a
merge. Their mistakes stay theirs and stay reversible.]

*Two modes, chosen by the planner.* Query-through: the aggregator is asked live when a goal needs it (cost and
quota are part of the goal's budget). Import: a sync pulls what the terms allow into claims. Metered sources are
query-through by default and the planner prefers unmetered routes when they meet the goal.

*Scaffolding.* Early on, aggregators reach much of the world faster than primary sources. Every identity and fact
knows whether it rests only on aggregator witnesses; a coverage report lists them, and the work queue replaces
them by primary roots (manufacturer lists, datasheets, distributor APIs) in order of demand. A fact that rests
on one aggregator alone is marked so in every answer.

*Dependency risk.* An aggregator can raise prices, change terms or go away. Because every artifact class has a
route that does not need it, losing one turns some answers from `Ready` into `Pending` or `Degraded`, never into
data loss; what was cached under its terms is dropped when the terms say so.

== Feeding corrections back

When a source is wrong against a verified value, the system records an issue against that source with the
evidence. Where the source accepts reports (an action of its connection), the issue is sent through the outbox;
otherwise it is a list a person can forward. Reliability statistics make visible whether sources fix what they
were told.
