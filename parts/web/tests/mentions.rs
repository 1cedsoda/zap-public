//! A number that only a datasheet names has a page of its own and is a part nowhere.

use std::sync::Arc;

use app::services::part_world::PartWorld;
use laravel::testing::prelude::*;
use zs_connect::providers::{fake::Fake, terms};
use zs_connect::record::{Offer, Parent};
use zs_connect::{Fact, FileRef, Record, Target};
use zs_engine::Engine;
use zs_extract::{Extraction, Extractor, Hint, OrderRow, Page, PageText};
use zs_identity::mpn_key;
use zs_model::{ArtifactKind, EntityKind, Id, Key, Value};
use zs_store::Store;

const MAKER: &str = "Diodes Incorporated";
const MPN: &str = "AP2112K-3.3TRG1";
const NAMED: &str = "AP2112K-1.8TRG1";

/// Every datasheet names the same second number.
struct Table;

impl Extractor for Table {
    fn name(&self) -> &str {
        "table"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extract(&self, _: &PageText, _: &Hint) -> Result<Extraction, String> {
        Ok(Extraction {
            ordering: vec![OrderRow {
                mpn: NAMED.into(),
                package: "SOT-25".into(),
                page: 7,
                bbox: None,
                text: format!("{NAMED} SOT-25"),
            }],
            ..Extraction::default()
        })
    }
}

fn pages(_: &[u8]) -> Result<PageText, String> {
    Ok(PageText {
        ocr: vec![],
        pages: vec![Page {
            number: 7,
            width: 612.0,
            height: 792.0,
            lines: vec![],
        }],
    })
}

/// Points the app at a world with one part whose datasheet names another number.
fn world(app: &Application, offers: Vec<Offer>) -> Id {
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
        files: vec![FileRef {
            kind: ArtifactKind::Document,
            name: "C1.pdf".into(),
            media_type: "application/pdf".into(),
            target: Target::Parent,
            bytes: None,
            locator: Some("C1.pdf".into()),
            upstream: None,
        }],
        links: vec![],
    }];
    source.documents.insert("C1.pdf".into(), b"%PDF-1.7".to_vec());
    for offer in offers {
        source.offers.insert(offer.sku.clone(), vec![offer]);
    }

    let mut engine = Engine::with_providers(Store::memory(), vec![Box::new(source)]).expect("an engine");
    engine.config.pages = pages;
    engine.config.extractors = Arc::new(|| vec![Box::new(Table) as Box<dyn Extractor>]);
    engine.sync("jlcpcb").expect("the fake source syncs");
    engine.need_all(&[ArtifactKind::PinTable], true, |_, _, _| {});
    let mention = engine.find_mentions(NAMED).pop().expect("the datasheet names it");
    app.swap(PartWorld::new(engine));
    mention.id
}

async fn decide(app: &Application, id: &Id, action: &str) {
    app.post("/review")
        .form([
            ("subject", id.0.as_str()),
            ("property", "mention"),
            ("action", action),
            ("reason", "asked the manufacturer"),
        ])
        .await
        .assert_redirect();
}

#[laravel::test]
async fn the_search_lists_a_mention_below_the_parts(app: Application) {
    let id = world(&app, vec![]);

    app.get("/parts?q=ap2112k")
        .await
        .assert_inertia()
        .equals("results.total", 1)
        .equals("results.rows.0.mpn", MPN)
        .equals("results.mentions_total", 1)
        .equals("results.mentions.0.id", &id.0)
        .equals("results.mentions.0.named_by", MPN);
    for q in ["/parts", "/parts?q=ap2112k&footprint=true"] {
        app.get(q).await.assert_inertia().equals("results.mentions_total", 0);
    }
}

#[laravel::test]
async fn a_mention_says_where_it_is_named_and_is_no_part(app: Application) {
    let id = world(&app, vec![]);

    app.get(format!("/parts/{id}"))
        .await
        .assert_redirect_to(format!("/mentions/{id}"));
    app.get(format!("/mentions/{id}"))
        .await
        .assert_inertia()
        .component("Mentions/Show")
        .equals("page.mention.number", NAMED)
        .equals("page.mention.verdict", "plausible")
        .equals("page.mention.named_by.0.page", 7)
        .equals("page.mention.named_by.0.mpn", MPN);
    app.get(format!("/need?part={id}&kind=footprint"))
        .await
        .assert_inertia()
        .equals("answer.answer", "impossible")
        .equals("label", NAMED);
    app.post(format!("/parts/{id}/models"))
        .json(json!({ "kind": "footprint" }))
        .await
        .assert_ok()
        .assert_json_path("state", "impossible")
        .assert_see("page 7, not confirmed");
}

#[laravel::test]
async fn a_confirmed_mention_becomes_a_part_that_says_why(app: Application) {
    let id = world(&app, vec![]);

    decide(&app, &id, "accept").await;

    app.get(format!("/mentions/{id}"))
        .await
        .assert_redirect_to(format!("/parts/{id}"));
    app.get(format!("/parts/{id}"))
        .await
        .assert_inertia()
        .component("Parts/Show")
        .equals("part.mpn", NAMED)
        .equals("part.promotion.by", "review")
        .equals("part.promotion.reason", "asked the manufacturer");
}

#[laravel::test]
async fn a_rejected_mention_leaves_the_search_but_keeps_its_page(app: Application) {
    let id = world(&app, vec![]);

    decide(&app, &id, "reject").await;

    app.get("/parts?q=ap2112k")
        .await
        .assert_inertia()
        .equals("results.mentions_total", 0);
    app.get(format!("/mentions/{id}"))
        .await
        .assert_inertia()
        .equals("page.mention.verdict", "rejected")
        .equals("page.mention.reason", "asked the manufacturer");
}

#[laravel::test]
async fn a_distributor_that_offers_the_number_makes_it_a_part(app: Application) {
    let mut offer = Offer::new("jlcpcb", "C2", MAKER, NAMED);
    offer.stock = 10;
    let id = world(&app, vec![offer]);

    app.post(format!("/mentions/{id}/look-up"))
        .await
        .assert_redirect_to(format!("/parts/{id}"));
    app.get(format!("/parts/{id}"))
        .await
        .assert_inertia()
        .equals("part.promotion.by", "offer");
}

#[laravel::test]
async fn a_number_no_distributor_has_stays_a_mention(app: Application) {
    let id = world(&app, vec![]);

    app.post(format!("/mentions/{id}/look-up"))
        .await
        .assert_redirect_to(format!("/mentions/{id}"));
    app.get(format!("/mentions/{id}"))
        .await
        .assert_inertia()
        .component("Mentions/Show");
}
