//! How a mention becomes a part: a second independent root names the number, an offer exists, or a reviewer
//! says so. Roots count, not connections: two witnesses that copied one datasheet are one.

use super::maker::{self, Maker};
use super::roots::Document;
use super::{
    Index, MENTION, MentionView, NamedBy, PROMOTION, REJECTED, Symbols, index, known, mention, stated,
};
use crate::util::*;
use crate::{Engine, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use zs_connect::{Capability, ConnectError, Provider};
use zs_derive::{Goal, Reader};
use zs_identity::{manufacturer_slug, mpn, mpn_key, sibling_rejections};
use zs_model::{
    ArtifactKind, Claim, EntityKind, Hash, Id, Identity, IdentityStatus, Key, Route, Scope, SourceRef, Value,
};
use zs_store::{Candidate, ChangeSet, Entry, Event, Reads};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromotedBy {
    /// A library has a symbol or device with exactly this number.
    Library,
    /// Another datasheet that is no copy of the first names it.
    Document,
    /// A distributor lists it.
    Distributor,
    /// A distributor that lists no catalogue offers it.
    Offer,
    Review,
}

impl PromotedBy {
    pub fn name(self) -> &'static str {
        match self {
            PromotedBy::Library => "library",
            PromotedBy::Document => "document",
            PromotedBy::Distributor => "distributor",
            PromotedBy::Offer => "offer",
            PromotedBy::Review => "review",
        }
    }
}

/// The value of a promotion claim: the reason, and what it rests on in a form that can be looked up again.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Promotion {
    by: PromotedBy,
    evidence: String,
    connection: Option<String>,
    record: Option<String>,
    /// `(document, part whose datasheet it is)`.
    documents: Vec<(Hash, Id)>,
}

/// Why a number that a datasheet named is a part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PromotionView {
    pub by: PromotedBy,
    pub evidence: String,
    pub author: String,
    pub reason: String,
    pub time: String,
    /// What of the evidence is gone. The part stays: offers and designs may refer to it.
    pub lost: Option<String>,
}

fn change_set(author: &str, reason: &str) -> Event {
    Event::ChangeSet(ChangeSet {
        id: 0,
        author: author.into(),
        reason: reason.into(),
        time: zs_model::now(),
    })
}

fn documents(m: &MentionView) -> Vec<(Hash, Id)> {
    let of = |n: &NamedBy| (n.document.clone(), n.part.clone());
    m.named_by.iter().map(of).collect()
}

fn claim(e: &Engine, about: Id, promotion: &Promotion) -> Claim {
    let reviewed = promotion.by == PromotedBy::Review;
    let source = if reviewed { "review" } else { "zapsourcing" };
    Claim {
        id: 0,
        subject: about,
        property: PROMOTION.into(),
        value: Value::Json {
            json: serde_json::to_value(promotion).expect("a promotion serializes"),
        },
        source: SourceRef {
            connection: source.into(),
            record: promotion.record.clone().unwrap_or_default(),
        },
        upstream: None,
        route: if reviewed { Route::Review } else { Route::Derive },
        evidence: vec![],
        confidence: 1.0,
        conditions: vec![],
        valid_from: None,
        recorded: zs_model::now(),
        change_set: 0,
        terms: current_ref(&e.store, source),
        scope: Scope::Public,
        rule: None,
    }
}

/// Makes the part. Its number and manufacturer are its key; what the datasheets say about it stays theirs.
fn promote(
    e: &Engine,
    m: &MentionView,
    promotion: &Promotion,
    symbol: Option<(&Id, String)>,
    author: &str,
    reason: &str,
) -> Result<Id> {
    let p = &e.store;
    let mut ev = vec![change_set(author, reason)];
    let series = m.named_by.iter().find_map(|n| {
        let parents = p.identity(&n.part)?.parents.clone();
        parents
            .into_iter()
            .find(|x| p.identity(x).is_some_and(|i| i.kind == EntityKind::Series))
    });
    let maker = Key::new("manufacturer", manufacturer_slug(&m.manufacturer));
    let new = |kind, label: &str, key: Key, parents: Vec<Id>| Event::IdentityCreated {
        identity: Identity {
            id: Id(String::new()),
            kind,
            label: label.to_owned(),
            keys: vec![key],
            status: IdentityStatus::Active,
            parents,
        },
    };
    let (parent, part) = match series.or_else(|| p.lookup(&maker)) {
        Some(id) => (id, Id("$0".into())),
        None => {
            let maker = new(EntityKind::Manufacturer, &m.manufacturer, maker, vec![]);
            ev.push(maker);
            (Id("$0".into()), Id("$1".into()))
        }
    };
    let key = mpn_key(&m.manufacturer, &m.number);
    ev.push(new(EntityKind::Part, &m.number, key, vec![parent]));
    ev.push(Event::ClaimAdded {
        claim: claim(e, part.clone(), promotion),
    });
    if let Some((symbol, name)) = symbol {
        ev.push(Event::CandidateFound {
            candidate: Candidate {
                a: symbol.clone(),
                b: part,
                score: 0.6,
                reason: format!("symbol {name} names part number {}", m.number),
                advice: "link".into(),
                resolved: None,
            },
        });
    }
    let entries = p.append(ev).map_err(err)?;
    let made = |x: &Entry| match &x.event {
        Event::IdentityCreated { identity } if identity.kind == EntityKind::Part => Some(identity.id.clone()),
        _ => None,
    };
    let id = entries.iter().find_map(made).ok_or("no part was made")?;
    crate::discover::packages_of(e, std::slice::from_ref(&id))?;
    Ok(id)
}

fn symbols(e: &Engine) -> Arc<Symbols> {
    let head = e.store.head();
    if let Some((then, symbols)) = &*e.mentions.symbols.borrow()
        && *then == head
    {
        return symbols.clone();
    }
    let mut by_number = Symbols::new();
    for s in e.store.identities(EntityKind::Symbol) {
        let name = s.label.rsplit(':').next().unwrap_or(&s.label);
        by_number.entry(mpn(name)).or_default().push(s.id.clone());
    }
    let by_number = Arc::new(by_number);
    *e.mentions.symbols.borrow_mut() = Some((head, by_number.clone()));
    by_number
}

/// Whether a source that lists by number stopped listing a record. One that lists by seeded keywords drops
/// records that merely fell out of the listing, which says nothing.
fn is_gone(e: &Engine, connection: &str, record: &str) -> bool {
    e.config.seeds.scope(connection).is_none()
        && e.store
            .state(&format!("sync.{connection}"), record)
            .is_some_and(|v| v["gone"] == true)
}

/// A library symbol with exactly this number that does not say whose part it draws. Alone it confirms
/// nothing: clones use the numbers of the original.
pub(super) fn support(e: &Engine, p: &Reader, m: &MentionView) -> Option<String> {
    let symbols = symbols(e);
    symbols.get(&mpn(&m.number))?.iter().find_map(|id| {
        let c = latest(p, id, "names_part")?;
        (maker::of_symbol(p, id, &m.manufacturer) == Maker::Unknown
            && !is_gone(e, &c.source.connection, &c.source.record))
        .then(|| format!("{} has the symbol {}", c.source.connection, c.source.record))
    })
}

fn by_library(e: &Engine, p: &Reader, m: &MentionView) -> Result<Option<Id>> {
    let symbols = symbols(e);
    let own: BTreeSet<String> = p
        .claims_of(&m.id, &[MENTION])
        .iter()
        .map(|c| c.root().to_owned())
        .collect();
    for id in symbols.get(&mpn(&m.number)).into_iter().flatten() {
        let Some(c) = latest(p, id, "names_part") else {
            continue;
        };
        if maker::of_symbol(p, id, &m.manufacturer) != Maker::Same {
            continue;
        }
        // A library entry made from this very datasheet says nothing the datasheet does not.
        if own.contains(c.root()) || is_gone(e, &c.source.connection, &c.source.record) {
            continue;
        }
        let name = c.value.as_text().unwrap_or_default().to_owned();
        let evidence = format!("{} has the symbol {}", c.source.connection, c.source.record);
        let promotion = Promotion {
            by: PromotedBy::Library,
            evidence: evidence.clone(),
            connection: Some(c.source.connection.clone()),
            record: Some(c.source.record.clone()),
            documents: documents(m),
        };
        return promote(e, m, &promotion, Some((id, name)), "zs work", &evidence).map(Some);
    }
    Ok(None)
}

/// `new` is the part whose datasheet was just read. The others were compared when each of them was read, so
/// only pairs with it can tell anything.
fn by_documents(e: &Engine, p: &Reader, m: &MentionView, new: &Id) -> Result<Option<Id>> {
    let mut hashes = BTreeSet::new();
    let named: Vec<&NamedBy> = m.named_by.iter().filter(|n| hashes.insert(&n.document)).collect();
    if named.len() < 2 {
        return Ok(None);
    }
    let read: Vec<(&NamedBy, Document)> = named
        .into_iter()
        .filter_map(|n| Some((n, Document::read(e, p, n)?)))
        .collect();
    for (i, (a, x)) in read.iter().enumerate() {
        for (b, y) in &read[i + 1..] {
            if (a.part != *new && b.part != *new) || !x.independent_of(y) {
                continue;
            }
            let evidence = format!("the datasheets of {} and {} name it", a.mpn, b.mpn);
            let promotion = Promotion {
                by: PromotedBy::Document,
                evidence: evidence.clone(),
                connection: None,
                record: None,
                documents: vec![
                    (a.document.clone(), a.part.clone()),
                    (b.document.clone(), b.part.clone()),
                ],
            };
            return promote(e, m, &promotion, None, "zs work", &evidence).map(Some);
        }
    }
    Ok(None)
}

/// Whether a library or a second datasheet may confirm the number. Its own table may lack the longer number
/// that shows it to be the stem of a series, and a library names symbols after stems too, so the parts of
/// the manufacturer are asked as well. A distributor or a reviewer can still confirm it.
fn may_promote(p: &Reader, m: &MentionView) -> bool {
    let row = [(m.number.clone(), String::new())];
    let extended = || p.keys("mpn", &mpn_key(&m.manufacturer, &m.number).value);
    m.is_plausible()
        && !extended().iter().any(|(key, _)| {
            let full = key.value.split_once('/').map_or("", |(_, number)| number);
            sibling_rejections(full, &row)[0].is_some()
        })
}

/// Looks at the numbers one extraction named. `entry` is the cache entry of its job.
pub(crate) fn after_extraction(e: &Engine, entry: &str) -> Result<()> {
    let Some(entry) = e.store.entry(entry) else {
        return Ok(());
    };
    let named: BTreeSet<&Id> = entry
        .result
        .claims()
        .iter()
        .filter(|c| c.property == MENTION)
        .map(|c| &c.subject)
        .collect();
    let mut parts = Vec::new();
    let mut view = e.view();
    for id in named {
        let p = &view;
        let Some(m) = stated(p, &e.store, id) else {
            continue;
        };
        if let Some(part) = known(p, &m) {
            // The table may be the first to say what package a known part is in.
            parts.push(part);
        } else if may_promote(p, &m)
            && (by_library(e, p, &m)?.is_some() || by_documents(e, p, &m, &entry.subject)?.is_some())
        {
            view = e.view();
        }
    }
    crate::discover::packages_of(e, &parts)?;
    Ok(())
}

/// A part a sync made from a record of its source.
pub(crate) struct Listed {
    pub part: Id,
    pub record: String,
    pub is_order: bool,
}

/// Records why numbers that were mentions are parts now, and compares the other mentions with the symbols
/// the sync brought.
pub(crate) fn after_sync(e: &Engine, connection: &str, listed: &[Listed], new_symbols: bool) -> Result<()> {
    let mut ev = Vec::new();
    for l in listed {
        let p = &e.view();
        let Some(m) = stated(p, &e.store, &l.part).filter(MentionView::is_plausible) else {
            continue;
        };
        let (by, what) = if l.is_order {
            (PromotedBy::Distributor, "lists it as")
        } else {
            (PromotedBy::Library, "has the device")
        };
        let promotion = Promotion {
            by,
            evidence: format!("{connection} {what} {}", l.record),
            connection: Some(connection.to_owned()),
            record: Some(l.record.clone()),
            documents: documents(&m),
        };
        ev.push(Event::ClaimAdded {
            claim: claim(e, l.part.clone(), &promotion),
        });
    }
    if !ev.is_empty() {
        let reason = format!("{connection} confirms numbers that datasheets named");
        ev.insert(0, change_set("zs sync", &reason));
        e.store.append(ev).map_err(err)?;
    }
    if new_symbols {
        let index: Arc<Index> = index(e);
        for m in &index.open {
            let p = &e.view();
            if may_promote(p, m) {
                by_library(e, p, m)?;
            }
        }
    }
    Ok(())
}

fn open(e: &Engine, id: &Id) -> Result<MentionView> {
    mention(e, id).ok_or_else(|| format!("{id} is not a number that only a datasheet names"))
}

/// A reviewer says the part exists. Returns the claim that records it.
pub(crate) fn confirm(e: &Engine, id: &Id, author: &str, reason: &str) -> Result<u64> {
    let m = open(e, id)?;
    if let super::Verdict::NotAPart { why } = &m.verdict {
        return Err(format!(
            "{} is no part number ({why}); if it is one after all, a distributor can confirm it",
            m.number
        ));
    }
    let promotion = Promotion {
        by: PromotedBy::Review,
        evidence: format!("{author} confirmed it"),
        connection: None,
        record: None,
        documents: documents(&m),
    };
    let part = promote(e, &m, &promotion, None, author, reason)?;
    if e.store.state(REJECTED, id.as_str()).is_some() {
        let event = Event::StateDeleted {
            ns: REJECTED.into(),
            key: id.0.clone(),
        };
        e.store.append(vec![event]).map_err(err)?;
    }
    let claims = e.store.claims_of(&part, &[PROMOTION]);
    claims
        .last()
        .map(|c| c.id)
        .ok_or_else(|| "claim not recorded".into())
}

/// A reviewer says there is no such part. Returns the claim that was turned down.
pub(crate) fn reject(e: &Engine, id: &Id, author: &str, reason: &str) -> Result<u64> {
    let m = open(e, id)?;
    e.store
        .append(vec![
            change_set(author, reason),
            Event::State {
                ns: REJECTED.into(),
                key: id.0.clone(),
                value: json!({ "by": author, "reason": reason, "number": m.number }),
            },
        ])
        .map_err(err)?;
    let claims = e.view().claims_of(id, &[MENTION]);
    Ok(claims.first().map_or(0, |c| c.id))
}

/// What a distributor said about a mentioned number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub connection: String,
    #[serde(flatten)]
    pub answer: AskedAnswer,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum AskedAnswer {
    Listed {
        sku: String,
    },
    /// Listed, but the terms allow no record of it: a reviewer can confirm the number.
    LiveOnly {
        sku: String,
    },
    /// Only other manufacturers use the number there.
    OtherManufacturer {
        manufacturers: Vec<String>,
    },
    NotListed,
    Failed {
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookUp {
    pub mention: MentionView,
    pub asked: Vec<Asked>,
    /// The part, if a distributor confirmed the number.
    pub part: Option<Id>,
}

/// Asks every distributor for the number and takes over what they list.
pub(crate) fn look_up(e: &mut Engine, id: &Id) -> Result<LookUp> {
    let m = open(e, id)?;
    let mut asked = Vec::new();
    for i in 0..e.providers.len() {
        let d = e.providers[i].descriptor();
        if !d.capabilities.contains(&Capability::Offers) {
            continue;
        }
        let answer = match e.providers[i].offers_for(&m.number) {
            Err(ConnectError::Unsupported { .. }) => continue,
            Err(error) => AskedAnswer::Failed {
                reason: error.to_string(),
            },
            Ok(offers) => {
                let maker = manufacturer_slug(&m.manufacturer);
                let own = |o: &&zs_connect::Offer| manufacturer_slug(&o.manufacturer) == maker;
                match offers.iter().find(own) {
                    Some(o) if !d.terms.licence.may_store() => AskedAnswer::LiveOnly { sku: o.sku.clone() },
                    Some(o) => {
                        let sku = o.sku.clone();
                        match take_over(e, &m, i, &d.id, &sku) {
                            Ok(()) => AskedAnswer::Listed { sku },
                            Err(reason) => AskedAnswer::Failed { reason },
                        }
                    }
                    None if offers.is_empty() => AskedAnswer::NotListed,
                    None => {
                        let others: BTreeSet<String> = offers.into_iter().map(|o| o.manufacturer).collect();
                        AskedAnswer::OtherManufacturer {
                            manufacturers: others.into_iter().collect(),
                        }
                    }
                }
            }
        };
        asked.push(Asked {
            connection: d.id,
            answer,
        });
    }
    let part = known(&e.view(), &m);
    Ok(LookUp {
        mention: m,
        asked,
        part,
    })
}

/// Records what a distributor has: its catalogue record, or the offer alone where it has no catalogue.
fn take_over(e: &mut Engine, m: &MentionView, i: usize, connection: &str, sku: &str) -> Result<()> {
    match e.providers[i].fetch(sku) {
        Ok(Some(_)) => {
            crate::sync::fetch_part(e, connection, sku)?;
            return Ok(());
        }
        Ok(None) | Err(ConnectError::Unsupported { .. }) => {}
        Err(error) => return Err(error.to_string()),
    }
    zs_supply::offer(&e.store, &mut e.providers[i], sku, true)?;
    if known(&e.view(), m).is_some() {
        return Ok(());
    }
    let evidence = format!("{connection} offers it as {sku}");
    let promotion = Promotion {
        by: PromotedBy::Offer,
        evidence: evidence.clone(),
        connection: Some(connection.to_owned()),
        record: Some(sku.to_owned()),
        documents: documents(m),
    };
    promote(e, m, &promotion, None, "zs look-up", &evidence).map(|_| ())
}

/// Why a part that was a mention is a part, and whether that still holds.
pub(crate) fn promotion(e: &Engine, p: &Reader, part: &Id) -> Option<PromotionView> {
    let c = latest(p, part, PROMOTION)?;
    let Value::Json { json } = &c.value else {
        return None;
    };
    let said: Promotion = serde_json::from_value(json.clone()).ok()?;
    let lost = match said.by {
        PromotedBy::Library | PromotedBy::Distributor => said
            .connection
            .as_deref()
            .zip(said.record.as_deref())
            .filter(|(connection, record)| is_gone(e, connection, record))
            .map(|(connection, record)| format!("{connection} no longer has {record}")),
        PromotedBy::Document => {
            let named = stated(p, &e.store, part).map_or_else(Vec::new, |m| documents(&m));
            // Without an answer the extraction has not run yet, which is no news about the document.
            let was_read = |of: &Id| {
                p.cached(&Goal::new(of.clone(), ArtifactKind::PinTable))
                    .is_some_and(|a| a.name() != "pending")
            };
            said.documents
                .iter()
                .find(|(document, of)| was_read(of) && !named.iter().any(|(d, _)| d == document))
                .map(|(_, of)| format!("the datasheet of {} no longer names it", mpn_of(p, of)))
        }
        PromotedBy::Offer | PromotedBy::Review => None,
    };
    let by = e.store.facts().change_set(c.change_set).ok().flatten();
    Some(PromotionView {
        by: said.by,
        evidence: said.evidence,
        author: by.as_ref().map(|s| s.author.clone()).unwrap_or_default(),
        reason: by.map(|s| s.reason).unwrap_or_default(),
        time: c.recorded.to_rfc3339(),
        lost,
    })
}
