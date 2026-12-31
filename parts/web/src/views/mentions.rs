//! Numbers only a datasheet names. They are no parts, so every page that would show a part shows the mention.

use serde::Serialize;
use zs_engine::Engine;
use zs_engine::view::{MentionView, SearchQuery};
use zs_model::{Hash, Id};

use super::search::Filters;

/// How many the search names below the parts.
const SHOWN: usize = 8;

#[derive(Debug, Serialize)]
pub struct Mention {
    pub id: Id,
    pub mpn: String,
    pub manufacturer: String,
    /// The part whose datasheet names the number.
    pub named_by: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct MentionPage {
    pub mention: MentionView,
    /// The documents whose licence allows showing them here.
    pub viewable: Vec<Hash>,
}

impl MentionPage {
    pub fn new(engine: &Engine, mention: MentionView) -> MentionPage {
        let viewable = mention
            .named_by
            .iter()
            .map(|named| &named.document)
            .filter(|hash| engine.artifact(hash).is_some_and(|artifact| artifact.viewable))
            .cloned()
            .collect();
        MentionPage { mention, viewable }
    }
}

/// The mentions a search finds, the first few and their number.
pub fn found(engine: &Engine, filters: &Filters) -> (Vec<Mention>, usize) {
    // Without a question they would be a list of numbers nobody asked for. A mention has no models, no stock
    // and no licence, so those filters leave none.
    let asks_for_parts =
        filters.symbol || filters.footprint || filters.body || filters.in_stock || filters.licence.is_some();
    if filters.q.trim().is_empty() || asks_for_parts {
        return (vec![], 0);
    }
    let query = SearchQuery {
        text: filters.q.clone(),
        package: filters.package.clone(),
        limit: usize::MAX,
        ..SearchQuery::default()
    };
    let found: Vec<MentionView> = engine
        .search_mentions(&query)
        .into_iter()
        .filter(|mention| {
            filters
                .manufacturer
                .as_ref()
                .is_none_or(|maker| mention.manufacturer == *maker)
        })
        .collect();
    let total = found.len();
    let shown = found
        .into_iter()
        .take(SHOWN)
        .map(|mention| Mention {
            named_by: mention.named_by.first().map(|named| named.mpn.clone()),
            id: mention.id,
            mpn: mention.number,
            manufacturer: mention.manufacturer,
        })
        .collect();
    (shown, total)
}
