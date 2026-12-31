//! What belongs to one signed-in user: distributor keys and uploaded datasheets.

use app::models::{DistributorAccount, User};
use app::services::part_world::PartWorld;
use laravel::http::client::Attachment;
use laravel::testing::prelude::*;
use zs_connect::providers::{fake::Fake, terms};
use zs_connect::record::Parent;
use zs_connect::{Fact, Record};
use zs_engine::Engine;
use zs_extract::{Extraction, Extractor, Hint, Page, PageText, PinRow};
use zs_identity::mpn_key;
use zs_model::{EntityKind, Id, Key, Value};
use zs_store::{Reads, Store};

const MAKER: &str = "Diodes Incorporated";
const MPN: &str = "AP2112K-3.3TRG1";
const KEY: &str = "a-very-secret-key";

/// Reads the same three pins from every datasheet.
struct Pins;

impl Extractor for Pins {
    fn name(&self) -> &str {
        "pins"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extract(&self, _: &PageText, _: &Hint) -> Result<Extraction, String> {
        let pins = ["VIN", "GND", "VOUT"];
        Ok(Extraction {
            pins: pins
                .iter()
                .zip(1..)
                .map(|(name, number)| PinRow {
                    number: number.to_string(),
                    name: (*name).to_owned(),
                    pin_type: None,
                    description: String::new(),
                    page: 1,
                    bbox: None,
                })
                .collect(),
            ..Extraction::default()
        })
    }
}

fn world(app: &Application) -> Id {
    let mut source = Fake::new("jlcpcb", terms("jlcpcb"));
    source.records = vec![Record {
        key: "C1".into(),
        entity: EntityKind::Orderable,
        label: "C1".into(),
        keys: vec![Key::new("lcsc", "C1")],
        parent: Some(Parent {
            entity: EntityKind::Part,
            keys: vec![mpn_key(MAKER, MPN)],
            label: MPN.into(),
        }),
        facts: vec![
            Fact::parent("mpn", Value::text(MPN)),
            Fact::parent("manufacturer", Value::text(MAKER)),
        ],
        files: vec![],
        links: vec![],
    }];
    let mut engine = Engine::with_providers(Store::memory(), vec![Box::new(source)]).expect("an engine");
    engine.config.pages = |_| {
        Ok(PageText {
            ocr: vec![],
            pages: vec![Page {
                number: 1,
                width: 612.0,
                height: 792.0,
                lines: vec![],
            }],
        })
    };
    engine.config.extractors = std::sync::Arc::new(|| vec![Box::new(Pins)]);
    engine.sync("jlcpcb").expect("the fake source syncs");
    let id = engine.store.lookup(&mpn_key(MAKER, MPN)).expect("the part is known");
    app.swap(PartWorld::new(engine));
    id
}

#[laravel::test]
async fn a_distributor_key_is_kept_encrypted_and_never_shown(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.get("/accounts").await.assert_redirect_to("/login");

    app.post("/accounts/mouser")
        .acting_as(&user)
        .form([("api_key", KEY)])
        .await
        .assert_redirect_to("/accounts");

    let account = DistributorAccount::query().first_or_fail().await?;
    assert_eq!(account.settings.get("MOUSER_API_KEY").map(String::as_str), Some(KEY));
    let plain = json!({ "MOUSER_API_KEY": KEY }).to_string();
    app.assert_database_missing("distributor_accounts", json!({ "settings": plain }))
        .await;
    app.get("/accounts")
        .acting_as(&user)
        .await
        .assert_dont_see(KEY)
        .assert_inertia()
        .component("Accounts/Index")
        .equals("distributors.1.id", "mouser")
        .equals("distributors.1.connected", true);

    Ok(())
}

#[laravel::test]
async fn a_key_belongs_to_the_user_who_entered_it(app: Application) -> laravel::Result<()> {
    let owner = User::factory().create().await?;
    let other = User::factory().create().await?;
    app.post("/accounts/mouser")
        .acting_as(&owner)
        .form([("api_key", KEY)])
        .await;

    app.get("/accounts")
        .acting_as(&other)
        .await
        .assert_inertia()
        .equals("distributors.1.connected", false);
    app.delete("/accounts/mouser").acting_as(&other).await;
    assert_eq!(DistributorAccount::query().count().await?, 1);

    app.delete("/accounts/mouser").acting_as(&owner).await;
    assert_eq!(DistributorAccount::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_distributor_needs_all_of_its_key(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/accounts/digikey")
        .acting_as(&user)
        .form([("client_id", "id")])
        .await
        .assert_invalid(&["client_secret"]);
    app.post("/accounts/element14")
        .acting_as(&user)
        .form([("api_key", KEY), ("store", "shop.example.com")])
        .await
        .assert_invalid(&["store"]);
    app.post("/accounts/ebay")
        .acting_as(&user)
        .form([("api_key", KEY)])
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn an_uploaded_datasheet_gives_its_owner_a_symbol_and_nobody_else(app: Application) -> laravel::Result<()> {
    let id = world(&app);
    let url = format!("/parts/{}", id.0);
    let upload = format!("{url}/datasheets");
    let pdf = || Attachment::from_data("%PDF-1.7 mine", "sheet.pdf");

    app.post(&upload)
        .attach("datasheet", pdf())
        .await
        .assert_redirect_to("/login");

    let owner = User::factory().create().await?;
    app.post(&upload)
        .acting_as(&owner)
        .attach("datasheet", pdf())
        .await
        .assert_redirect();

    let page = app.get(&url).acting_as(&owner).await.assert_inertia();
    page.has_count("part.datasheets", 1)
        .equals("part.datasheets.0.own", true);
    let hash = page
        .prop("part.datasheets.0.hash")
        .and_then(|hash| hash.as_str())
        .expect("a hash")
        .to_owned();
    page.load_deferred_groups(&["models"])
        .await
        .has_count("models.data.bundle.symbols", 1)
        .has_count("models.data.pins", 3);

    let raw = format!("/artifacts/{hash}/raw");
    app.get(&raw)
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_header("cache-control", "private, no-store");
    let other = User::factory().create().await?;
    for guest in [app.get(&raw), app.get(&raw).acting_as(&other)] {
        guest.await.assert_not_found();
    }
    app.get(&url)
        .acting_as(&other)
        .await
        .assert_inertia()
        .has_count("part.datasheets", 0);

    Ok(())
}
