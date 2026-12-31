#import "lib.typ": *

= Trust: licences, terms, tenants <trust>

== Licences and terms

#table(
  columns: (auto, 1fr, 1fr),
  [Source], [Terms], [Taint],
  [KiCad libraries], [CC-BY-SA 4.0 with a design exception *(verified)*], [`cc-by-sa`: designs free;
    redistributed library data keeps licence and attribution],
  [SnapMagic], [Automated access forbidden *(verified)*], [`user-import-only`],
  [Ultra Librarian, SamacSys, EasyEDA], [Assumed forbidden until checked (unverified)], [`user-import-only`],
  [Manufacturer models and datasheets], [Per manufacturer; often download for design use], [`per-source`,
    recorded with the document],
  [Distributor data], [Per API agreement (unverified)], [`user-import-only`, not stored, for DigiKey, Mouser and element14 (@distributor-terms); others `tenant-cache` unless the terms allow sharing],
  [Our generators and reviewed extractions], [Ours], [`redistributable`],
)

#decision[Taint propagates][An artifact carries the strongest restriction of its inputs. Published shards and
the public registry contain only `redistributable` and `cc-by-sa` (with attribution) content. A query states the
licence it can accept, and the planner prunes routes that would violate it (@derivation).]

#decision[No scraping where terms forbid it][Single-part imports from restricted sources happen in the user's
session, with files the user downloaded, into the user's scope. An official API is used only with a written
agreement.]

== Licence tracking <licences>

Every piece of source data carries the licence and terms it arrived under, and every output knows which
licences it rests on. This is not a field filled in afterwards; it is recorded at ingestion and propagated like a
content hash.

*Terms records.* Each connection points at a terms record, versioned:

```
Terms {
  id, source, version,
  document:    Hash + URL,          // the licence or terms text as fetched, kept
  fetched_at, effective_from,
  status:      verified | unverified,
  verified_by: Person?, verified_at,
  licence:     SPDX expression | "proprietary:<source>",
  grants:      [use_in_design, store, cache(ttl), redistribute, derive, display, commercial],
  obligations: [attribution(text), share_alike, keep_notice, delete_on_termination, tenant_only,
                no_bulk_export, field_of_use(..)],
  scope:       public | tenant | person,   // whose agreement this is
}
```

A tenant's own agreement with a distributor or aggregator is a terms record in the tenant's scope; the same
source can therefore be under different terms for different tenants.

*At ingestion.* Every claim, document and artifact gets a licence reference: the terms record and version in
force when it was fetched, plus the upstream terms where lineage reveals them (@overlap). A value with no known
terms is `unknown` and treated as the most restrictive class until someone verifies it.

*Propagation.* A derivation's licence is the combination of its inputs' licences: grants intersect,
obligations unite. A footprint generated from a datasheet's dimensions plus our generator carries the
datasheet's terms for the facts it used and ours for the code; a footprint converted from a vendor file carries
the vendor's. Combinations that cannot be satisfied together (share-alike with no-redistribution) make the
artifact usable only in the scope that holds both.

#table(
  columns: (auto, 1fr),
  [Class (derived from grants)], [May be used for],
  [`redistributable`], [Public registry, shards, any tenant],
  [`attribution`], [As above, with the attribution carried into shards and design outputs],
  [`share_alike`], [As above; redistributed copies keep the licence (KiCad libraries)],
  [`tenant_cache`], [The tenant whose agreement it is, with a lifetime],
  [`user_import_only`], [The importing user's scope; never derived into anything shared],
  [`unknown`], [Like `user_import_only` until verified],
)

*Enforcement points.* The licence is checked where data leaves a scope: publishing to the registry, building
shards, answering an API or MCP request, exporting, and handing results to another tenant. A query states what
it can accept and the planner prunes routes that cannot meet it (@derivation). The check is the same function at
every point.

*Attribution out.* Every shard, package and design export carries a generated notices file listing the
licences and attributions of everything in it, so a ZapDesigner build can ship the notices for the library data
it used.

*Terms change.* A new version of a terms record re-evaluates everything under it: what may no longer be stored
is purged or narrowed in scope, what may no longer be redistributed is withdrawn from shards in the next
release, and the change is a change set with the old and new terms. A terminated tenant agreement deletes
what `delete_on_termination` covers.

*Audit.* For any artifact or published shard the system answers which terms records it rests on, in which
versions, and who verified them. Unverified terms are listed.

#decision[Licence is part of identity of an artifact][Two artifacts with equal content but different licences
are different artifacts, because they may be used differently. The memo key includes the licence of the
inputs.]

== Facts extracted from documents

Facts (a pin is VIN, a package is 3 × 3 mm) are not copyrightable in most jurisdictions, but drawings and text
are. We store extracted facts and our own generated geometry; the document itself stays where its terms allow
(tenant scope or a link). Unverified legally: no shard with extracted data is public before counsel has answered.

== Tenants

- Scopes: public, tenant, person. A connection's scope is the widest audience of its data.
- Confidential documents and NDA parts produce claims and artifacts visible only in their scope; a public
  artifact never depends on a private input.
- Company parts, approvals and bans are tenant data that flows to the tenant's designs as a package update
  (zapdesigner `docs/05-parts.typ`, "The BOM is an output with a history").

== Review and signatures

- Every change is a change set with an author and a reason; reviews are claims.
- Manufacturer publishing is signed; a signed claim outranks every other source for the fields the
  manufacturer owns.
- Merges, splits, and pinout changes on parts used in locks require review.
