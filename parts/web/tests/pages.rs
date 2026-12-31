use app::services::part_world::PartWorld;
use laravel::testing::prelude::*;
use tempfile::TempDir;

/// Points the app at an empty part world. Keep the returned directory alive for the whole test.
fn empty_world(app: &Application) -> TempDir {
    let home = tempfile::tempdir().expect("temporary ZS_HOME");
    app.swap(PartWorld::open(home.path()).expect("engine opens on an empty home"));
    home
}

#[laravel::test]
async fn the_root_shows_the_search_field(app: Application) {
    app.get("/").await.assert_inertia().component("Home");
}

#[laravel::test]
async fn the_part_search_renders_an_empty_store(app: Application) {
    let _home = empty_world(&app);

    app.get("/parts?q=AP2112&in_stock=true")
        .await
        .assert_inertia()
        .component("Parts/Index")
        .has_count("results.rows", 0)
        .equals("results.total", 0)
        .equals("results.page", 1)
        .equals("results.filters.q", "AP2112")
        .equals("results.filters.in_stock", true);
}

#[laravel::test]
async fn the_search_also_reads_text_as_the_query(app: Application) {
    let _home = empty_world(&app);

    app.get("/parts?text=AP2112")
        .await
        .assert_inertia()
        .component("Parts/Index")
        .equals("results.filters.q", "AP2112");
}

#[laravel::test]
async fn an_unknown_part_is_not_found(app: Application) {
    let _home = empty_world(&app);

    app.get("/parts/part-999999").await.assert_not_found();
    app.get("/mentions/part-999999").await.assert_not_found();
    app.get("/parts/part-999999/details").await.assert_not_found();
    app.get("/parts/part-999999/download?format=kicad")
        .await
        .assert_not_found();
}

#[laravel::test]
async fn the_need_form_renders_without_a_question(app: Application) {
    let _home = empty_world(&app);

    app.get("/need")
        .await
        .assert_inertia()
        .component("Need/Show")
        .has("kinds")
        .equals("answer", serde_json::Value::Null);
}

#[laravel::test]
async fn the_review_queue_renders_empty(app: Application) {
    let _home = empty_world(&app);

    app.get("/review")
        .await
        .assert_inertia()
        .component("Review/Index")
        .has_count("items", 0);
}

#[laravel::test]
async fn a_review_needs_a_reason(app: Application) {
    let _home = empty_world(&app);

    app.post("/review")
        .form([
            ("subject", "part-000001"),
            ("property", "package"),
            ("action", "accept"),
            ("claim", "1"),
            ("reason", ""),
        ])
        .await
        .assert_invalid(&["reason"]);
}

#[laravel::test]
async fn a_review_action_must_be_known(app: Application) {
    let _home = empty_world(&app);

    app.post("/review")
        .form([
            ("subject", "part-000001"),
            ("property", "package"),
            ("action", "approve"),
            ("reason", "matches the datasheet"),
        ])
        .await
        .assert_invalid(&["action"]);
}

#[laravel::test]
async fn the_conflicts_render_empty(app: Application) {
    let _home = empty_world(&app);

    app.get("/conflicts")
        .await
        .assert_inertia()
        .component("Conflicts/Index")
        .has_count("conflicts", 0);
}

#[laravel::test]
async fn the_sources_render(app: Application) {
    let _home = empty_world(&app);

    app.get("/sources")
        .await
        .assert_inertia()
        .component("Sources/Index")
        .has("sources")
        .has("stats");
}

#[laravel::test]
async fn an_unknown_artifact_is_not_found(app: Application) {
    let _home = empty_world(&app);
    let hex = "0".repeat(64);

    app.get(format!("/artifacts/{hex}")).await.assert_not_found();
    app.get(format!("/artifacts/{hex}/raw")).await.assert_not_found();
}
