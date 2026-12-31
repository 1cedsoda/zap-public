#import "lib.typ": *

= Source catalogue <sources>

No single source covers everything. The sourcing engine draws on six groups; each becomes connections of the
kinds in @connections, and their overlap is handled by @overlap. Unless marked otherwise, endpoints, limits,
sizes and terms below are *unverified* (from memory and secondary sources, 16 December 2026); each is checked
before an adapter is written.

== Coverage

#note[Estimate, unverified][Distributor APIs together reach on the order of 20 to 40 million orderables.
Reaching about 100 million needs manufacturer sources and many regional distributors. Aggregators claim more
(Nexar about 95 million parts from about 11 000 manufacturers; SiliconExpert over a billion) but count
differently and come with terms (@overlap).]

#table(
  columns: (auto, 1fr, 1fr),
  [Group], [Role], [Answers],
  [1 Distributors], [Offers: the core of supply], [price, stock, lead time, MOQ, packaging, datasheet URL],
  [2 Aggregators], [Optional shortcut, tenant connectors], [identity breadth, lifecycle, compliance, risk],
  [3 Manufacturers], [Identity completeness and the licence-clean base], [product lists, grammars,
    datasheets, models, PCN/EOL],
  [4 Fab and assembly], [What can actually be built], [assembly libraries, capabilities, quotes],
  [5 Open and community], [Seed and test oracle], [datasets, libraries, organizations, standards],
  [6 Customers], [Push and demand], [BOMs, contract prices, fab results],
)

== 1 Distributors

#table(
  columns: (auto, 1fr, 1fr, 1fr),
  [Source], [Access], [Delivers], [Note],
  [DigiKey], [API v4, OAuth2, free developer account], [Search, details, price breaks including customer
    prices, stock, lead time, MOQ, packaging, alternates, datasheet URL], [Daily limit; about 17.7 million
    orderables],
  [Mouser], [Search API, key, free], [Search by MPN or keyword, prices, stock], [Daily limit; ordering API is
    separate],
  [LCSC], [Official API on application], [Search, products, prices, stock], [Key, nonce and signature; no
    sandbox; basis of JLC assembly],
  [JLCPCB], [Open API on application, plus parts list], [Basic and extended status, assembly stock], [The main
    source for "can be assembled"],
  [Farnell, element14, Newark], [Product Search API, key, free], [Prices, stock per region], [Several regional
    stores],
  [TME], [API, key and secret], [Prices, stock, parameters], [Strong in Europe],
  [Arrow], [API key (partner)], [Prices, stock, optional SiliconExpert data], [Arrow owns SiliconExpert],
  [Avnet], [API or EDI through an account], [Prices, stock], [Mostly through a customer account],
  [RS Components], [API through partner or account], [Prices, stock], [],
  [Future, Rutronik, Würth, Sager, Heilind, Master, Allied], [EDI or feeds through an account], [Prices,
    stock], [Bring your own account per tenant],
  [China: Szlcsc, HQChip, Yunhan, ICkey], [Partly API, partly web only], [Prices, stock, a very large long
    tail], [Terms to check; important for the Chinese long tail],
)

=== What the distributor interfaces and terms say <distributor-terms>

Read on 26 December 2026. *Verified* means the linked text itself was read; nothing here was tried with a
key, and the providers run on hand-written answers in the documented shape only.

#table(
  columns: (auto, 1fr, 1fr, 1fr),
  [Source], [Access and limits], [Storing], [Display and redistribution],
  [DigiKey],
    [*Verified:* #link("https://developer.digikey.com/documentation")[OAuth client credentials], token for 10
      minutes; Product Information 120 calls a minute and 1000 a day; passing the limit answers 429.
      `DIGIKEY_CLIENT_ID`, `DIGIKEY_CLIENT_SECRET`],
    [*Verified:* #link("https://developer.digikey.com/api-user-agreement")[agreement] 5.1(d), (e): no bulk
      download, no own database. Caching is not named; not storing is our reading],
    [*Verified:* own approved site or internal application, attributed (1, 3.1); beside other sources only if
      marked as DigiKey's (5.1b); no page whose main purpose is not selling DigiKey products (5.2); no passing
      on to third parties (3.2)],
  [Mouser],
    [Key in the query, at most 50 results: *verified* in the
      #link("https://api.mouser.com/api/docs/V1")[Swagger file]. 30 calls a minute and 1000 a day:
      *unverified* (second hand). `MOUSER_API_KEY`],
    [*Unverified:* excerpts of the #link("https://www.mouser.com/en/apiterms/")[terms] in a search index
      forbid caching, recording and storing. The page refuses automated fetching; a person has to read it],
    [*Unverified:* only in the applicant's own application],
  [Farnell, element14, Newark],
    [*Verified:* #link("https://partner.element14.com/docs/read/Product_Search_API_REST__Description")[key in
      the query], one store per call, no currency in the answer. Limits are set per key and not published.
      `ELEMENT14_API_KEY`, `ELEMENT14_STORE`, `ELEMENT14_CURRENCY`],
    [*Verified:* #link("https://partner.element14.com/terms")[terms] 4A, 4B: no caching, recording,
      pre-fetching or storing, no database],
    [*Verified:* only in the enrolled application, attributed (5); beside other sources only if distinguished
      (1); an application whose main purpose is not selling Farnell products is unsuitable (2a)],
  [TME],
    [Not built. The #link("https://developers.tme.eu/en/rules")[site] answers 403 to automated fetching;
      a search index shows 5 calls a second (*unverified*)],
    [Unknown], [Unknown],
  [ECB reference rates],
    [*Verified:* #link("https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml")[daily file], no key],
    [*Verified:* #link("https://www.ecb.europa.eu/services/using-our-site/disclaimer/html/index.en.html")[free
      use]], [*Verified:* ECB named as source, changes stated; for information, not for transactions],
)

Fields map through one table per connection in `zs-schema`. DigiKey's parameter names are not in its OpenAPI
file, so that table is *unverified* until a live answer is seen; a wrong name leaves the value a free attribute.
#decision[Distributor data is live only][The terms records of DigiKey, Mouser and element14 carry
`UserImportOnly` and `NoStore`. The class makes every public exit refuse the data; the obligation keeps it out
of the log, the history and the snapshots. These providers refuse `list` and `fetch`, since the engine writes
both to its log, and answer `offers`, `offers_for` and `view`.]

#risk[A public comparison page needs written approval][DigiKey and Farnell both exclude pages whose main
purpose is not selling their products, and DigiKey excludes use that competes with its services. A tenant's
own view with the tenant's own keys is the case the texts come closest to allowing; a public page beside other
distributors is not, until each of them agrees in writing.]

#decision[Distributors are supply connections with the tenant's credentials][Cached per tenant where the terms
allow keeping the data at all (@distributor-terms), not
redistributed (@supply). A ZapSourcing-wide key only where the terms allow sharing.]

== 2 Aggregators

#table(
  columns: (auto, 1fr, 1fr),
  [Source], [Size or kind], [Use],
  [Nexar / Octopart], [About 95 million parts, about 11 000 manufacturers], [Fastest route to identity and offer
    coverage; storage and resale terms are the critical question],
  [SiliconExpert (Arrow)], [Over a billion parts], [Lifecycle, PCN/EOL, compliance, cross-references;
    enterprise prices],
  [Accuris (formerly IHS), Z2Data, Supplyframe], [Similar], [Lifecycle, compliance, risk],
  [FindChips (Supplyframe)], [Offers], [Web only, restrictive terms],
  [Brokers: NetComponents, Brokerforum, Sourcengine, Win Source], [Broker stock], [Shortages only; offers
    flagged as broker offers with a trust level (@supply)],
)

#decision[Start without aggregators][Nexar comes as an optional tenant connector. Master data never depends
on an aggregator ("Use, do not absorb", @overlap).]

== 3 Manufacturers

The real source for identities and the licence-clean base.

- *Product lists and parametric tables* of the top about 200 manufacturers (TI, ADI, ST, NXP, Microchip,
  Infineon, Renesas, onsemi, Nexperia, Vishay, Murata, TDK, Yageo, Samsung Electro-Mechanics, Kemet, Würth, TE,
  Molex, Amphenol, Bourns, Littelfuse, Diodes, ROHM, Toshiba, ...). Many offer CSV or Excel exports of their
  selector tables or JSON endpoints behind the selector; sitemaps enumerate complete product sets.
- *Ordering tables* in datasheets: every orderable variant and the part-number grammars of passive and
  connector series (@identity).
- *Documents:* datasheets, application notes, package drawings, from the manufacturer or through an offer's
  URL (@datasheets).
- *Models:* SPICE, IBIS, S-parameters, STEP. Often freely downloadable; licences vary per manufacturer and are
  recorded as taint (@trust).
- *PCN and EOL notices:* PCN pages, RSS and mail. The push source for the market ladder.
- *Manufacturer CAD through Ultra Librarian or SamacSys:* only as an on-demand import at the user's end, tainted.

#decision[One adapter per manufacturer, ordered by volume][About 200 adapters cover most of the volume;
everything else arrives through distributors. Adapters climb the integration ladder like any connection: a
generic sitemap-and-document fetcher first, a typed selector-table adapter when the volume pays.]

== 4 Fab and assembly

#table(
  columns: (auto, 1fr),
  [Source], [Delivers],
  [JLCPCB / LCSC], [Basic and extended parts, assembly stock, fab capabilities],
  [PCBWay, Seeed Fusion, Eurocircuits, Aisler, MacroFab, OSH Park, NextPCB], [Capabilities, partly part
    lists, quote APIs (varies per fab)],
  [The tenant's EMS partners], [Customer part lists, approved vendor lists, by upload],
)

Fab sources become fab profiles: process capabilities for the generators and DRC, assembly libraries for the
part solver (@supply).

== 5 Open and community

#table(
  columns: (auto, 1fr, 1fr),
  [Source], [Use], [Licence],
  [jlcparts (yaqwsx)], [Complete JLC/LCSC parts list as a ready dataset], [Check the repository licence],
  [jlcsearch (tscircuit), community LCSC clients], [Fast LCSC search], [Unofficial; not a basis for master
    data],
  [KiCad libraries], [Parts with pins, package and the link to the maker's datasheet (`zs sync kicad --catalogue`); test oracle for
    land patterns], [CC-BY-SA 4.0 with design exception *(verified)*],
  [LibrePCB library], [Components, packages, devices with MPNs; second open root for pins and footprints],
    [CC0 (unverified)],
  [Wikidata, OpenCorporates], [Organizations, aliases, acquisitions], [CC0 and ODbL (unverified)],
  [JEDEC, IPC-7351, EIAJ], [Package outlines for generators], [Purchase or registration],
)

== 6 Customers

- *BOM uploads:* discover new identities and are the strongest demand signal for the work queue.
- *Contract prices:* tenant-specific price agreements through EDI or CSV, as offers in the tenant's scope.
- *Fab results* from Zap projects: confidence and conflicts (@consumers).

== Order of attack

+ DigiKey, Mouser, LCSC/JLC (parts list and API), KiCad libraries, Wikidata: identity seed, supply, assembly,
  oracle.
+ Manufacturer adapters for the top 20 by volume, plus PCN feeds.
+ Farnell, TME, Arrow, RS; EMS uploads; BOM uploads.
+ Manufacturers 21 to 200; regional and Chinese distributors; Nexar and lifecycle aggregators as tenant
  connectors; broker offers.
