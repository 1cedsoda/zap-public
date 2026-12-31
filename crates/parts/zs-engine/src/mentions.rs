//! Numbers a datasheet names that nothing else confirms (`docs/parts/17-model-v2.typ`, "Identities are minted by
//! content and only after confirmation"). A mention is a derived claim about the id its part would have. It
//! goes with the extraction that stated it; only [`promote`] makes an identity of one.

mod maker;
mod promote;
mod roots;

pub use promote::{Asked, AskedAnswer, LookUp, PromotedBy, PromotionView};
pub(crate) use promote::{Listed, after_extraction, after_sync, confirm, look_up, promotion, reject};

use crate::Engine;
use crate::util::*;
use crate::view::{ReviewItem, SearchQuery};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use zs_derive::Reader;
use zs_extract::OrderRow;
use zs_identity::{Stated, mpn, mpn_key, resolve_name, sibling_rejections};
use zs_model::{Anchor, Claim, EntityKind, Hash, Id, Scope, Value};
use zs_store::{Reads, Store, must};

pub(crate) const MENTION: &str = "mention";
pub(crate) const PROMOTION: &str = "promotion";
/// Reviewers' rejections, by the id the part would have.
const REJECTED: &str = "mentions.rejected";

/// What a mention claim says.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Row {
    number: String,
    manufacturer: String,
    package: String,
    /// Why the row names no part; `None` for a plausible number.
    not_a_part: Option<String>,
    /// The part whose datasheet it is.
    datasheet_of: Id,
}

impl Row {
    fn of(c: &Claim) -> Option<Row> {
        match &c.value {
            Value::Json { json } => serde_json::from_value(json.clone()).ok(),
            _ => None,
        }
    }
}

fn mention_id(manufacturer: &str, number: &str) -> Id {
    Id::of_key(EntityKind::Part, &mpn_key(manufacturer, number))
}

/// The ordering rows of a datasheet as `(id the part would have, value, anchor)`, without the row of the
/// part itself.
pub(crate) fn rows(
    ordering: &[OrderRow],
    manufacturer: &str,
    own: &str,
    datasheet_of: &Id,
    document: &Hash,
) -> Vec<(Id, Value, Anchor)> {
    // The number alone does not say who makes it.
    if manufacturer.is_empty() {
        return vec![];
    }
    let texts: Vec<(String, String)> = ordering
        .iter()
        .map(|r| (r.mpn.clone(), r.package.clone()))
        .collect();
    let mut seen = BTreeSet::from([mpn(own)]);
    ordering
        .iter()
        .zip(sibling_rejections(own, &texts))
        .filter(|(r, _)| seen.insert(mpn(&r.mpn)))
        .map(|(r, why)| {
            let row = Row {
                number: r.mpn.clone(),
                manufacturer: manufacturer.to_owned(),
                package: r.package.trim().to_owned(),
                not_a_part: why.map(str::to_owned),
                datasheet_of: datasheet_of.clone(),
            };
            let anchor = Anchor {
                document: document.clone(),
                page: r.page,
                bbox: r.bbox,
                text: r.text.clone(),
            };
            let json = serde_json::to_value(row).expect("a row serializes");
            (mention_id(manufacturer, &r.mpn), Value::Json { json }, anchor)
        })
        .collect()
}

/// What datasheets say about the package of a part nothing else says it of.
pub(crate) fn package_claims(p: &dyn Reads, part: &Id) -> Vec<Arc<Claim>> {
    p.claims_of(part, &[MENTION])
        .iter()
        .filter_map(|c| {
            let row = Row::of(c).filter(|r| r.not_a_part.is_none() && !r.package.is_empty())?;
            Some(Arc::new(Claim {
                property: "package_text".into(),
                value: Value::text(row.package),
                ..(**c).clone()
            }))
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Verdict {
    /// It looks like a full part number; nothing confirms it yet.
    Plausible,
    /// The row names something else: a package, a size, a document, the stem of a series.
    NotAPart { why: String },
    /// A reviewer says there is no such part.
    Rejected { by: String, reason: String },
}

/// One place that names the number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedBy {
    pub document: Hash,
    /// `None` when the extractor did not say.
    pub page: Option<u32>,
    pub bbox: Option<[f32; 4]>,
    pub text: String,
    /// The part whose datasheet it is.
    pub part: Id,
    pub mpn: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MentionView {
    /// The id the part will have once it is confirmed. Nothing is stored under it before.
    pub id: Id,
    pub number: String,
    pub manufacturer: String,
    pub package: Option<String>,
    #[serde(flatten)]
    pub verdict: Verdict,
    pub named_by: Vec<NamedBy>,
    /// A library that names the number without saying whose part it is.
    pub supported_by: Option<String>,
    /// Any of these makes it a part.
    pub confirmed_by: Vec<String>,
}

impl MentionView {
    pub fn is_plausible(&self) -> bool {
        self.verdict == Verdict::Plausible
    }

    /// The answer to a question about the number: who names it, and that this is all there is.
    pub fn answer(&self) -> String {
        let place = self.named_by.first().map_or_else(String::new, |n| {
            let page = n.page.map_or_else(String::new, |p| format!(" on page {p}"));
            format!(" in the datasheet of {}{page}", n.mpn)
        });
        let status = match &self.verdict {
            Verdict::Plausible => "not confirmed".to_owned(),
            Verdict::NotAPart { why } => format!("not a part: {why}"),
            Verdict::Rejected { by, reason } => format!("rejected by {by}: {reason}"),
        };
        format!("{} is only named{place}, {status}", self.number)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MentionCounts {
    pub plausible: usize,
    pub not_a_part: usize,
    pub rejected: usize,
}

/// Every mention at one state of the store.
#[derive(Default)]
pub(crate) struct Index {
    /// Numbers that are no parts, by number.
    pub open: Vec<MentionView>,
    /// Part to the other parts its datasheet names.
    siblings: BTreeMap<Id, Vec<Id>>,
}

type Symbols = HashMap<String, Vec<Id>>;
/// Head of the facts and generation of the cache.
type State = (u64, u64);

/// What is too slow to collect for every question, with the state of the store it was collected at.
#[derive(Default)]
pub(crate) struct Kept {
    index: RefCell<Option<(State, Arc<Index>)>>,
    /// Library symbols by the number they are named after.
    symbols: RefCell<Option<(u64, Arc<Symbols>)>>,
    read: roots::Read,
}

/// The mention claims about an id, whether or not a part has it by now.
fn stated(p: &Reader, store: &Store, id: &Id) -> Option<MentionView> {
    let claims = p.claims_of(id, &[MENTION]);
    let rows: Vec<(Row, &Claim)> = claims
        .iter()
        .filter(|c| c.scope == Scope::Public)
        .filter_map(|c| Some((Row::of(c)?, &**c)))
        .collect();
    // One datasheet that shows the number to be a stem or a package settles it for all: the others
    // only lack the longer number that would have shown it.
    let (row, _) = rows
        .iter()
        .find(|(r, _)| r.not_a_part.is_some())
        .or(rows.first())?;
    let said = |v: &serde_json::Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let verdict = match (store.state(REJECTED, id.as_str()), &row.not_a_part) {
        (Some(v), _) => Verdict::Rejected {
            by: said(&v, "by"),
            reason: said(&v, "reason"),
        },
        (None, Some(why)) => Verdict::NotAPart { why: why.clone() },
        (None, None) => Verdict::Plausible,
    };
    let mut named_by: Vec<NamedBy> = rows
        .iter()
        .filter_map(|(r, c)| {
            let a = c.evidence.first()?;
            Some(NamedBy {
                document: a.document.clone(),
                page: Some(a.page).filter(|p| *p > 0),
                bbox: a.bbox,
                text: a.text.clone(),
                mpn: mpn_of(p, &r.datasheet_of),
                part: r.datasheet_of.clone(),
            })
        })
        .collect();
    named_by.sort_by(|a, b| (&a.mpn, &a.document, a.page).cmp(&(&b.mpn, &b.document, b.page)));
    let confirmed_by = match verdict {
        Verdict::Plausible => vec![
            "a distributor that lists it".to_owned(),
            "a KiCad or LibrePCB symbol or device with exactly this number and maker".to_owned(),
            "another datasheet of the manufacturer that is not a copy or translation of this one".to_owned(),
            "a reviewer".to_owned(),
        ],
        Verdict::NotAPart { .. } => vec![],
        Verdict::Rejected { .. } => vec!["a reviewer".to_owned()],
    };
    Some(MentionView {
        id: id.clone(),
        number: row.number.clone(),
        manufacturer: row.manufacturer.clone(),
        package: rows
            .iter()
            .map(|(r, _)| &r.package)
            .find(|t| !t.is_empty())
            .cloned(),
        verdict,
        named_by,
        supported_by: None,
        confirmed_by,
    })
}

/// The part that has this number. An id that was split or merged away is no free number either.
fn known(p: &Reader, m: &MentionView) -> Option<Id> {
    p.lookup(&mpn_key(&m.manufacturer, &m.number))
        .or_else(|| p.identity_raw(&m.id).map(|i| i.id.clone()))
}

pub(crate) fn mention(e: &Engine, id: &Id) -> Option<MentionView> {
    let p = &e.view();
    let mut m = stated(p, &e.store, id).filter(|m| known(p, m).is_none())?;
    m.supported_by = promote::support(e, p, &m).filter(|_| m.is_plausible());
    Some(m)
}

pub(crate) fn index(e: &Engine) -> Arc<Index> {
    let at = (e.store.head(), e.store.generation());
    if let Some((then, index)) = &*e.mentions.index.borrow()
        && *then == at
    {
        return index.clone();
    }
    let p = &e.view();
    let ids: BTreeSet<Id> = must(e.store.cache().stating(MENTION))
        .into_iter()
        .map(|(_, id)| id)
        .collect();
    let mut index = Index::default();
    for id in &ids {
        let Some(mut m) = stated(p, &e.store, id) else {
            continue;
        };
        match known(p, &m) {
            None => {
                m.supported_by = promote::support(e, p, &m).filter(|_| m.is_plausible());
                index.open.push(m);
            }
            Some(part) => {
                for n in &m.named_by {
                    let of = index.siblings.entry(n.part.clone()).or_default();
                    if part != n.part && !of.contains(&part) {
                        of.push(part.clone());
                    }
                }
            }
        }
    }
    index
        .open
        .sort_by(|a, b| (&a.number, &a.manufacturer).cmp(&(&b.number, &b.manufacturer)));
    let index = Arc::new(index);
    *e.mentions.index.borrow_mut() = Some((at, index.clone()));
    index
}

/// What the libraries are asked for besides the numbers of the parts.
pub(crate) fn plausible_numbers(e: &Engine) -> Vec<String> {
    let index = index(e);
    let plausible = index.open.iter().filter(|m| m.is_plausible());
    let numbers: BTreeSet<String> = plausible.map(|m| mpn(&m.number)).collect();
    numbers.into_iter().collect()
}
/// Every mention of a number, or the one with this id.
pub(crate) fn find(e: &Engine, text: &str) -> Vec<MentionView> {
    let id = Id(text.trim().to_owned());
    if id.is_well_formed() {
        return mention(e, &id).into_iter().collect();
    }
    let number = mpn(text);
    let index = index(e);
    let same = index.open.iter().filter(|m| mpn(&m.number) == number);
    same.cloned().collect()
}

/// Mentions that a part search would find by number, manufacturer or package. Every other filter asks for
/// something a mention does not have. Rows that name no part are left out: they are no answer to a search.
pub(crate) fn search(e: &Engine, q: &SearchQuery) -> Vec<MentionView> {
    if q.in_stock
        || q.source.is_some()
        || q.licence_class.is_some()
        || q.verification.is_some()
        || q.category.is_some()
    {
        return vec![];
    }
    let words: Vec<String> = q
        .text
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let packed = |m: &MentionView| {
        q.package.as_ref().is_none_or(|want| {
            m.package.as_ref().is_some_and(|t| {
                let outline = |t: &str| resolve_name(t, &Stated::default());
                outline(t).compatible(&outline(want)) || t.to_lowercase().contains(&want.to_lowercase())
            })
        })
    };
    let index = index(e);
    let mut found: Vec<(u8, &MentionView)> = index
        .open
        .iter()
        .filter(|m| m.is_plausible() && packed(m))
        .filter_map(|m| {
            let number = m.number.to_lowercase();
            let package = m.package.as_deref().unwrap_or_default();
            let text = format!("{number} {} {package}", m.manufacturer).to_lowercase();
            if !words.iter().all(|w| text.contains(w)) {
                return None;
            }
            let rank = match words.as_slice() {
                [w] if number == *w => 0,
                [w] if number.starts_with(w) => 1,
                [w] if number.contains(w) => 2,
                _ => 3,
            };
            Some((rank, m))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    let limit = if q.limit == 0 { 50 } else { q.limit };
    let page = found.into_iter().skip(q.offset).take(limit);
    page.map(|(_, m)| m.clone()).collect()
}

/// Parts the datasheet of this part names besides it.
pub(crate) fn siblings(e: &Engine, part: &Id) -> Vec<Id> {
    index(e).siblings.get(part).cloned().unwrap_or_default()
}

pub(crate) fn counts(e: &Engine) -> MentionCounts {
    let mut n = MentionCounts::default();
    for m in &index(e).open {
        match m.verdict {
            Verdict::Plausible => n.plausible += 1,
            Verdict::NotAPart { .. } => n.not_a_part += 1,
            Verdict::Rejected { .. } => n.rejected += 1,
        }
    }
    n
}
const MAKER_UNKNOWN: &str = "a library names this number, the maker is unknown";

/// The plausible mentions as review entries: `accept` confirms the number, `reject` turns it down.
pub(crate) fn review_items(e: &Engine) -> Vec<ReviewItem> {
    let p = &e.view();
    index(e)
        .open
        .iter()
        .filter(|m| m.is_plausible())
        .map(|m| {
            let claims = p.claims_of(&m.id, &[MENTION]);
            let chosen = claims.first().map_or(0, |c| c.id);
            ReviewItem {
                subject: m.id.clone(),
                label: m.number.clone(),
                property: MENTION.into(),
                reason: match &m.supported_by {
                    Some(_) => format!("{}; {MAKER_UNKNOWN}", m.answer()),
                    None => m.answer(),
                },
                claims: crate::read::claim_views(e, &refs(&claims), chosen),
                anchor_page: m
                    .named_by
                    .first()
                    .and_then(|n| Some((n.document.clone(), n.page?, n.bbox))),
            }
        })
        .collect()
}
