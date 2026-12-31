#import "lib.typ": *

= Consumers <consumers>

== ZapDesigner

ZapDesigner has two stacks per context: definitions and supply (zapdesigner `docs/05-parts.typ`, "Where part
data comes from", and `docs/21-pro.typ`, "Libraries from outside"). ZapSourcing serves both through the ports
ZapDesigner has, `LibrarySource` and `SupplySource`, and a third one for candidates; what crosses the border are files,
and a build asks nobody. @marriage has the boundary.

A part that is not ready yet is said to be so when somebody asks for it, never during a build. How far its data was
checked travels with it (a release context can require `verified`).

#decision[The lock pins artifacts, not names][A build is reproducible because the lock names content hashes.
An update shows the artifact diff and its cause ("footprint changed because rule `qfn_gen` went from 3.1 to
3.2").]

== Registry and offline mirror

- Parts and artifacts are published as versioned, content-addressed packages, like a package registry: a
  pinout fix is a patch release and is visible in the design's diff.
- An offline mirror is a set of compressed shards (SQLite or Parquet), split by manufacturer and category,
  served from object storage and read with HTTP range requests; the browser build of ZapDesigner reads them
  the same way.
- A project caches what it used (`lib/.cache`), so a checked-out design builds without network.

== Search

Full-text and parametric search over the facets (@identity), plus semantic search for requests like "3.3 V buck,
2 A, under 0.50 USD, in stock at LCSC". Results say which fields are known, unknown or only derivable, so a
person or agent knows what a choice rests on.

== Agents

An MCP server and an API expose: search, `need(..)` with job handles, claims with provenance, the review queue,
pass-through tools of connections, and proposals (new parts, corrections) that enter review. Agents act as
principals with scopes, like people.

== Feedback

With opt-in, Zap projects report `used_in` and fab results. "Fabbed and works" raises the confidence of every
part and artifact it used; a DRC or assembly failure (tombstoning, wrong pin 1) becomes a conflict on the part.
