//! Review and identity decisions: every one is a change set with author and reason; reviews are claims,
//! merges and splits are reversible events.

use crate::mentions::MENTION;
use crate::util::*;
use crate::view::{CandidateView, ReviewDecision};
use crate::{Engine, Result};
use zs_model::{Claim, Id, Identity, IdentityStatus, Key, Route, Scope, SourceRef};
use zs_store::{ChangeSet, Entry, Event, Reads};

fn change_set(author: &str, reason: &str) -> Event {
    Event::ChangeSet(ChangeSet {
        id: 0,
        author: author.into(),
        reason: reason.into(),
        time: zs_model::now(),
    })
}

fn claim_id(entries: &[Entry]) -> Option<u64> {
    entries.iter().find_map(|x| match &x.event {
        Event::ClaimAdded { claim } => Some(claim.id),
        _ => None,
    })
}

pub(crate) fn review(e: &mut Engine, d: ReviewDecision) -> Result<u64> {
    if d.property == MENTION {
        return match d.action.as_str() {
            "accept" => crate::mentions::confirm(e, &d.subject, &d.author, &d.reason),
            "reject" => crate::mentions::reject(e, &d.subject, &d.author, &d.reason),
            _ => Err("a mention is accepted or rejected".into()),
        };
    }
    let subject = e.resolve(&d.subject);
    let p = &e.view();
    match d.action.as_str() {
        "accept" | "correct" => {
            let base = match d.claim {
                Some(c) => Some(p.claim(c).ok_or_else(|| format!("no claim {c}"))?),
                None => None,
            };
            let value = if d.action == "accept" {
                base.as_ref()
                    .ok_or("accept names the claim it accepts")?
                    .value
                    .clone()
            } else {
                d.value.clone().ok_or("correct needs a value")?
            };
            let property = match (&base, d.property.is_empty()) {
                (Some(b), true) => b.property.clone(),
                _ => d.property.clone(),
            };
            if property.is_empty() {
                return Err("no property".into());
            }
            if !zs_schema::is_known(&property) {
                return Err(format!(
                    "{property} is neither a registered property nor attr.<connection>.<name>"
                ));
            }
            let value = match zs_schema::get(&property) {
                Some(def) => def
                    .fit(&value)
                    .ok_or_else(|| format!("{value} is no value for {property}"))?,
                None => value,
            };
            if property == crate::rules::PROPOSAL {
                complete(&crate::rules::proposed_rows(&value)?)?;
            }
            let claim = Claim {
                id: 0,
                subject: subject.clone(),
                property,
                value,
                source: SourceRef {
                    connection: "review".into(),
                    record: format!(
                        "{}:{}",
                        d.action,
                        d.claim.map(|c| c.to_string()).unwrap_or_default()
                    ),
                },
                upstream: None,
                route: Route::Review,
                evidence: base.as_ref().map(|b| b.evidence.clone()).unwrap_or_default(),
                confidence: 1.0,
                conditions: base.as_ref().map(|b| b.conditions.clone()).unwrap_or_default(),
                valid_from: None,
                recorded: zs_model::now(),
                change_set: 0,
                terms: current_ref(p, "review"),
                scope: base.as_ref().map(|b| b.scope.clone()).unwrap_or(Scope::Public),
                rule: None,
            };
            let entries = e
                .store
                .append(vec![
                    change_set(&d.author, &d.reason),
                    Event::ClaimAdded { claim },
                ])
                .map_err(err)?;
            crate::discover::packages_of(e, std::slice::from_ref(&subject))?;
            claim_id(&entries).ok_or_else(|| "claim not recorded".into())
        }
        "reject" => {
            let c = d.claim.ok_or("reject names the claim it retracts")?;
            if p.claim(c).is_none() {
                return Err(format!("no claim {c}"));
            }
            e.store
                .append(vec![
                    change_set(&d.author, &d.reason),
                    Event::ClaimRetracted {
                        claim: c,
                        reason: d.reason.clone(),
                    },
                ])
                .map_err(err)?;
            Ok(c)
        }
        other => Err(format!("unknown review action {other} (accept, correct, reject)")),
    }
}

pub(crate) fn push_claim(e: &mut Engine, mut claim: Claim, author: &str, reason: &str) -> Result<u64> {
    claim.id = 0;
    claim.change_set = 0;
    claim.subject = e.resolve(&claim.subject);
    let subject = claim.subject.clone();
    let entries = e
        .store
        .append(vec![change_set(author, reason), Event::ClaimAdded { claim }])
        .map_err(err)?;
    crate::discover::packages_of(e, &[subject])?;
    claim_id(&entries).ok_or_else(|| "claim not recorded".into())
}

/// A symbol is drawn from these rows, so a slip while typing must not get into it.
fn complete(rows: &[zs_extract::PinRow]) -> Result<()> {
    let mut seen = std::collections::BTreeSet::new();
    for r in rows {
        if r.number.trim().is_empty() || r.name.trim().is_empty() {
            return Err("every pin needs a number and a name".into());
        }
        if !seen.insert(r.number.trim()) {
            return Err(format!("pin {} is listed twice", r.number.trim()));
        }
    }
    Ok(())
}

pub(crate) fn candidates(e: &Engine) -> Vec<(Id, Id, CandidateView)> {
    let p = &e.store;
    let mut v: Vec<(Id, Id, CandidateView)> = p
        .candidates()
        .iter()
        .map(|c| {
            (
                c.a.clone(),
                c.b.clone(),
                CandidateView {
                    other: c.b.clone(),
                    other_label: p.identity(&c.b).map(|i| i.label.clone()).unwrap_or_default(),
                    score: c.score,
                    reason: c.reason.clone(),
                    advice: c.advice.clone(),
                    resolved: c.resolved.clone(),
                },
            )
        })
        .collect();
    v.sort_by_key(|(_, _, c)| c.resolved.is_some());
    v
}

pub(crate) fn resolve_candidate(
    e: &mut Engine,
    a: &Id,
    b: &Id,
    resolution: &str,
    author: &str,
    reason: &str,
) -> Result<()> {
    let p = &e.store;
    let known = p
        .candidates()
        .iter()
        .any(|c| (&c.a == a && &c.b == b) || (&c.a == b && &c.b == a));
    if !known {
        return Err(format!("no candidate between {a} and {b}"));
    }
    let mut ev = vec![change_set(author, reason)];
    match resolution {
        "merge" => {
            let (ra, rb) = (e.resolve(a), e.resolve(b));
            if ra == rb {
                return Err(format!("{a} and {b} are already one identity"));
            }
            ev.push(Event::Merged {
                from: rb,
                into: ra,
                reason: reason.into(),
            });
            ev.push(Event::CandidateResolved {
                a: a.clone(),
                b: b.clone(),
                resolution: "merged".into(),
            });
        }
        "distinct" | "link" => {
            ev.push(Event::CandidateResolved {
                a: a.clone(),
                b: b.clone(),
                resolution: resolution.into(),
            });
        }
        other => {
            return Err(format!("unknown resolution {other} (merge, distinct, link)"));
        }
    }
    e.store.append(ev).map_err(err)?;
    Ok(())
}

pub(crate) fn unmerge(e: &mut Engine, id: &Id, author: &str, reason: &str) -> Result<()> {
    let p = &e.store;
    let into = match p.identity_raw(id).map(|i| i.status.clone()) {
        Some(IdentityStatus::Redirect { to }) => to,
        _ => return Err(format!("{id} is not merged")),
    };
    let mut ev = vec![change_set(author, reason), Event::Unmerged { from: id.clone() }];
    for c in p.candidates() {
        if (&c.a == id && c.b == into) || (c.a == into && &c.b == id) {
            ev.push(Event::CandidateResolved {
                a: c.a.clone(),
                b: c.b.clone(),
                resolution: "unmerged".into(),
            });
        }
    }
    e.store.append(ev).map_err(err)?;
    Ok(())
}

pub(crate) fn split(
    e: &mut Engine,
    id: &Id,
    into: Vec<(String, Vec<Key>)>,
    author: &str,
    reason: &str,
) -> Result<Vec<Id>> {
    let p = &e.store;
    let old = p.identity_raw(id).ok_or_else(|| format!("no identity {id}"))?;
    if old.status != IdentityStatus::Active {
        return Err(format!("{id} is not active"));
    }
    if into.is_empty() {
        return Err("split into nothing".into());
    }
    let mut ev = vec![change_set(author, reason)];
    let mut placeholders = Vec::new();
    for (n, (label, keys)) in into.into_iter().enumerate() {
        // One of the new identities may take over the key the old id was minted from.
        let mut new = Id::mint(old.kind, &keys);
        if p.identity_raw(&new).is_some() {
            new = Id::unique(old.kind);
        }
        ev.push(Event::IdentityCreated {
            identity: Identity {
                id: new,
                kind: old.kind,
                label,
                keys,
                status: IdentityStatus::Active,
                parents: old.parents.clone(),
            },
        });
        placeholders.push(Id(format!("${n}")));
    }
    ev.push(Event::Split {
        from: id.clone(),
        into: placeholders,
        reason: reason.into(),
    });
    let entries = e.store.append(ev).map_err(err)?;
    Ok(entries
        .iter()
        .filter_map(|x| match &x.event {
            Event::IdentityCreated { identity } => Some(identity.id.clone()),
            _ => None,
        })
        .collect())
}
