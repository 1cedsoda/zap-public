#import "lib.typ": *

= Architecture <architecture>

== Components

#table(
  columns: (auto, 1fr, 1fr),
  [Component], [Does], [Stores in],
  [Identity graph], [Entities, aliases, crosswalks, match candidates, merges and splits], [Postgres],
  [Claim store], [Claims, reducers, conflicts, change sequence, activities], [Postgres],
  [Artifact store], [Immutable artifacts and documents by content hash], [Object storage (R2 or S3)],
  [Derivation engine], [Rules, planner, memo, negative cache, job queue, workers], [Postgres (memo, jobs),
    object storage (outputs)],
  [Connections], [Providers, sync, fetch, push endpoints, pass-through tools], [Postgres (cursors, configs,
    statistics); secrets in the tenant's vault],
  [Supply history], [Fetched offers over time, per tenant], [Parquet on object storage, queried with an embedded
    engine; ClickHouse only if volume needs it],
  [Search], [Full text, facets, embeddings], [SQLite FTS5 in each installation's cache, built from the facts; a vector index is not built],
  [Registry and shards], [Published part packages, offline shards], [Object storage behind a CDN; the shards are written by `zs publish`],
  [Surfaces], [API, MCP, review UI, `zap` CLI integration], [Stateless],
)

== Measured with a million parts

`crates/parts/zs-engine/examples/scale.rs` fills a home with made-up parts (500 makers, 60 categories, 10 packages, one
order code and 10 claims per part; 13 million log entries) and asks it. Optimised build, 32 cores shared with other
work (load 40), 26 December 2026. Median and worst of ten runs, each on a new engine that remembers nothing; the
operating system's file cache was warm.

#table(
  columns: (1fr, auto, auto),
  [Step], [SQLite], [Postgres 17, same machine],
  [Open], [0.9 ms (worst 1.4)], [3.4 ms (5.1)],
  [Show a part], [0.7 ms (13.7)], [3.2 ms (45.2)],
  [Search an exact number], [0.8 ms (2.4)], [0.2 ms (0.3)],
  [Search a piece of a number], [4.9 ms (12.3)], [0.6 ms (0.7)],
  [Three words, package, in stock: 945 hits], [92 ms (274)], [58 ms (87)],
  [One broad word: 83 000 hits with facets], [73 ms (82)], [56 ms (58)],
  [No words, one maker], [168 ms (186)], [109 ms (123)],
  [No condition: counts and facets of all parts], [228 ms (236)], [129 ms (139)],
  [Take in 1000 changed records], [1.1 s], [1.6 s],
  [First search after that (1000 parts indexed again)], [2.0 to 2.8 s], [1.3 to 3.6 s],
  [Build the search index], [296 s], [212 s],
  [Size of the facts, of the search index], [9.3 GB, 0.7 GB], [11 GB, 0.7 GB],
)

- The search index is in the local cache (SQLite) in both cases, so the search rows measure the same code; they
  differ by the load of the machine.
- What made it independent of the size: claims point at their log entry instead of repeating it; part numbers are
  looked up by key and by name, where a sync used to read every part; candidates are read per part; and a sync
  commits 200 records at once, which took 1000 records from more than 10 s to about 1 s.
- A sync now indexes what it changed before it ends, so the search after it costs nothing extra: with 50 000 parts
  1000 changed records took 1.9 to 2.4 s with the index and the next search under 1 ms (not measured again with a
  million). A search during a sync answers from the index as it is.
- `publish` works through one manufacturer at a time: with 50 000 parts of 500 manufacturers it held 22 MB.
- Still proportional to the store: `stats`, `sources` and the reports, `need-all`, `publish`, the end of a full sync
  that looks for records that are gone, and a sync of a library that is asked for every known part number.
- The Postgres tables were filled with `COPY`. Filling through the store took 633 s in SQLite and was not measured
  in Postgres.
== Crates

Rust throughout, the same layering discipline as ZapDesigner (a crate depends only on the crates in its row,
checked in CI). Proposed:

#table(
  columns: (auto, 1fr, 1fr),
  [Crate], [Content], [Depends on],
  [`zs-model`], [Entity, claim, artifact, condition types; ids], [`zap-num`, `zap-units`, `zap-field` (value
    sets from ZapDesigner)],
  [`zs-identity`], [Normalization, series grammars, resolution], [`zs-model`],
  [`zs-store`], [Postgres and object storage adapters behind ports], [`zs-model`],
  [`zs-derive`], [Rules, planner, memo, jobs], [`zs-model`, `zs-store` ports],
  [`zs-gen`], [Which package of std draws an outline; symbols and bodies], [`zs-ir`, `zap-lang`],
  [`zs-extract`], [Datasheet extractors and checks], [`zs-model`, `zs-derive`],
  [`zs-connect`], [Providers per source, contract suite], [`zs-model`],
  [`zs-target`], [Targets (Zap, KiCad, web, later Altium and others) over `zs-ir` (@targets)], [`zs-model`, `zap-syntax`,
    `zap-types`],
  [`zs-server`, `zs-mcp`, `zs-cli`], [Surfaces], [all of the above],
)

#decision[Generators live once][Package and footprint generators are shared with ZapDesigner (its std, @marriage),
not copied. ZapSourcing runs them in bulk; ZapDesigner runs them per design with the fab profile of the
context.]

== Deployment shapes

- *Hosted:* the full system, public part world plus tenant scopes.
- *Mirror:* read-only shards for offline and air-gapped use; updates as shard diffs.
- *Private:* a company runs the system with its own catalog and connections, subscribing to the public part
  world as an upstream.
