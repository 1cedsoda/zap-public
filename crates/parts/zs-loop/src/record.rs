use crate::replay::without_model;
use std::path::Path;
use zs_connect::http::Https;
use zs_connect::providers::kicad::model_url;
use zs_connect::replay::{Recording, ReplaySet, Request, Unanswered};
use zs_engine::{Engine, providers_over};
use zs_store::{Event, Store};

/// An engine on `home` that answers from the set and asks the live sources only for what it lacks.
pub fn recording_engine(home: &Path, set: &ReplaySet) -> Result<(Engine, Unanswered), String> {
    let unanswered = Unanswered::default();
    let providers = providers_over(&set.upstream(), &|| {
        Box::new(Recording::new(set.clone(), Https::default(), unanswered.clone()))
    });
    let store = Store::open_scratch(home).map_err(|e| e.to_string())?;
    let mut engine = Engine::with_providers(store, providers)?;
    without_model(&mut engine);
    Ok((engine, unanswered))
}

/// Put the documents and models a store already fetched into the set, so recording does not download them
/// again. The answer to a datasheet link is then the PDF itself, not the viewer page LCSC wraps it in; the
/// fetch rule takes either. Returns how many answers were added.
pub fn import_store(engine: &Engine, set: &ReplaySet) -> Result<usize, String> {
    let mut n = 0;
    let log = engine.store.facts().since(0).map_err(|e| e.to_string())?;
    for entry in log {
        let Event::Observed { observation: o } = entry.event else {
            continue;
        };
        let Some(hash) = o.hash() else { continue };
        let Some(url) =
            model_url(&o.locator).or_else(|| o.locator.starts_with("https://").then(|| o.locator.clone()))
        else {
            continue;
        };
        let r = Request::get(&url);
        if !set.contains(&r) {
            let bytes = engine.store.read_artifact(hash).map_err(|e| e.to_string())?;
            set.put(&r, Ok(&bytes), "store")?;
            n += 1;
        }
    }
    Ok(n)
}
