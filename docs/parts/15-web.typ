#import "lib.typ": *

= Web frontend <web>

`zs-web` is the browser surface of ZapSourcing: search the part world, open a part and see its symbol,
footprint and 3D body next to the claims, conflicts, offers and licences behind them. It is a surface like
`zs-cli` and `zs-mcp`, not a second system: it reads and writes through the same store ports and derivation
engine. It draws with its own interim renderers (SVG for
symbol and footprint, three.js for the body) from the neutral artifacts of @targets, behind one renderer interface, so
that later the real Zap definitions, the Zap API and ZapDesigner's own web renderers replace them without
touching the pages.

== The framework: Laravel for Rust

Facts as read on 16 December 2026 from the repository `laravel/rust` (the application skeleton) and the
documentation at `laravel.com/rust/docs`. *Verified* means read there; *unverified* means not checked.

#table(
  columns: (auto, 1fr, auto),
  [Topic], [Fact], [Status],
  [Licence], [MIT], [verified],
  [Crate], [`laravel-rust`, version `0.5` in use (the skeleton started at `0.4`); features `database-postgres`, `redis`, `sqs`;
    edition 2024, `rust-version = "1.99"`], [verified],
  [Scope], [Routing, Inertia with React or Vue, validation (`Valid<T>`, `Query<T>`), sessions and cache,
    ORM with models and factories, forward-only migrations, queues, concurrent tasks, durable workflows,
    broadcasting], [verified (listed)],
  [Frontend], [Inertia v3, React 19, TypeScript, Tailwind CSS 4 through `@tailwindcss/vite`, Vite Plus
    (`vp dev`, `vp build`), optional SSR with `npm run build:ssr`], [verified (skeleton `package.json`)],
  [Pages], [A handler returns `inertia::render("Posts/Show", props! { post })`; the React component in
    `resources/js/pages/Posts/Show.tsx` receives the props], [verified (docs)],
  [Layout], [`src/app.rs`, `src/routes/web.rs`, `src/http/handlers/`, `src/models/`,
    `database/migrations/`, `resources/js/pages/`, `tests/` with `#[laravel::test]`], [verified (skeleton
    `AGENTS.md`)],
  [Database], [Postgres by default; SQLite or MySQL by swapping the crate feature], [verified (docs)],
  [Setup], [`laravel new <app> --rust`; `laravel migrate`; `npm run dev` runs server, queue worker and Vite],
    [verified (docs, skeleton)],
  [Agent skills], [The skeleton ships skills under `.agents/skills/` (`inertia-frontend`,
    `writing-laravel-rust-apps`, `upgrading-laravel-rust`, ...) and asks agents to read the version-matched
    docs instead of guessing from PHP Laravel], [verified],
  [Maturity], [API stability, performance, production use at a 0.x version], [unverified],
)

#decision[Laravel for Rust with Inertia, React and Tailwind][It is Rust like every other crate here, so
handlers call `zs-store` and `zs-derive` in process with no extra API layer for the pages. Inertia gives server
routing with React pages; React because the skeleton defaults to it and three.js has the deeper ecosystem
there. Tailwind comes with the skeleton.]

#decision[Part data stays in ZapSourcing, the framework's database holds only the app][Users, sessions,
queue tables and UI preferences live in the Laravel database (SQLite by default, so no server is needed).
Parts, claims, artifacts and terms are read and written only through the store ports of @model-v2. A review
decision made in the browser is a claim written through `zs-store` with author and reason, exactly as
`zs review` writes it. Nothing about a part is ever an ORM model.]

#decision[A separate Cargo workspace under `web/`][The skeleton pins its own edition, `rust-version` and
framework version. Keeping it out of the core workspace stops the framework from dictating the toolchain of
`zs-model` and friends; `web/` depends on the core crates by path.]

== Pages

#table(
  columns: (auto, auto, 1fr),
  [Page], [Route], [Content],
  [Start], [`/`], [One search field; links to the parts lists and to all parts],
  [Results], [`/parts`], [Search as one types, the state in the URL; filters for available models, stock, maker,
    package and licence; per hit the three thumbnails if they already exist (a list never derives), quality, stock
    and the best recorded price; numbers that only a datasheet names stand apart as a quieter group],
  [Part], [`/parts/{id}`], [One page without tabs. Header; symbol, footprint and 3D side by side, each with its
    source; one download button that asks for the CAD tool and shows evidence and losses; the quality card, whose
    findings mark their pads and pins in the drawings; offers priced for a quantity; specifications with basis and
    conditions; pins; alternates; datasheet],
  [Sources of a part], [`/parts/{id}/details`], [Every claim per property with the choice and why; the models of all
    sources at full size with the *compare* mode; lineage; licences and notices; the keys of the part. The anchors of
    the former tabs (`#claims`, `#lineage`, ...) lead here],
  [Parts lists], [`/lists`, `/lists/{token}`], [Paste or upload; every line exact, probable (to choose from) or not
    found; missing models; a build priced with shortages and single sources; all matched parts as one library],
  [Need], [`/need`], [The engine's full answer for one artifact, with every route. The part page asks the same in
    plain words],
  [Review], [`/review`], [The review queue of @datasheets by kind of doubt: values, page of the datasheet; confirm,
    correct or reject with a reason],
  [Conflicts], [`/conflicts`], [Open conflicts, by property and by pair of sources],
  [Sources], [`/sources`], [Connections with what they give, terms, last update, coverage, reliability per
    property against the gold set],
  [Artifact], [`/artifacts/{hash}`], [Any artifact by hash: drawing or document, lineage, licence, download if the
    licence allows it],
  [Sign in], [`/login`], [Only for offers from a user's own distributor accounts; users are made with
    `web user:create`],
)

A missing model is a button, not an empty tab: it runs `need(..)`, works off the waiting jobs one request at a time so
that each step can be shown, and explains an Impossible in words, with the datasheet upload where one would help.

#decision[Pages read view models, not engine types][`web/src/views/` turns engine answers into what a page says
(`SearchPage`, `PartPage`, `ModelsView`, `OffersView`, `ListLines`). Rule names, ids and reasons in the engine's words
stay on the pages that are about them. What the engine cannot answer yet is listed with exact calls in
`web/ENGINE_NEEDS.md`; the page then says that it has no data and never shows made-up data.]

#decision[Offers that may not be stored never become page props][Inertia keeps props in the browser's history. Offers
from DigiKey, Mouser and element14 are therefore fetched as JSON by a signed-in user, answered with `no-store`, and
live only in the component that shows them.]

The compare mode is the reason the web surface exists: overlap (@overlap) is hard to judge in
tables and easy to judge when the KiCad, LibrePCB and generated footprints lie on top of each other, or when
the 3D body sits on its footprint and pin 1 visibly lines up or not.

== Renderers behind one interface

Only one folder knows how anything is drawn: `web/resources/js/render/`. Pages use three components and
nothing else.

```ts
type ViewMeta = {
  artifact: string;      // content hash of the view artifact
  derivedFrom: string[]; // input artifact hashes
  rule: string;          // e.g. "target.web.footprint@1"
  source: string;        // connection or generator
  licence: string;       // licence class and SPDX id where one exists
  verification: "unchecked" | "checked" | "verified";
};

type RenderProps<V> = {
  view: V;
  compare?: V;
  mode?: "full" | "panel" | "thumb"; // panel: names and picking, but no zoom, in a scrolling page
  highlight?: string[];              // pads or pins to mark
  onPick?: (id: string) => void;
};

export interface Renderers {
  Symbol: React.ComponentType<RenderProps<SymbolView>>;
  Footprint: React.ComponentType<RenderProps<FootprintView>>;
  Body: React.ComponentType<RenderProps<BodyView> & { footprint?: FootprintView }>;
}

export const renderers: Renderers = interimRenderers; // later: zapRenderers
```

#table(
  columns: (auto, 1fr, 1fr),
  [Kind], [Interim], [Later],
  [Symbol], [React SVG: body rectangle, pins with number, name and direction, pin types as small marks;
    zoom and pan by `viewBox`], [ZapDesigner's schematic view (`zap-sch` over `zap-render`) on a canvas,
    fed by the part's Zap `component`],
  [Footprint], [React SVG in millimetres: pads (rect, rounded rect, circle, oval, polygon), drills,
    courtyard, silkscreen, fabrication outline, pin 1 marker, origin; layer toggles; measuring by two clicks;
    compare overlay in two colours], [`zap-board` over `zap-render` (wgpu, builds for `wasm32`), fed by the
    footprint ZapDesigner generates from the Zap package],
  [Body], [three.js: a GLB model with orbit controls, or a box or extrusion when the body is degraded; the
    footprint drawn as a plane underneath, aligned by origin and pin 1], [ZapDesigner's 3D board view, fed by
    Zap bodies and the Zap API],
)

ZapDesigner's browser build today is the GPUI editor compiled to WebAssembly with rendering on `wgpu`
(`crates/app/zap-web`, `crates/view/zap-render`), not a set of embeddable widgets. The later swap therefore
needs a small embedding entry point on that side (mount a view of one component into a canvas); that is
ZapDesigner work and is listed as such, not assumed.

#decision[Renderers are swapped as a set behind `Renderers`][Pages never import SVG or three.js code. The swap
is one line plus an adapter that turns a part into what the Zap renderer needs. Until then both can live side
by side behind a flag, which also gives a visual regression check of the new renderers against the old.]

== The web target

The renderers read the neutral artifacts of @targets as JSON, never source files: the web is a target like
KiCad or Zap, the one whose output is the IR itself plus GLB bodies for three.js. Its emissions are derivation
rules (`target.web.footprint@1`, `target.web.symbol@1`, `target.web.body@1`), memoized by input hash and
carrying the licence of their inputs. Licence enforcement therefore covers the browser like every other exit
(@licences); what may not be shown is not emitted. `ViewMeta` is the artifact's provenance as the web target
attaches it.

#table(
  columns: (auto, 1fr, auto),
  [Rule], [Input], [Answer when it cannot],
  [`target.web.footprint@1`], [`Footprint` of any origin (generator, KiCad, LibrePCB)], [Impossible for
    elements the renderer lacks, listed in the fidelity report],
  [`target.web.symbol@1`], [`Symbol` of any origin], [Impossible, listed],
  [`body.glb@1`], [STEP or VRML body (KiCad ships both)], [Degraded: a box from package dimensions],
)

#open[STEP to GLB converter][Candidates are OpenCascade-based converters run as a job; which one, its licence
and its cost per model are checked in W2 (unverified today). VRML from KiCad is a lighter route for the
POC.]

#note[Why not show KiCad or LibrePCB files directly][Then the browser would need a parser per source and the
licence check would not apply. Through the IR each source costs one importer in Rust, tested once, and the web
code stays source-blind, which is the same property ZapDesigner's renderers need later.]

#table(
  columns: (auto, 1fr, 1fr),
  [Seam], [Now], [Later],
  [Data], [IR JSON from the web target], [Zap `component` source plus the Zap API (`zap-api`,
    `zap-protocol`) resolving packages, footprints and bodies],
  [Rendering], [Interim SVG and three.js renderers], [ZapDesigner's renderers through a small embedding
    entry point],
  [Editing], [None; review decisions only], [Edits as Zap source changes, through the same ports agents use],
  [Identity of a view], [Artifact hash of the view], [Hash of the Zap definition and renderer version],
)

== Tests

Tests follow the skeleton: HTTP feature tests with `#[laravel::test]` for every page and its props, with the
fake fourth source and the fake extractor of the test kit behind the ports; snapshot tests of the SVG output
for the reference parts; `npm run types:check` for the pages. No browser test per change.

#risk[A young framework][Laravel for Rust is at 0.x; its APIs may move. Handlers stay thin and hold no domain
logic, so an upgrade touches routing and props only; the skeleton's `upgrading-laravel-rust` skill is the
documented path.]

#risk[3D cost][STEP conversion is slow and models are large. Bodies are converted once per hash as jobs, served
as files with caching, loaded only when a body is drawn; a list renders its 3D thumbnails one after the other into small images and keeps them.]
