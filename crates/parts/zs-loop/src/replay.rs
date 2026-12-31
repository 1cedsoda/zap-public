use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use zs_connect::replay::{Replay, ReplaySet, Unanswered};
use zs_engine::{Engine, providers_over};
use zs_extract::PageText;
use zs_model::Hash;
use zs_store::Store;

/// An engine on `home` that sees only the recorded answers.
pub fn replay_engine(home: &Path, set: &ReplaySet) -> Result<(Engine, Unanswered), String> {
    let unanswered = Unanswered::default();
    let providers = providers_over(&set.upstream(), &|| {
        Box::new(Replay {
            set: set.clone(),
            unanswered: unanswered.clone(),
        })
    });
    let store = Store::open_scratch(home).map_err(|e| e.to_string())?;
    let mut engine = Engine::with_providers(store, providers)?;
    without_model(&mut engine);
    engine.config.pages = pages;
    Ok((engine, unanswered))
}

/// A language model answers differently every time and over the network, so it has no place in a replay
/// even when the caller's environment configures one.
pub(crate) fn without_model(engine: &mut Engine) {
    engine.config.extractors = Arc::new(|| {
        zs_extract::extractors()
            .into_iter()
            .filter(|e| e.name() != "model")
            .collect()
    });
}

type Pages = Result<PageText, String>;

/// Page text by document hash, for this process. Reading a PDF is a pure function of its bytes and the
/// longest job of all; the pass without the cache need not prove it a second time, since every run is
/// compared with a baseline another process made. A static, because the engine takes a plain function.
fn pages(pdf: &[u8]) -> Pages {
    static READ: OnceLock<Mutex<HashMap<Hash, Pages>>> = OnceLock::new();
    let read = READ.get_or_init(Mutex::default);
    let hash = Hash::of(pdf);
    let lock = || read.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = lock().get(&hash) {
        return known.clone();
    }
    let text = zs_extract::pages(pdf);
    lock().insert(hash, text.clone());
    text
}
