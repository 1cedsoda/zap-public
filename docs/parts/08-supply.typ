#import "lib.typ": *

= Supply <supply>

Offers, price breaks, stock, lead time, minimum quantities and packaging change by the minute and belong to the
distributor. ZapDesigner already treats them as data that "never enters the source" and reaches the lock only as
the reason for a choice (zapdesigner `docs/05-parts.typ`).

== Skeleton plus live fetch

The identity graph holds every offer as a skeleton: distributor, SKU, orderable, packaging, and the facets search
filters on ("has stock at X" as a coarse, dated flag). Price breaks and exact stock are fetched properties: a
getter with a recommended lifetime. A read returns the kept value with its fetch time and the time until which
it counts as fresh; the reader decides whether to refresh.

== Keys and scope

#decision[The user's keys by default][Distributor terms on caching and redistribution differ and are mostly
unverified. Supply connections run with the tenant's own keys, and fetched values are cached per tenant.
A ZapSourcing-wide key is used only where the terms allow sharing the data.]

== The offer

An offer states stock, minimum and multiple, price breaks with currency, packaging, lead time, lifecycle,
product page, region and the time it was fetched. What a source does not state stays open instead of being
guessed: DigiKey names no order multiple, element14 gives its lead time no unit, no source says whether it is an
authorized distributor, and only element14 separates the price with tax.

- *Price at a quantity:* the order is raised to the minimum and the multiple, and to a higher break when that
  costs less in total and is in stock.
- *One currency:* converted with the ECB reference rates; the date of the rate is part of the amount. An offer
  without a rate is listed last, not compared.
- *Asking several distributors:* all at once, each with its own timeout. One that fails or is slow is reported
  as such.
- *Parts lists* (`zs-bom`): lines with the same part are bought together. The order is split over the
  distributors that make it cheapest with shipping and minimum order values, which the caller gives. A line
  that is only probably matched is not bought until confirmed.

== Snapshots

A build resolves against one supply snapshot: the fetched values it used, with times, written to
`supply/<date>.json` and pinned in `zap.lock` by checksum.
`zap update` takes a new snapshot; the lock diff shows what moved ("the 0402 capacitor tripled in price; alternate
X is in stock").

Offers under terms that forbid storing are in no snapshot and no history (@distributor-terms). A build that
must be reproducible needs a distributor that allows it, or the tenant's own agreement.

== History

Every fetched value is also appended to a per-tenant time series (columnar storage, @architecture): price and
stock history, lead-time trends, shortage signals. Aggregates across tenants are published only where the terms
allow, and anonymized.

== Assembly and fab availability

Assembly libraries (JLC basic and extended, an EMS's stock list) are supply too: per fab connection, which
orderables can be placed, at which fee and from which feeder class. A fab profile combines them with process
capabilities, so the part solver of ZapDesigner can choose for a target fab.

== Offer classes

#table(
  columns: (auto, 1fr),
  [Class], [Treatment],
  [Authorized distributor], [Default for selection],
  [Contract price], [Tenant scope; outranks list prices for that tenant],
  [Assembly library], [Per fab profile; fees and feeder class],
  [Broker], [Shortages only; flagged with a trust level, never chosen without the context allowing it],
)

The source list per class is in @sources.
