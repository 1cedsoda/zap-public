use laravel::prelude::*;

use crate::http::handlers::{
    account_offers, artifact_files, artifacts, conflicts, distributor_accounts, home, jobs, list_downloads, list_picks,
    lists, mentions, need, part_datasheets, part_details, part_downloads, part_models, parts, reviews, sessions,
    sources,
};

pub fn routes(route: &mut Router) {
    route.get("/", home::show);

    route.get("/parts", parts::index);
    route.get("/parts/{part}", parts::show);
    route.get("/parts/{part}/details", part_details::show);
    route.get("/parts/{part}/download", part_downloads::show);
    route.post("/parts/{part}/models", part_models::store);
    route.post("/parts/{part}/datasheets", part_datasheets::store);
    route.get("/parts/{part}/account-offers", account_offers::show);
    route.get("/mentions/{mention}", mentions::show);
    route.post("/mentions/{mention}/look-up", mentions::look_up);

    route.get("/lists", lists::index);
    route.post("/lists", lists::store);
    route.get("/lists/{list}", lists::show);
    route.delete("/lists/{list}", lists::destroy);
    route.post("/lists/{list}/picks", list_picks::store);
    route.get("/lists/{list}/download", list_downloads::show);

    route.get("/need", need::show);
    route.post("/jobs", jobs::store);
    route.get("/review", reviews::index);
    route.post("/review", reviews::store);
    route.get("/conflicts", conflicts::index);
    route.get("/sources", sources::index);
    route.get("/artifacts/{hash}", artifacts::show);
    route.get("/artifacts/{hash}/raw", artifact_files::show);

    route.get("/accounts", distributor_accounts::index);
    route.post("/accounts/{distributor}", distributor_accounts::store);
    route.delete("/accounts/{distributor}", distributor_accounts::destroy);
    route.get("/login", sessions::create);
    route.post("/login", sessions::store);
    route.post("/logout", sessions::destroy);

    route.fallback(async || laravel::abort(404));
}
