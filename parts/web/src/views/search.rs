use serde::Serialize;
use zs_engine::Engine;
use zs_engine::view::{BestOffer, PartHit, SearchQuery};
use zs_model::{Hash, Id};

use super::mentions::{self, Mention};

pub const PER_PAGE: usize = 25;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Filters {
    pub q: String,
    pub symbol: bool,
    pub footprint: bool,
    pub body: bool,
    pub in_stock: bool,
    pub manufacturer: Option<String>,
    pub package: Option<String>,
    pub licence: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SearchPage {
    pub filters: Filters,
    pub rows: Vec<PartRow>,
    pub total: usize,
    pub page: usize,
    pub pages: usize,
    /// Numbers named only in a datasheet: not parts yet.
    pub mentions: Vec<Mention>,
    pub mentions_total: usize,
    pub facets: Facets,
}

/// Values to filter by, counted over the results of all other filters.
#[derive(Debug, Default, Serialize)]
pub struct Facets {
    pub manufacturers: Vec<Facet>,
    pub packages: Vec<Facet>,
}

#[derive(Debug, Serialize)]
pub struct Facet {
    pub value: String,
    pub count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    /// A person confirmed a value, and nothing contradicts it.
    Reviewed,
    /// The automatic checks passed, and the sources agree.
    Checked,
    /// A check of the quality card failed.
    Failed,
    /// Sources disagree about a value.
    Conflicting,
    Unchecked,
}

#[derive(Debug, Serialize)]
pub struct Thumbnails {
    pub symbol: Option<Hash>,
    pub footprint: Option<Hash>,
    pub body: Option<Hash>,
}

#[derive(Debug, Serialize)]
pub struct PartRow {
    pub id: Id,
    pub mpn: String,
    pub manufacturer: String,
    pub description: String,
    pub package: Option<String>,
    pub category: Option<String>,
    pub models: Thumbnails,
    pub quality: Quality,
    pub stock: Option<i64>,
    pub best_offer: Option<BestOffer>,
}

impl Quality {
    pub fn of(hit: &PartHit) -> Quality {
        match hit.verification.as_str() {
            _ if hit.checks_failed > 0 => Quality::Failed,
            _ if hit.open_conflicts > 0 => Quality::Conflicting,
            "verified" => Quality::Reviewed,
            "checked" => Quality::Checked,
            _ => Quality::Unchecked,
        }
    }
}

impl Thumbnails {
    pub fn of(hit: &PartHit) -> Thumbnails {
        Thumbnails {
            symbol: hit.symbol.clone(),
            footprint: hit.footprint.clone(),
            body: hit.body.clone(),
        }
    }
}

impl From<PartHit> for PartRow {
    fn from(hit: PartHit) -> PartRow {
        PartRow {
            models: Thumbnails::of(&hit),
            quality: Quality::of(&hit),
            id: hit.id,
            mpn: hit.mpn,
            manufacturer: hit.manufacturer,
            description: hit.description,
            package: hit.package,
            category: hit.category,
            stock: hit.stock,
            best_offer: hit.best_offer,
        }
    }
}

pub fn search(engine: &Engine, filters: Filters, page: usize) -> Result<SearchPage, String> {
    let query = |page: usize| SearchQuery {
        text: filters.q.clone(),
        licence_class: filters.licence.clone(),
        in_stock: filters.in_stock,
        manufacturer: filters.manufacturer.clone(),
        package: filters.package.clone(),
        has_symbol: filters.symbol,
        has_footprint: filters.footprint,
        has_body: filters.body,
        limit: PER_PAGE,
        offset: (page - 1) * PER_PAGE,
        ..SearchQuery::default()
    };
    let mut page = page.max(1);
    let mut found = engine.search_page(&query(page))?;
    let pages = found.total.div_ceil(PER_PAGE).max(1);
    // A link to a page that filters have since emptied shows the last one there is.
    if page > pages {
        page = pages;
        found = engine.search_page(&query(page))?;
    }
    let mut facet = |name: &str| -> Vec<Facet> {
        found
            .facets
            .remove(name)
            .unwrap_or_default()
            .into_iter()
            .filter(|(value, _)| !value.is_empty())
            .map(|(value, count)| Facet { value, count })
            .collect()
    };
    let facets = Facets {
        manufacturers: facet("maker"),
        packages: facet("package"),
    };
    let (mentions, mentions_total) = mentions::found(engine, &filters);

    Ok(SearchPage {
        rows: found.hits.into_iter().map(PartRow::from).collect(),
        total: found.total,
        page,
        pages,
        mentions,
        mentions_total,
        facets,
        filters,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_with_a_failed_check_is_not_called_checked() {
        let mut hit = PartHit {
            id: Id("part_1".into()),
            mpn: "X".into(),
            manufacturer: "Y".into(),
            description: String::new(),
            package: None,
            category: None,
            sources: vec![],
            orderables: vec![],
            stock: None,
            verification: "checked".into(),
            open_conflicts: 0,
            symbol: None,
            footprint: None,
            body: None,
            best_offer: None,
            licence_classes: vec![],
            checks_failed: 0,
        };
        assert_eq!(Quality::of(&hit), Quality::Checked);

        hit.checks_failed = 1;
        assert_eq!(Quality::of(&hit), Quality::Failed);
        hit.verification = "verified".into();
        assert_eq!(Quality::of(&hit), Quality::Failed);
    }
}
