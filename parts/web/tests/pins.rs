//! Pins that were read too uncertainly wait on the page of the part and in the review for a person.

use std::sync::Arc;

use app::services::part_world::PartWorld;
use laravel::testing::prelude::*;
use zs_connect::providers::{fake::Fake, terms};
use zs_connect::record::Parent;
use zs_connect::{Fact, FileRef, Record, Target};
use zs_engine::Engine;
use zs_extract::confidence::{Judged, PINS};
use zs_extract::{Extraction, Extractor, Hint, Page, PageText, PinRow};
use zs_identity::mpn_key;
use zs_model::{ArtifactKind, EntityKind, Id, Key, Value};
use zs_store::Store;

const MAKER: &str = "Diodes Incorporated";
const MPN: &str = "AP2112K-3.3TRG1";
const PROPOSAL: &str = "pin_table.proposal";

/// Reads three pins and is not sure of them.
struct Doubtful;

impl Extractor for Doubtful {
    fn name(&self) -> &str {
        "doubtful"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extract(&self, _: &PageText, _: &Hint) -> Result<Extraction, String> {
        let judged = Judged {
            confidence: 0.4,
            facts: [("complete".to_owned(), 0.0)].into(),
        };
        Ok(Extraction {
            pins: ["VIN", "GND", "VOUT"]
                .iter()
                .zip(1..)
                .map(|(name, number)| PinRow {
                    number: number.to_string(),
                    name: (*name).to_owned(),
                    pin_type: None,
                    description: String::new(),
                    page: 3,
                    bbox: None,
                })
                .collect(),
            judged: [(PINS.to_owned(), judged)].into(),
            ..Extraction::default()
        })
    }
}

fn pages(_: &[u8]) -> Result<PageText, String> {
    Ok(PageText {
        ocr: vec![],
        pages: vec![Page {
            number: 3,
            width: 612.0,
            height: 792.0,
            lines: vec![],
        }],
    })
}

/// Points the app at a world with one part whose datasheet has been read.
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

    let mut engine = Engine::with_providers(Store::memory(), vec![Box::new(source)]).expect("an engine");
    engine.config.pages = pages;
    engine.config.extractors = Arc::new(|| vec![Box::new(Doubtful) as Box<dyn Extractor>]);
    engine.sync("jlcpcb").expect("the fake source syncs");
    engine.need_all(&[ArtifactKind::PinTable], true, |_, _, _| {});
    let id = engine.search(&Default::default()).pop().expect("the part").id;
    app.swap(PartWorld::new(engine));
    id
}

async fn claim(app: &Application, id: &Id) -> String {
    app.get(format!("/parts/{}", id.0))
        .await
        .assert_inertia()
        .prop("part.pin_proposal.claim")
        .expect("a proposal")
        .to_string()
}

#[laravel::test]
async fn uncertain_pins_are_a_proposal_and_no_pinout(app: Application) {
    let id = world(&app);

    let page = app.get(format!("/parts/{}", id.0)).await.assert_inertia();
    page.has_count("part.pin_proposal.rows", 3)
        .equals("part.pin_proposal.page", 3)
        .has_count("part.specifications", 0);
    page.load_deferred_groups(&["models"])
        .await
        .has_count("models.data.pins", 0)
        .has_count("models.data.bundle.symbols", 0);

    app.post(format!("/parts/{}/models", id.0))
        .json(json!({ "kind": "symbol" }))
        .await
        .assert_ok()
        .assert_json_path("state", "impossible")
        .assert_json_path("explanation.pins_to_confirm", true);

    app.get("/review")
        .await
        .assert_inertia()
        .has_count(&format!("pins.{}.rows", id.0), 3);
}

#[laravel::test]
async fn corrected_pins_give_the_symbol(app: Application) {
    let id = world(&app);
    let claim = claim(&app, &id).await;
    let row = |number: &str, name: &str| json!({ "number": number, "name": name, "pin_type": null, "description": "", "page": 3, "bbox": null });
    let send = |rows: serde_json::Value| {
        let value = json!({ "type": "json", "json": { "rows": rows } }).to_string();
        app.post("/review").form([
            ("subject", id.0.clone()),
            ("property", PROPOSAL.to_owned()),
            ("action", "correct".to_owned()),
            ("claim", claim.clone()),
            ("value", value),
            ("reason", "compared with page 3".to_owned()),
        ])
    };

    send(json!([row("1", "VIN"), row("1", "GND")]))
        .await
        .assert_invalid(&["reason"]);
    send(json!([row("1", "VIN"), row("2", "GND"), row("3", "EN")]))
        .await
        .assert_redirect();

    app.post(format!("/parts/{}/models", id.0))
        .json(json!({ "kind": "symbol" }))
        .await
        .assert_ok()
        .assert_json_path("state", "ready");
    let page = app.get(format!("/parts/{}", id.0)).await.assert_inertia();
    page.equals("part.pin_proposal", serde_json::Value::Null);
    page.load_deferred_groups(&["models"])
        .await
        .equals("models.data.pins.2.name", "EN");
}

#[laravel::test]
async fn rejected_pins_are_gone(app: Application) {
    let id = world(&app);
    let claim = claim(&app, &id).await;

    app.post("/review")
        .form([
            ("subject", id.0.as_str()),
            ("property", PROPOSAL),
            ("action", "reject"),
            ("claim", claim.as_str()),
            ("reason", "the pins of another package"),
        ])
        .await
        .assert_redirect();

    app.post(format!("/parts/{}/models", id.0))
        .json(json!({ "kind": "symbol" }))
        .await
        .assert_ok()
        .assert_json_path("state", "impossible")
        .assert_json_path("explanation.pins_to_confirm", false);
}
