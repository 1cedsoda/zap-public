# What the web app needs from the engine

Each entry names the call or field that would close the gap, and what then changes here.

- **Pricing without holding the engine.** `Engine::offers` and `price_list` ask the distributors while the engine is
  borrowed, so other requests wait up to `config.offer_timeout` for a silent one. `http/handlers/lists.rs` asks part by
  part to let others in between. `live_offers` shows the way out: a question that is taken with the engine, answered
  without it, and kept with it.
- **Private models in search and checks.** A symbol from a user's own datasheet shows on the part page and in that
  user's downloads. `search_page`, `match_list`, `quality_card` and `alternates` take no audience, so the owner still
  reads "missing" in the results and in parts lists, and the checks look at the public models only.
