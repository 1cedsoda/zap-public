#import "lib.typ": *

= Connections: every way data comes in <connections>

Sources differ in what they can do, how fast, how trustworthy and under which terms. They all attach the same
way: a *provider* implements optional capabilities; a *connection* is one configured use of a provider with
credentials and an owning scope (ZapSourcing itself, a tenant, a person). Data from a connection inherits its
scope as the widest possible audience.

== Capabilities

#table(
  columns: (auto, 1fr, 1fr),
  [Capability], [Meaning], [Part sources],
  [`describe`], [Types and fields the source offers], [Distributor parametric schemas, fab capability lists],
  [`list`, `get`], [Read objects], [Bulk catalogs (LCSC, JLC parts list), manufacturer product lists, KiCad
    libraries],
  [`changes`], [Changes since a cursor], [Distributor delta feeds, PCN and EOL feeds, Git repositories],
  [`push`], [Accepts webhooks or events], [Manufacturer publishing, tenant uploads, fab results],
  [`fetch`], [A named getter with a recommended lifetime], [Price and stock per MPN, datasheet download, STEP
    download],
  [`invoke`], [Run an action at the source], [Quote, order, sample request, issue report to a manufacturer],
  [`check_access`], [May this principal see this object or field], [Licensed vendor models, tenant
    documents],
  [`tools`], [Pass-through tools without modelling], [Any distributor or vendor API or MCP server an agent
    uses directly],
)

Each capability declares trust, expected latency and freshness. A provider that drives a web page in a browser
is the same trait with slow reads, low trust and no change feed. A contract suite checks every provider against
one connection and reports every breach at once.

Each connection also points at the terms record its data arrives under (@licences). A connection without a
terms record can run only in pass-through and in the scope of the person who configured it.

== Ingestion patterns

Which pattern applies depends on what the source can do and who holds the truth (research: chapter 11 of
`LEARN-ONTOLOGY.md`).

#table(
  columns: (auto, auto, 1fr),
  [Source can], [Pattern], [Part case],
  [nothing; we are the original], [Native write], [Our package generators, series grammars, reviews, curated
    parts],
  [export only], [Sync + overlay], [LCSC/JLC lists, KiCad libraries; corrections sit on top and survive the
    next sync],
  [report changes], [Incremental sync + reconciliation], [Distributor deltas, PCN feeds; a periodic full
    comparison catches lost events],
  [read fast by key], [Skeleton + live fetch], [Offers: only identity and filter facets indexed; price and
    stock fetched on read with a lifetime],
  [give text only], [Episode + extraction], [Datasheets, application notes, PCN letters, errata (@datasheets)],
  [offer a web page only], [Task object or browser provider], [Model portals without an API, one part at a
    time, at the user's request and within the terms (@trust)],
  [act physically], [Command object], [Sample order, bench measurement on arrival; the result comes back as a
    measured claim],
  [write asynchronously], [Outbox + confirmation], [Quotes and orders at an EMS; status `pending` until
    confirmed],
  [publish authoritatively], [Signed push], [A manufacturer publishes parts in Zap format, signed with its
    key],
)

Rules for every pattern: an idempotency key on every external call; our own echoes are recognized (version or
marker); reconciliation against the source on a schedule; field ownership decides who may change what
(@claims).

== Pull and push are one engine

A push (new datasheet revision, feed delta, manufacturer publish, failed fab run) records claims or episodes and
marks dependent artifacts dirty; it recomputes eagerly only for the hot set (parts in active locks, frequently
requested parts). A pull (`need(..)`, @consumers) creates demand. Both run through the derivation engine
(@derivation).

== The integration ladder

A source climbs only when it pays:

+ *Pass-through.* The connection exposes its tools; agents call them through ZapSourcing; every call is an
  activity with subject, actor, outcome and duration.
+ *Read.* Measured by activity statistics (success rate, duration, last failure, how often agents used it),
  the source gets a typed mapping: `list`, `changes`, `fetch` into claims.
+ *Modelled actions.* Writes back (orders, issue reports) as actions with idempotency and outbox.

#decision[No hand-built adapter before demand][Hundreds of sources exist. Day one supports pass-through for any
API or MCP server; typed adapters are written in the order the activity statistics show.]

== The first connections

#table(
  columns: (auto, 1fr, 1fr),
  [Connection], [Capabilities], [Scope],
  [DigiKey, Mouser, Farnell, TME], [`describe`, `get`, `fetch` (price, stock), `changes` where offered],
    [Tenant key; ZapSourcing key only where terms allow],
  [LCSC / JLC parts list], [`list` (export), `fetch` (stock)], [Public],
  [KiCad official libraries], [`list`, `changes` (Git)], [Public, CC-BY-SA taint],
  [Manufacturer websites], [`fetch` (documents, models), browser provider], [Public],
  [Tenant uploads], [`push`, `check_access`], [Tenant],
  [Zap projects (opt-in)], [`push` (`used_in`, fab results)], [Tenant, anonymized aggregates public],
)
