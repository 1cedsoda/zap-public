#import "lib.typ": *

= Identity <identity>

Identity is the only layer that aims to be complete. It answers *what exists*; whether we have anything about
it is the business of @claims and @derivation.

== Entities

#table(
  columns: (auto, 1fr, 1fr),
  [Entity], [Example], [Note],
  [`Organization`], [Texas Instruments], [Roles, aliases ("TI", "Burr-Brown"), acquisitions with a date],
  [`Series`], [Yageo RC, TPS6213x], [Often what one datasheet covers; may carry a part-number grammar],
  [`Part`], [TPS62130], [Electrically identical base part],
  [`Orderable`], [TPS62130RGTR], [Package, packaging, temperature grade, suffixes; fixes the package],
  [`Offer`], [A distributor SKU for the orderable], [Distributor specific; supply lives here (@supply)],
  [`Package`], [RGT (VQFN-16, 3 × 3 mm)], [Manufacturer package code, mapped to a standard outline],
  [`Document`], [Datasheet SLVSAG7, revision D], [Each revision is an identity],
  [`CompanyPart`], [`R-000123`], [Per tenant; approves orderables],
)

Every entity has a stable id (a ULID). An MPN is never a key, only an alias, because the same string occurs
at several manufacturers and because MPN normalization is itself uncertain.

== Extensional and intensional identities

#table(
  columns: (auto, 1fr, 1fr),
  [Kind], [What it is], [Example],
  [Extensional], [Enumerated: found in a catalog or a fab list, or named by two independent sources.], [TPS62130RGTR at
    DigiKey],
  [Intensional], [Generated: a series grammar defines which MPNs exist; one is decoded and validated when
    asked for, and becomes extensional once seen in a catalog.], [`RC0402FR-0710KL` from the Yageo RC
    grammar],
)

A series grammar is Zap source like `zap_parts::YAGEO_RC`: fields, their codes, which combinations exist, which
positions stay open (the Murata GRM thickness and packaging codes). Decoding
an MPN returns the part's fields as claims with the grammar as their source.

== Completeness

"Complete" is measured, not assumed. Coverage per manufacturer and category: series with a grammar, orderables
found per source, orderables seen in only one source, offers without a resolved orderable. Identity discovery
that is expensive (a number that appears only in a datasheet's ordering table) runs through the derivation
engine as an artifact whose output is mentions (@derivation). A mention becomes an identity once a second
independent source, an offer or a reviewer confirms it.

== Resolution

Two ways, both needed:

#table(
  columns: (auto, 1fr, 1fr),
  [Way], [When], [How],
  [Golden key], [A unique key exists: manufacturer plus normalized MPN, or a distributor SKU with a
    manufacturer MPN.], [Automatic. A crosswalk keeps every source key on the canonical id.],
  [Observations with a resolution link], [Uncertain: an alias of unclear manufacturer, a suffix of unclear
    meaning, a cross-reference from a third-party index.], [Each record stays an observation; a match
    candidate links them; an advisor (rules or a model) gives advice, a person or an authorized agent
    decides.],
)

#decision[A wrong merge is worse than a duplicate][A merged pair shares a pinout. Merges are recorded,
reversible, and never decided by a model alone. Merge redirects the losing id; split restores claims to their
original objects by source. Ids that disappear stay valid as redirects.]

== Normalization

- Manufacturer aliases and acquisitions are data with a validity time (a part made by "National" before the
  acquisition is a TI part today, with both names searchable).
- MPN normalization per manufacturer: case, separators, packaging suffixes (`-TR`, `/NOPB`, `R` vs `T` reels),
  lead-free and grade suffixes. Normalization rules are versioned; a rule change re-runs resolution and shows
  the merges and splits it causes before applying them.
- Distributor SKUs point at orderables, never at parts.
- Organizations are seeded from Wikidata and OpenCorporates and corrected by manufacturer sources (@sources).

== Discovery

New identities arrive from every group of @sources: catalogs and manufacturer lists (bulk), ordering tables
in datasheets (derivation), BOM uploads and searches that miss (demand). A miss is itself recorded: an MPN
someone asked for that resolves nowhere is a gap with a priority.

== Minimal facets

Search must work before anything is derived. Every part and orderable therefore carries a small eager set of
facets from cheap sources: category, package name, a few key parameters per category, market status, "has
offers". They are ordinary claims with a reducer (@claims), not a separate table of truth.
