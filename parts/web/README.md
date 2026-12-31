# zs-web

The browser surface of ZapSourcing (`docs/parts/15-web.typ`): Laravel for Rust with Inertia, React, TypeScript and
Tailwind CSS 4, from the framework's skeleton. Its own Cargo workspace; it depends on the core crates by path.

- Part data is read and written only through `zs_engine::Engine` (`src/services/part_world.rs`), opened once
  from `ZS_HOME` (default `~/.local/share/zapsourcing`). The SQLite database holds users, sessions and the queue.
- Drawing lives only in `resources/js/render/` behind the `Renderers` interface: SVG for symbols and footprints,
  three.js for bodies (loaded only when a body is drawn).
- `src/views/` holds what the pages show, `src/services/catalogue.rs` a search index per state of the store.
- `ENGINE_NEEDS.md` lists what the engine does not offer yet, with the calls that would close each gap.

```sh
cp .env.example .env    # then `laravel key:generate` or set APP_KEY
laravel migrate
laravel dev             # http://127.0.0.1:8000
web user:create me@example.com   # prints a password; signing in is only needed for distributor accounts
cargo test              # HTTP feature tests against an empty world and one with a fake source
npm run test:js         # renderer geometry (Vitest through Vite Plus)
npm run types:check
```

STEP bodies are converted in the browser by `occt-import-js` (LGPL-2.1, OpenCascade as WebAssembly, about
10 MB, fetched only when a STEP model is shown).
