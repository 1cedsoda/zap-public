//! Pages over parts from a fake connection. The fixture lives only here; the app never shows made-up parts.

use app::models::{PartsList, User};
use app::services::part_world::PartWorld;
use laravel::testing::prelude::*;
use tempfile::TempDir;
use zs_connect::providers::{fake::Fake, terms};
use zs_connect::record::Parent;
use zs_connect::{Fact, Link, Record};
use zs_engine::Engine;
use zs_identity::mpn_key;
use zs_model::{EntityKind, Id, Key, Unit, Value};
use zs_store::{Reads, Store};

const MAKER: &str = "Diodes Incorporated";
const MPN: &str = "AP2112K-3.3TRG1";

fn regulator() -> Record {
    let package = zs_connect::packages::text_parent("SOT-23-5").expect("a known package");
    Record {
        key: "C51118".into(),
        entity: EntityKind::Orderable,
        label: "C51118".into(),
        keys: vec![Key::new("lcsc", "C51118")],
        parent: Some(Parent {
            entity: EntityKind::Part,
            keys: vec![mpn_key(MAKER, MPN)],
            label: MPN.into(),
        }),
        facts: vec![
            Fact::parent("mpn", Value::text(MPN)),
            Fact::parent("manufacturer", Value::text(MAKER)),
            Fact::parent("package_text", Value::text("SOT-23-5")),
            Fact::parent("output_voltage.nominal", Value::qty(3.3, Unit::Volt)),
        ],
        files: vec![],
        links: vec![Link {
            relation: "package".into(),
            entity: package.entity,
            keys: package.keys,
            label: package.label,
        }],
    }
}

/// Points the app at a world with one part. Keep the returned directory alive for the whole test.
fn world(app: &Application) -> (TempDir, Id) {
    let home = tempfile::tempdir().expect("temporary ZS_HOME");
    let mut source = Fake::new("jlcpcb", terms("jlcpcb"));
    source.records = vec![regulator()];
    let id = {
        let store = Store::open_scratch(home.path()).expect("a store");
        let mut engine = Engine::with_providers(store, vec![Box::new(source)]).expect("an engine");
        engine.sync("jlcpcb").expect("the fake source syncs");
        engine.store.lookup(&mpn_key(MAKER, MPN)).expect("the part is known")
    };
    app.swap(PartWorld::open(home.path()).expect("engine opens"));
    (home, id)
}

#[laravel::test]
async fn the_search_finds_a_part_by_the_start_of_its_number_and_by_its_order_number(app: Application) {
    let _world = world(&app);

    for q in ["ap2112k", "C51118"] {
        app.get(format!("/parts?q={q}"))
            .await
            .assert_inertia()
            .component("Parts/Index")
            .equals("results.total", 1)
            .equals("results.rows.0.mpn", MPN)
            .equals("results.rows.0.package", "SOT-23-5");
    }
}

#[laravel::test]
async fn the_search_only_filters_and_makes_no_models(app: Application) {
    let _world = world(&app);

    app.get("/parts?footprint=true")
        .await
        .assert_inertia()
        .equals("results.total", 0);
}

#[laravel::test]
async fn a_part_shows_its_values_and_says_that_nothing_was_compared(app: Application) {
    let (_home, id) = world(&app);

    app.get(format!("/parts/{}", id.0))
        .await
        .assert_inertia()
        .component("Parts/Show")
        .equals("part.mpn", MPN)
        .equals("part.manufacturer", MAKER)
        .equals("part.promotion", serde_json::Value::Null)
        .equals("part.package.label", "SOT-23-5")
        .has("part.specifications")
        .load_deferred_groups(&["alternates"])
        .await
        .has_count("alternates.data.alternates", 0)
        .has("alternates.data.not_compared");
}

#[laravel::test]
async fn the_sources_of_a_part_have_their_own_page(app: Application) {
    let (_home, id) = world(&app);

    app.get(format!("/parts/{}/details", id.0))
        .await
        .assert_inertia()
        .component("Parts/Details")
        .equals("part.mpn", MPN);
}

#[laravel::test]
async fn a_missing_footprint_is_made_from_the_package(app: Application) {
    let (_home, id) = world(&app);

    app.post(format!("/parts/{}/models", id.0))
        .json(json!({ "kind": "footprint" }))
        .await
        .assert_ok()
        .assert_json_path("state", "ready");
}

#[laravel::test]
async fn a_symbol_nobody_has_is_explained_without_rule_names(app: Application) {
    let (_home, id) = world(&app);

    app.post(format!("/parts/{}/models", id.0))
        .json(json!({ "kind": "symbol" }))
        .await
        .assert_ok()
        .assert_json_path("state", "impossible")
        .assert_json_path("explanation.datasheet_helps", true)
        .assert_dont_see("@");
}

#[laravel::test]
async fn a_model_must_be_of_a_known_kind(app: Application) {
    let (_home, id) = world(&app);

    app.post(format!("/parts/{}/models", id.0))
        .json(json!({ "kind": "emission" }))
        .await
        .assert_status(422);
}

#[laravel::test]
async fn a_part_downloads_in_a_known_format_only(app: Application) {
    let (_home, id) = world(&app);

    app.get(format!("/parts/{}/download?format=kicad", id.0))
        .await
        .assert_ok()
        .assert_download("AP2112K-3.3TRG1-kicad.zip");
    for format in ["web", "paper", ""] {
        app.get(format!("/parts/{}/download?format={format}", id.0))
            .await
            .assert_not_found();
    }
}

#[laravel::test]
async fn offers_of_distributor_accounts_need_a_login_and_are_never_stored(app: Application) -> laravel::Result<()> {
    let (_home, id) = world(&app);
    let url = format!("/parts/{}/account-offers", id.0);

    app.get(&url).await.assert_redirect_to("/login");

    let user = User::factory().create().await?;
    app.get(&url)
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_header("cache-control", "no-store, private")
        .assert_json_count_at("distributors", 3)
        .assert_json_path("distributors.0.state", "not_connected");

    Ok(())
}

#[laravel::test]
async fn a_parts_list_is_matched_line_by_line(app: Application) -> laravel::Result<()> {
    let _world = world(&app);

    app.post("/lists")
        .form([
            (
                "text",
                "Reference,Quantity,MPN\nU1,1,AP2112K-3.3TRG1\nU2,1,NOPE-1234X\n",
            ),
            ("name", "Board"),
        ])
        .await
        .assert_redirect_contains("/lists/");
    let list = PartsList::query().first_or_fail().await?;

    app.get(format!("/lists/{}?boards=10", list.token))
        .await
        .assert_inertia()
        .component("Lists/Show")
        .equals("list.name", "Board")
        .equals("boards", 10)
        .has_count("lines", 2)
        .equals("lines.0.state", "exact")
        .equals("lines.0.part.mpn", MPN)
        .equals("lines.0.part.footprint.state", "missing")
        .equals("lines.1.state", "none");

    Ok(())
}

#[laravel::test]
async fn a_line_can_be_matched_by_hand_with_a_known_part_only(app: Application) -> laravel::Result<()> {
    let (_home, id) = world(&app);
    app.post("/lists").form([("text", "MPN\nNOPE-1234X\n")]).await;
    let list = PartsList::query().first_or_fail().await?;
    let picks = format!("/lists/{}/picks", list.token);

    app.post(&picks)
        .form([("row", "2"), ("part", "part-999999")])
        .await
        .assert_invalid(&["part"]);
    app.post(&picks)
        .form([("row", "2"), ("part", &id.0)])
        .await
        .assert_redirect();

    app.get(format!("/lists/{}", list.token))
        .await
        .assert_inertia()
        .equals("lines.0.state", "confirmed")
        .equals("lines.0.part.id", &id.0);

    Ok(())
}

#[laravel::test]
async fn a_list_downloads_as_one_library(app: Application) -> laravel::Result<()> {
    let _world = world(&app);
    app.post("/lists")
        .form([("text", "MPN\nAP2112K-3.3TRG1\n"), ("name", "Board")])
        .await;
    let list = PartsList::query().first_or_fail().await?;

    app.get(format!("/lists/{}/download?format=librepcb", list.token))
        .await
        .assert_ok()
        .assert_download("Board-librepcb.zip");

    Ok(())
}

#[laravel::test]
async fn text_without_parts_is_refused(app: Application) {
    let _world = world(&app);

    app.post("/lists")
        .form([("text", " \n ")])
        .await
        .assert_invalid(&["text"]);
}

#[laravel::test]
async fn a_deleted_list_is_gone(app: Application) -> laravel::Result<()> {
    let _world = world(&app);
    app.post("/lists").form([("text", "MPN\nAP2112K-3.3TRG1\n")]).await;
    let list = PartsList::query().first_or_fail().await?;
    let url = format!("/lists/{}", list.token);

    app.delete(&url).await.assert_redirect_to("/lists");
    app.get(&url).await.assert_not_found();

    Ok(())
}
