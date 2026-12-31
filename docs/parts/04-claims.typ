#import "lib.typ": *

= Values with evidence <claims>

== Claims

Every source asserts facts; nothing is overwritten.

```
Claim {
  subject:    EntityId,             // part, orderable, package, pin, terminal, ...
  property:   PropertyRef,          // typed by a Zap std definition, or attr("raw name")
  value:      Value,                // Zap value set, struct, reference, or raw string
  conditions: Conditions?,          // for specs: T_A, V_IN, ...
  source:     Source,               // connection, episode + anchor, derivation, person
  evidence:   stated | extracted | inferred | generated | measured,
  confidence: 0..1,
  valid:      TimeRange,            // valid time (date codes, PCN effectivity)
  recorded:   Timestamp,            // recorded time
  change_set: ChangeSetId,          // who, on behalf of whom, why
  licence:    TermsRef,             // terms record + version in force at ingestion
  visibility: public | tenant(id),
}
```

== Anchors

A claim from a document points at the exact place: content hash of the document revision plus an anchor
(page, table, row, figure, bounding box). This is the content-plus-anchor pointer of chapter 17 of the
ontology research: the fact stays traceable when the file at a URL changes. Every compiled footprint can be
followed back to a page of a datasheet revision and a rule version.

== Reducers and field ownership

Each property has a reducer that picks the value shown and used; search runs over all values.

#table(
  columns: (auto, 1fr),
  [Property], [Reducer],
  [Pinout], [manufacturer publish > verified extraction > reviewed import > distributor > community],
  [Package dimensions], [datasheet drawing > standard outline > distributor parametrics],
  [Market status], [manufacturer PCN/EOL > distributor lifecycle; latest valid time wins],
  [Price, stock], [not reduced globally; the tenant's view chooses per distributor (@supply)],
  [Free attributes], [latest per source; shown with the source],
)

*Field ownership* says which party is authoritative: the distributor owns price and stock, the manufacturer
owns lifecycle and pinout, ZapSourcing owns generated geometry, the tenant owns its notes, approvals and bans.
A claim from a non-owner never wins over the owner's, but stays visible.

== Conflicts

Two claims that disagree beyond the property's tolerance are a *conflict*. Conflicts are objects: listed,
assigned to the review queue, resolved by a decision that is itself a claim with a reason. A conflict on a
property a compiler check reads is reported in that check's result, so a design learns that its pinout is
disputed.

Redundant and copied claims, lineage, reliability per source and the conflict policy are in @overlap.

== Licence taint and visibility

A claim or artifact inherits the strongest restriction of its inputs. Geometry imported from a vendor download
is `user-import-only`; anything derived from it inherits that. A query can require `redistributable`, which
prunes such routes in the planner (@derivation). A tenant's confidential datasheet yields claims visible only to
that tenant. Taint and visibility propagate through derivations exactly like content hashes do (@trust).
Terms records, licence classes, propagation and enforcement are in @licences.

== Changes

All writes go through change sets with an author, an acting-for principal and a reason, recorded in one ordered
change sequence. Projections (current values, search index,
shards) are derived from the sequence and can be rebuilt from it.
