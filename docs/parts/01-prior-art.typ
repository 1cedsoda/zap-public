#import "lib.typ": *

= Prior art <prior>

The terms of use below are of 16 December 2026. Only two facts
were checked against the source: the KiCad library licence and SnapMagic's ban on automated access. All
other statements are *unverified*.

== Who has which data

#table(
  columns: (auto, 1fr, 1fr, 1fr),
  [Source], [Has], [Access], [What it means for us],
  [Octopart / Nexar], [The broadest index of parts and offers across distributors; parametrics, datasheet
    links, some CAD links.], [GraphQL API, metered by matched parts; useful tiers paid (unverified).], [A
    supply and identity connection with the user's key, never the backbone of a compiler that resolves on
    every build.],
  [DigiKey, Mouser, Farnell, TME, Arrow, RS], [Their own catalog with parametrics, offers, stock, lifecycle,
    datasheet and media links.], [Official APIs with quotas (unverified numbers).], [The main identity seed and
    the live supply; keys per tenant.],
  [LCSC / JLCPCB], [Catalog, stock, assembly library (basic and extended parts), EasyEDA models.], [Parts
    lists for download; no official component API (unverified).], [Seed for identities and assembly
    availability; EasyEDA geometry only as user-initiated import.],
  [SnapMagic (SnapEDA)], [Millions of symbols, footprints, 3D models.], [Partner API on request; terms forbid
    automated access *(verified)*.], [Single-part imports by the user, or a written agreement.],
  [Ultra Librarian, SamacSys / Component Search Engine], [Manufacturer-commissioned models.], [Web download;
    automated access assumed forbidden (unverified).], [Same as SnapMagic; manufacturer publishing (@connections)
    is the better route to the same data.],
  [KiCad official libraries], [Curated symbols, footprints, 3D, plus generator scripts.], [Git; CC-BY-SA 4.0
    with a design exception *(verified)*.], [Mass import as seed and as a test oracle for our generators;
    licence and attribution carried as taint.],
  [Manufacturers], [Datasheets, models (SPICE, IBIS, STEP), product lists, PCNs.], [Websites, some feeds and
    APIs; mostly without an API.], [The authoritative source; documents become episodes (@datasheets).],
)

== Systems we learn from

The full list of sources with access, coverage and role is in @sources.

#table(
  columns: (auto, 1fr, 1fr),
  [System], [Idea], [What we take],
  [Palantir Ontology], [Objects with multi-valued properties
    and metadata per value, reducers, resolution in a pipeline or by links, write patterns per source system,
    actions as the only write door.], [Claims and reducers (@claims), the catalogue of ingestion patterns
    (@connections), identity by golden keys plus observations (@identity).],
  [Agent memory engines], [The same model for what agents remember:
    provider capabilities with a contract suite, sync, fetched properties with a lifetime, episodes and capture,
    matching with candidates and advice, change sets, activities, MCP.], [The shape of the source and identity
    layer (@architecture).],
  [Build systems (Bazel, Shake, Salsa)], [Content-addressed outputs, memo keyed by inputs, dynamic
    dependencies, early cutoff.], [The derivation engine (@derivation).],
  [Package registries (crates.io)], [Versioned, immutable, content-addressed packages with a lock file.], [The
    part registry and artifact pinning (@consumers).],
  [Master data management], [Survivorship rules, golden records, crosswalks.], [Reducers and field ownership.],
  [Graphiti / Zep], [Episodes as raw input, facts with validity time pointing at them.], [Datasheets as
    episodes; bitemporal claims.],
)

== What follows

#decision[Build the part world instead of buying it][Aggregators are metered and paid; the large CAD
libraries forbid the automated access a compiler needs. Identities come from distributor catalogs and
manufacturer lists, geometry from our generators, per-part data from datasheets. Commercial sources stay
optional connections under the user's account.]
