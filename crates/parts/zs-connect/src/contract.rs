//! The contract suite every provider passes (`docs/parts/05-connections.typ`). It checks what the core relies
//! on, not what a source contains.

use crate::{Capability, ConnectError, ListScope, Offer, Provider, Record};
use std::collections::HashSet;

/// Run the contract on a provider with a scope that yields records. Returns every violation found.
pub fn check(p: &mut dyn Provider, scope: &ListScope) -> Vec<String> {
    let mut v = Vec::new();
    let d = p.descriptor();
    if d.id.is_empty() {
        v.push("descriptor has no id".into());
    }
    if d.terms.connection != d.id && d.terms.connection != "manufacturer" {
        v.push(format!(
            "terms record {} is not for connection {}",
            d.terms.connection, d.id
        ));
    }
    if !(0.0..=1.0).contains(&d.trust) {
        v.push(format!("trust {} out of [0, 1]", d.trust));
    }
    if !d.terms.licence.may_store() {
        live_only(p, scope, &mut v);
        return v;
    }
    if !d.capabilities.contains(&Capability::List) {
        v.push("a connection whose data may be stored lists".into());
    }
    let first = match p.list(scope) {
        Ok(r) => r,
        Err(e) => {
            v.push(format!("list failed: {e}"));
            return v;
        }
    };
    if first.is_empty() {
        v.push("list returned nothing for a scope that should match".into());
    }
    let mut keys = HashSet::new();
    for r in &first {
        if !keys.insert(r.key.clone()) {
            v.push(format!("duplicate record key {}", r.key));
        }
        record(r, &mut v);
    }
    match p.list(scope) {
        Ok(second) => {
            let a: Vec<_> = first.iter().map(|r| (r.key.clone(), r.fingerprint())).collect();
            let b: Vec<_> = second.iter().map(|r| (r.key.clone(), r.fingerprint())).collect();
            if a != b && !matches!(d.latency, crate::Latency::Online) {
                v.push("two lists of an offline source differ".into());
            }
        }
        Err(e) => v.push(format!("second list failed: {e}")),
    }
    if let Some(r) = first.first() {
        match p.fetch(&r.key) {
            Ok(Some(f)) if f.key != r.key => v.push("fetch returned another record".into()),
            Ok(_) => {}
            Err(crate::ConnectError::Unsupported { .. }) if !d.capabilities.contains(&Capability::Fetch) => {}
            Err(e) => v.push(format!("fetch failed: {e}")),
        }
    }
    v
}

fn record(r: &Record, v: &mut Vec<String>) {
    if r.key.is_empty() {
        v.push("record without key".into());
    }
    if r.keys.is_empty() {
        v.push(format!("{}: record names no identity key", r.key));
    }
    for k in &r.keys {
        if k.value.trim() != k.value || k.value.is_empty() {
            v.push(format!("{}: key {k} not normalized", r.key));
        }
    }
    for f in &r.facts {
        if !zs_schema::is_known(&f.property) {
            v.push(format!(
                "{}: property {:?} is neither registered nor a free attribute",
                r.key, f.property
            ));
        }
    }
    for f in &r.files {
        if f.bytes.is_none() && f.locator.is_none() {
            v.push(format!(
                "{}: file {} has neither bytes nor locator",
                r.key, f.name
            ));
        }
    }
}

/// A source whose terms forbid storing: it must refuse everything the engine would write to its log, and
/// answer offers by manufacturer part number (the scope's keywords) and by its own SKU.
fn live_only(p: &mut dyn Provider, scope: &ListScope, v: &mut Vec<String>) {
    let d = p.descriptor();
    if d.capabilities.contains(&Capability::List) || d.capabilities.contains(&Capability::Fetch) {
        v.push("terms forbid storing, but it declares list or fetch".into());
    }
    if !d.capabilities.contains(&Capability::Offers) {
        v.push("a live-only connection has offers".into());
    }
    let refuses = |r: Result<bool, ConnectError>| matches!(r, Err(ConnectError::Unsupported { .. }));
    if !refuses(p.list(scope).map(|_| true)) {
        v.push("terms forbid storing, but list answers".into());
    }
    let mut seen = false;
    for number in &scope.keywords {
        let offers = match p.offers_for(number) {
            Ok(o) => o,
            Err(e) => {
                v.push(format!("offers for {number} failed: {e}"));
                continue;
            }
        };
        for o in &offers {
            seen = true;
            offer(o, &d.id, v);
            if !refuses(p.fetch(&o.sku).map(|_| true)) {
                v.push("terms forbid storing, but fetch answers".into());
            }
        }
        let Some(first) = offers.first() else {
            continue;
        };
        match p.offers(&first.sku) {
            Ok(o) if o.iter().any(|x| x.sku == first.sku) => {}
            Ok(_) => v.push(format!("{}: not found by its own SKU", first.sku)),
            Err(e) => v.push(format!("offers {} failed: {e}", first.sku)),
        }
        match p.view(&first.sku) {
            Ok(Some(r)) => record(&r, v),
            Ok(None) => v.push(format!("{}: no record to view", first.sku)),
            Err(e) => v.push(format!("view {} failed: {e}", first.sku)),
        }
    }
    if !seen {
        v.push("no offers for a scope that should match".into());
    }
}

fn offer(o: &Offer, connection: &str, v: &mut Vec<String>) {
    let mut wrong = |what: &str| v.push(format!("offer {}: {what}", o.sku));
    if o.connection != connection {
        wrong("names another connection");
    }
    if o.sku.is_empty() || o.mpn.is_empty() {
        wrong("without SKU or part number");
    }
    if o.moq == 0 || o.order_multiple == Some(0) {
        wrong("a quantity of zero");
    }
    if !o.price_breaks.is_empty() && o.currency.len() != 3 {
        wrong("prices without an ISO currency");
    }
    if o.price_breaks
        .iter()
        .any(|b| !b.unit_price.is_finite() || b.unit_price < 0.0)
    {
        wrong("a price that is not one");
    }
    if o.fetched_at == zs_model::Time::default() {
        wrong("without the time it was fetched");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Recorded;
    use crate::providers::{jlcpcb, terms};
    use crate::record::Fact;
    use zs_model::{EntityKind, Key, Value};

    #[test]
    fn fake_source_passes() {
        let mut f = crate::providers::fake::Fake::new("fake", {
            let mut t = terms("other");
            t.connection = "fake".into();
            t
        });
        f.records.push(crate::Record {
            key: "F1".into(),
            entity: EntityKind::Part,
            label: "F1".into(),
            keys: vec![Key::new("mpn", "acme/F1")],
            parent: None,
            facts: vec![Fact::own("description", Value::text("a part"))],
            files: vec![],
            links: vec![],
        });
        assert_eq!(check(&mut f, &ListScope::default()), Vec::<String>::new());
    }

    #[test]
    fn jlcpcb_passes_on_a_recorded_answer() {
        let body = include_str!("../tests/fixtures/jlcpcb-ap2112.json");
        let mut t = Recorded::default();
        t.answers.insert(
            Recorded::post_key(jlcpcb::URL, &jlcpcb::request("AP2112K-3.3", 1, 5)),
            body.as_bytes().to_vec(),
        );
        t.answers.insert(
            Recorded::post_key(jlcpcb::URL, &jlcpcb::request("C51118", 1, 10)),
            body.as_bytes().to_vec(),
        );
        let mut p = jlcpcb::Jlcpcb { transport: t };
        let scope = ListScope {
            keywords: vec!["AP2112K-3.3".into()],
            per_keyword: 5,
            ..Default::default()
        };
        assert_eq!(check(&mut p, &scope), Vec::<String>::new());
        let r = p.fetch("C51118").unwrap().unwrap();
        assert!(
            r.facts.iter().any(|f| f.property == "output_voltage.nominal"
                && f.value == Value::qty(3.3, zs_model::Unit::Volt))
        );
        assert_eq!(r.links[0].keys[0].namespace, "outline");
        assert!(r.links[0].keys.contains(&Key::new("package", "SOT-23-5")));
    }
}
