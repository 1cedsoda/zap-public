//! The gate on a small set of made-up answers: equal code gives equal metrics, and a generator that stops
//! drawing one package is caught by name.

use std::path::Path;
use std::sync::Arc;
use zs_connect::providers::jlcpcb;
use zs_connect::replay::{ReplaySet, Request};
use zs_derive::{Content, Cost, Failure, Output, Plan, Received, Rule, View};
use zs_engine::{Engine, Seeds};
use zs_loop::{Accepted, Metrics, Rules, Verdict, compare, replay_engine, run};
use zs_model::{ArtifactKind, Hash, Id};

const PARTS: [(&str, &str, &str); 4] = [
    ("C1", "LDO-33", "SOT-23-5"),
    ("C2", "AMP-1", "SOIC-8"),
    ("C3", "AMP-2", "SOIC-8"),
    ("C4", "LOGIC-1", "TSSOP-16"),
];

fn item(code: &str, mpn: &str, package: &str) -> serde_json::Value {
    serde_json::json!({
        "componentCode": code, "componentModelEn": mpn, "componentBrandEn": "Example Semi",
        "componentSpecificationEn": package, "componentTypeEn": "Operational Amplifier",
        "componentLibraryType": "base", "stockCount": 10, "minPurchaseNum": 1,
        "componentPrices": [{ "startNumber": 1, "productPrice": 0.1 }],
    })
}

fn fixture(dir: &Path) -> ReplaySet {
    let set = ReplaySet::create(dir).unwrap();
    let list: Vec<_> = PARTS.iter().map(|(c, m, p)| item(c, m, p)).collect();
    let answer = serde_json::json!({ "code": 200, "data": { "componentPageInfo": { "list": list } } });
    let r = Request::post(jlcpcb::URL, &jlcpcb::request("all", 1, 9));
    set.put(&r, Ok(answer.to_string().as_bytes()), "made up").unwrap();
    set
}

fn measure(set: &ReplaySet, change: impl FnOnce(&mut Engine)) -> Metrics {
    let home = tempfile::tempdir().unwrap();
    let (mut engine, unanswered) = replay_engine(home.path(), set).unwrap();
    engine.config.seeds =
        Seeds::parse("[connections.jlcpcb]\nper_keyword = 9\nkeywords = [\"all\"]\n").unwrap();
    change(&mut engine);
    let m = run(&mut engine, &home.path().join("mirror"), &|_| {}).unwrap();
    assert!(unanswered.list().is_empty(), "{:?}", unanswered.list());
    m
}

fn rules() -> Rules {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../parts/data/loop/tolerances.toml");
    Rules::load(&file).unwrap()
}

/// The footprint generator, except that it gives up on whatever has eight pads in two rows of 1.27 mm.
struct RefusesSoic(Box<dyn Rule>);

impl Rule for RefusesSoic {
    fn id(&self) -> &str {
        self.0.id()
    }
    fn version(&self) -> u32 {
        self.0.version()
    }
    fn output(&self) -> ArtifactKind {
        self.0.output()
    }
    fn cost(&self) -> Cost {
        self.0.cost()
    }
    fn degraded(&self) -> bool {
        self.0.degraded()
    }
    fn priority(&self) -> i32 {
        self.0.priority()
    }
    fn states_claims(&self) -> bool {
        self.0.states_claims()
    }
    fn receive(&self, locator: &str, bytes: &[u8]) -> Received {
        self.0.receive(locator, bytes)
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan {
        self.0.plan(view, subject)
    }
    fn run(&self, view: &View, subject: &Id, inputs: &[Hash]) -> Result<Output, Failure> {
        let out = self.0.run(view, subject, inputs)?;
        let Content::Bytes(bytes) = &out.content else {
            panic!("a generated footprint is no recorded file");
        };
        let fp: zs_ir::Footprint = serde_json::from_slice(bytes).unwrap();
        if fp.name.contains("SOIC") {
            return Err("no generator for SOIC".into());
        }
        Ok(out)
    }
}

#[test]
fn a_generator_that_refuses_soic_fails_the_gate() {
    let dir = tempfile::tempdir().unwrap();
    let set = fixture(dir.path());
    let base = measure(&set, |_| {}).without_timings();
    assert_eq!(base.parts.len(), PARTS.len());
    for (_, mpn, _) in PARTS {
        let name = format!("example-semi/{}", mpn.to_lowercase());
        let part = base.parts.iter().find(|(k, _)| k.to_lowercase() == name);
        let part = part.unwrap_or_else(|| panic!("{name} in {:?}", base.parts.keys()));
        assert_eq!(part.1.answers["footprint"].answer, "ready", "{name}");
    }

    let same = compare(&base, &measure(&set, |_| {}), &rules(), &Accepted::default());
    assert!(same.findings.is_empty(), "{}", same.to_text());

    let broken = measure(&set, |e| {
        e.config.adjust_rules = Arc::new(|rules| {
            rules
                .into_iter()
                .map(|r| match r.id() {
                    "generate.footprint" => Box::new(RefusesSoic(r)) as Box<dyn Rule>,
                    _ => r,
                })
                .collect()
        });
    });
    let c = compare(&base, &broken, &rules(), &Accepted::default());
    assert!(c.failed());
    let named: Vec<&str> = c
        .of(Verdict::Regression)
        .filter(|f| f.id.starts_with("answer:footprint:"))
        .map(|f| f.id.rsplit('/').next().unwrap())
        .collect();
    assert_eq!(named.len(), 2, "{}", c.to_text());
    assert!(named.iter().all(|n| n.to_lowercase().starts_with("amp-")));
}

#[test]
fn a_request_the_set_does_not_know_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let set = fixture(dir.path());
    let home = tempfile::tempdir().unwrap();
    let (mut engine, unanswered) = replay_engine(home.path(), &set).unwrap();
    engine.config.seeds =
        Seeds::parse("[connections.jlcpcb]\nper_keyword = 9\nkeywords = [\"other\"]\n").unwrap();
    assert!(run(&mut engine, &home.path().join("mirror"), &|_| {}).is_err());
    assert_eq!(unanswered.list().len(), 1);
}
