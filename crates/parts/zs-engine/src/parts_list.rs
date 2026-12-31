//! Parts lists over the part world: `zs-bom` reads and prices them, this gives it parts, offers and models.

use crate::util::err;
use crate::view::{ListView, OfferAnswer, OfferState, OfferView, PartHit};
use crate::{Engine, Result};
use std::collections::BTreeMap;
use zs_bom::{BomLine, CadKind, CadModels, CadState, Candidate, Match, Options};
use zs_connect::{Offer, PriceBreak};
use zs_derive::{Answer, joined};
use zs_identity::{base_mpn, mpn};
use zs_model::{ArtifactKind as K, Id};
use zs_store::{IndexQuery, Reads};

/// Matches a person confirmed: row of the list to part.
pub type Picks = BTreeMap<u64, Id>;

/// Parts looked at for one number; more than this share a prefix, not a number.
const FOUND: usize = 100;

struct Parts<'a>(&'a Engine);

impl Parts<'_> {
    fn hits(&self, text: String, source: Option<&str>) -> Vec<PartHit> {
        let q = IndexQuery {
            text,
            source: source.map(str::to_owned),
            limit: FOUND,
            ..IndexQuery::default()
        };
        let page = self.0.indexed(&q).unwrap_or_default();
        page.hits
            .into_iter()
            .filter_map(|h| serde_json::from_value(h).ok())
            .collect()
    }
}

fn candidate(h: &PartHit) -> Candidate {
    Candidate {
        part: h.id.0.clone(),
        mpn: h.mpn.clone(),
        manufacturer: h.manufacturer.clone(),
    }
}

impl zs_bom::Catalogue for Parts<'_> {
    fn by_number(&self, number: &str) -> Vec<Candidate> {
        let (exact, base) = (mpn(number), base_mpn(number));
        if base.is_empty() {
            return vec![];
        }
        let mut out: Vec<Candidate> = Vec::new();
        // The index finds a number by a piece of it, so the base finds every packaging of it. The number
        // itself is asked for as well, since a short base may have too many others in front.
        for text in [exact.clone(), base.clone()] {
            for h in self.hits(text, None) {
                let same = mpn(&h.mpn) == exact || base_mpn(&h.mpn) == base;
                let c = candidate(&h);
                if same && !out.contains(&c) {
                    out.push(c);
                }
            }
        }
        out
    }

    fn by_sku(&self, connection: &str, sku: &str) -> Option<Candidate> {
        self.hits(sku.to_owned(), Some(connection))
            .iter()
            .find(|h| h.orderables.iter().any(|o| o.eq_ignore_ascii_case(sku)))
            .map(candidate)
    }
}

struct Models<'a>(&'a Engine);

impl CadModels for Models<'_> {
    fn state(&self, part: &Candidate, kind: CadKind) -> CadState {
        let kind = match kind {
            CadKind::Symbol => K::Symbol,
            CadKind::Footprint => K::Footprint,
            CadKind::Model3d => K::Body,
        };
        match self.0.cached(&Id(part.part.clone()), kind) {
            Some(Answer::Ready { .. } | Answer::Degraded { .. }) => CadState::Available,
            Some(Answer::Impossible { reasons }) => CadState::Impossible {
                reason: joined(&reasons),
            },
            _ => CadState::Missing,
        }
    }
}

struct Asked(BTreeMap<String, Vec<Offer>>);

impl zs_bom::Offers for Asked {
    fn offers(&self, part: &Candidate) -> Vec<Offer> {
        self.0.get(&part.part).cloned().unwrap_or_default()
    }
}

fn offer(v: &OfferView) -> Offer {
    let mut o = Offer::new(&v.connection, &v.sku, &v.manufacturer, &v.mpn);
    o.stock = v.stock;
    o.moq = v.moq;
    o.order_multiple = v.order_multiple;
    o.max_quantity = v.max_quantity;
    o.currency = v.currency.clone();
    o.tax = v.tax;
    o.price_breaks = v
        .price_breaks
        .iter()
        .map(|(quantity, unit_price)| PriceBreak {
            quantity: *quantity,
            unit_price: *unit_price,
        })
        .collect();
    o.lifecycle = v.lifecycle.clone();
    o
}

/// What a list means: its lines with the part each one names, and the rows that name none.
pub type Matched = (Vec<(BomLine, Match)>, Vec<(u64, String)>);

pub(crate) fn matched(e: &Engine, text: &str, picks: &Picks) -> Matched {
    let parsed = zs_bom::parse(text);
    let p = e.view();
    let picked = |row: u64| {
        let id = e.resolve(picks.get(&row)?);
        e.store.identity(&id)?;
        Some(Match::Exact {
            part: Candidate {
                part: id.0.clone(),
                mpn: crate::util::mpn_of(&p, &id),
                manufacturer: crate::util::manufacturer_of(&p, &id),
            },
        })
    };
    let lines = parsed
        .lines
        .into_iter()
        .map(|line| {
            let m = picked(line.row).unwrap_or_else(|| zs_bom::match_line(&line, &Parts(e)));
            (line, m)
        })
        .collect();
    (lines, parsed.skipped)
}

pub(crate) fn price(
    e: &mut Engine,
    text: &str,
    picks: &Picks,
    boards: u64,
    currency: &str,
) -> Result<ListView> {
    if boards == 0 {
        return Err("a list is priced for at least one board".into());
    }
    let (lines, skipped) = matched(e, text, picks);
    let mut parts: Vec<Id> = Vec::new();
    for (line, m) in &lines {
        if let Match::Exact { part } = m
            && !line.dnp
            && !parts.iter().any(|p| p.0 == part.part)
        {
            parts.push(Id(part.part.clone()));
        }
    }
    let answers = e.offers_many(&parts, false);
    let unanswered = answers
        .iter()
        .flat_map(|(id, a)| a.iter().map(move |a| (id.clone(), a)))
        .filter(|(_, a)| a.state != OfferState::Answered)
        .map(|(id, a)| {
            (
                id,
                OfferAnswer {
                    offers: vec![],
                    ..a.clone()
                },
            )
        })
        .collect();
    let asked = Asked(
        answers
            .into_iter()
            .map(|(id, a)| (id.0, a.iter().flat_map(|a| &a.offers).map(offer).collect()))
            .collect(),
    );
    // A list priced in one currency needs no rates, and then nobody has to be asked for them.
    let foreign = asked.0.values().flatten().any(|o| o.currency != currency);
    let rates = if foreign { e.rates() } else { None };
    let priced = zs_bom::price(
        lines,
        &asked,
        &Models(e),
        &Options {
            boards,
            currency,
            rates: rates.as_ref(),
            orders: BTreeMap::new(),
            include_probable: false,
        },
    );
    Ok(ListView {
        priced,
        skipped,
        unanswered,
        rate_source: rates.as_ref().map(|r| r.source.clone()),
        rate_date: rates.map(|r| r.date.to_string()),
    })
}

impl Engine {
    /// Reads a pasted or exported parts list and finds the part of every line.
    pub fn match_list(&self, text: &str, picks: &Picks) -> Matched {
        matched(self, text, picks)
    }

    /// The same, priced for a number of boards with the offers of every distributor.
    pub fn price_list(&mut self, text: &str, picks: &Picks, boards: u64, currency: &str) -> Result<ListView> {
        price(self, text, picks, boards, currency)
    }

    /// A page of parts with the number of all matches and the values to narrow them by.
    pub fn search_page(&self, q: &crate::view::SearchQuery) -> Result<crate::view::SearchPage> {
        let mut query = IndexQuery {
            text: q.text.clone(),
            maker: q.manufacturer.clone(),
            verification: q.verification.clone(),
            licence: q.licence_class.clone(),
            source: q.source.clone(),
            in_stock: q.in_stock,
            has_symbol: q.has_symbol,
            has_footprint: q.has_footprint,
            has_body: q.has_body,
            limit: if q.limit == 0 { 50 } else { q.limit },
            offset: q.offset,
            ..IndexQuery::default()
        };
        // The index compares whole values; people write a piece of a category and another name of the
        // same package.
        if let Some(c) = &q.category {
            let wanted = c.to_lowercase();
            let alike = |v: &str| v.to_lowercase().contains(&wanted);
            query.category = Some(self.facet(&query, "category", c, alike)?);
        }
        if let Some(name) = &q.package {
            let none = zs_identity::Stated::default();
            let wanted = zs_identity::resolve_name(name, &none);
            let alike = |v: &str| zs_identity::resolve_name(v, &none).compatible(&wanted);
            query.package = Some(self.facet(&query, "package", name, alike)?);
        }
        let page = self.indexed(&query)?;
        let hits = page
            .hits
            .into_iter()
            .map(|h| serde_json::from_value(h).map_err(err))
            .collect::<Result<_>>()?;
        Ok(crate::view::SearchPage {
            hits,
            total: page.total,
            facets: page.facets,
        })
    }

    /// The value of a facet someone means: the one they wrote, else the most frequent one alike.
    fn facet(
        &self,
        under: &IndexQuery,
        name: &str,
        wrote: &str,
        alike: impl Fn(&str) -> bool,
    ) -> Result<String> {
        let page = self.indexed(&IndexQuery {
            limit: 1,
            offset: 0,
            ..under.clone()
        })?;
        let values = page.facets.get(name).map(Vec::as_slice).unwrap_or_default();
        let known = |f: &dyn Fn(&str) -> bool| values.iter().find(|(v, _)| f(v));
        Ok(known(&|v| v.eq_ignore_ascii_case(wrote))
            .or_else(|| known(&alike))
            .map_or_else(|| wrote.to_owned(), |(v, _)| v.clone()))
    }
}
