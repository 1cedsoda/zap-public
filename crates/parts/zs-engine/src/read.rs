//! Read models. Nothing here derives: lists use answers that still hold, and the reducer runs over the
//! claims an audience may see.

use crate::rules::{PROPOSAL, proposed_rows};
use crate::util::*;
use crate::view::*;
use crate::{Connections, Engine};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use zs_check::{CheckResult, Status as CheckStatus};
use zs_connect::Provider;
use zs_derive::{Done, Goal, Planner, Reader};
use zs_model::{ArtifactKind as K, Claim, EntityKind, Hash, Id, Route, Scope, Value};
use zs_overlap::{Policy, Reduced, Reliability, Status};
use zs_store::{Reads, must};
use zs_terms::Audience;

impl Engine {
    /// The default conflict policy with each connection's declared trust.
    pub fn policy(&self) -> Policy {
        let mut p = Policy::default();
        for prov in &self.providers {
            let d = prov.descriptor();
            p.trust.insert(d.id, d.trust);
        }
        p.trust.insert("review".into(), 1.0);
        p
    }

    /// Reliability of every route against the gold set (review claims), kept while the store stands still.
    pub fn reliability(&self) -> Arc<Reliability> {
        let p = &self.view();
        let at = (self.store.head(), self.store.generation());
        let mut guard = self.reliability.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((then, r)) = guard.as_ref()
            && *then == at
        {
            return r.clone();
        }
        // Only a reviewed subject says anything about a route.
        let reviewed: BTreeSet<Id> = must(self.store.facts().claims_by_route(Route::Review))
            .into_iter()
            .filter_map(|c| p.resolve(&c.subject))
            .collect();
        let claims: Vec<Arc<Claim>> = reviewed.iter().flat_map(|id| values(p, id)).collect();
        let r = Arc::new(Reliability::measure(claims.iter().map(|c| &**c)));
        *guard = Some((at, r.clone()));
        r
    }

    pub(crate) fn reduce_with(
        &self,
        claims: &[&Claim],
        policy: &Policy,
        rel: &Reliability,
    ) -> BTreeMap<String, Reduced> {
        zs_overlap::reduce_all(claims, policy, rel)
    }

    pub(crate) fn reduced(&self, id: &Id, audience: &Audience) -> BTreeMap<String, Reduced> {
        let p = &self.view();
        let mut claims = values(p, id);
        claims.retain(|c| visible(c, audience));
        self.reduce_with(&refs(&claims), &self.policy(), &self.reliability())
    }

    /// The check results of a part, if they still hold.
    pub(crate) fn checks(&self, p: &Reader, part: &Id) -> Option<Vec<CheckResult>> {
        let answer = p.cached(&Goal::new(part.clone(), K::Report))?;
        serde_json::from_slice(&self.store.read_artifact(answer.artifact()?).ok()?).ok()
    }

    /// `unchecked` (no checks, open conflicts, failed checks or failed items on the quality card), `checked` (checks without failure, a
    /// passing terminal count, so symbol and footprint exist and agree, no open conflicts), `verified`
    /// (a reviewer stated a value, no open conflicts or failed checks).
    pub(crate) fn verification(
        &self,
        p: &Reader,
        part: &Id,
        reduced: &BTreeMap<String, Reduced>,
        checks_failed: usize,
    ) -> &'static str {
        let open = reduced.values().any(|r| r.status == Status::Open);
        let checks = self.checks(p, part);
        let failed = checks_failed > 0
            || checks
                .as_ref()
                .is_some_and(|c| c.iter().any(|r| r.status == CheckStatus::Fail));
        let terminals_pass = checks.as_ref().is_some_and(|c| {
            c.iter()
                .any(|r| r.check == "terminal_count" && r.status == CheckStatus::Pass)
        });
        let reviewed = values(p, part).iter().any(|c| c.route == Route::Review);
        if open || failed {
            "unchecked"
        } else if reviewed {
            "verified"
        } else if terminals_pass {
            "checked"
        } else {
            "unchecked"
        }
    }

    fn package_label(&self, p: &Reader, part: &Id) -> Option<String> {
        package_statement(p, part)
            .map(|s| s.name)
            .or_else(|| text(p, part, "package_text"))
    }

    fn orderables(&self, p: &Reader, part: &Id) -> Vec<OrderableView> {
        p.children(part)
            .into_iter()
            .filter(|i| i.kind == EntityKind::Orderable)
            .map(|i| OrderableView {
                id: i.id.clone(),
                connection: p
                    .claims(&i.id)
                    .first()
                    .map(|c| c.source.connection.clone())
                    .unwrap_or_default(),
                sku: i.label.clone(),
                library: text(p, &i.id, "library"),
            })
            .collect()
    }

    fn sources_of(&self, p: &Reader, part: &Id) -> Vec<String> {
        let mut s = BTreeSet::new();
        for c in values(p, part) {
            s.insert(c.source.connection.clone());
        }
        for o in p.children(part) {
            for c in p.claims(&o.id) {
                s.insert(c.source.connection.clone());
            }
        }
        s.into_iter().collect()
    }

    fn stock(&self, p: &Reader, part: &Id) -> Option<i64> {
        let mut total = None;
        for o in p
            .children(part)
            .into_iter()
            .filter(|i| i.kind == EntityKind::Orderable)
        {
            let conn = p
                .claims(&o.id)
                .first()
                .map(|c| c.source.connection.clone())
                .unwrap_or_default();
            let n = zs_supply::current(&self.store, &conn, &o.label)
                .map(|f| f.offer.stock as i64)
                .or_else(|| latest(p, &o.id, "stock").and_then(|c| c.value.as_i64()));
            if let Some(n) = n {
                total = Some(total.unwrap_or(0) + n);
            }
        }
        total
    }

    fn best_offer(&self, p: &Reader, part: &Id) -> Option<BestOffer> {
        self.orderables(p, part)
            .iter()
            .filter_map(|o| zs_supply::current(&self.store, &o.connection, &o.sku))
            .filter(|f| f.offer.stock > 0)
            .filter_map(|f| {
                let quote = zs_supply::price::quote(&f.offer, 1)?;
                Some(BestOffer {
                    connection: f.offer.connection,
                    sku: f.offer.sku,
                    quantity: quote.quantity,
                    unit_price: quote.unit_price,
                    currency: quote.currency,
                    fetched: f.fetched.to_rfc3339(),
                })
            })
            // Prices in different currencies are not ranked against each other without a rate.
            .reduce(|a, b| {
                if b.currency == a.currency && b.unit_price < a.unit_price {
                    b
                } else {
                    a
                }
            })
    }
    /// A part as a list shows it, if `keep` wants it. What rests on derivations is filled in afterwards:
    /// asking whether they still hold is most of the work, and a search keeps few parts.
    pub(crate) fn hit(
        &self,
        p: &Reader,
        part: &Id,
        rel: &Reliability,
        policy: &Policy,
        keep: impl FnOnce(&PartHit) -> bool,
    ) -> Option<PartHit> {
        let claims = public_claims(p, part);
        let reduced = self.reduce_with(&refs(&claims), policy, rel);
        let val = |k: &str| reduced.get(k).and_then(|r| r.value.as_text().map(str::to_owned));
        let thumb = |k: K| {
            p.cached(&Goal::new(part.clone(), k))
                .and_then(|a| a.artifact().cloned())
        };
        let mut h = PartHit {
            id: part.clone(),
            mpn: mpn_of(p, part),
            manufacturer: val("manufacturer").unwrap_or_else(|| manufacturer_of(p, part)),
            description: val("description").unwrap_or_default(),
            package: self.package_label(p, part),
            category: val("category"),
            sources: self.sources_of(p, part),
            orderables: self.orderables(p, part).into_iter().map(|o| o.sku).collect(),
            stock: self.stock(p, part),
            verification: String::new(),
            open_conflicts: reduced.values().filter(|r| r.status == Status::Open).count(),
            symbol: None,
            footprint: None,
            body: None,
            best_offer: None,
            licence_classes: vec![],
            checks_failed: 0,
        };
        if !keep(&h) {
            return None;
        }
        h.symbol = thumb(K::Symbol);
        h.footprint = thumb(K::Footprint);
        h.body = thumb(K::Body);
        h.best_offer = self.best_offer(p, part);
        let mut classes: Vec<_> = claims
            .iter()
            .map(|c| self.licence(std::slice::from_ref(&c.terms)).class)
            .collect();
        classes.sort();
        classes.dedup();
        h.licence_classes = classes.into_iter().map(class_name).collect();
        h.checks_failed = self.card(p, part, &reduced).failures().count();
        h.verification = self.verification(p, part, &reduced, h.checks_failed).to_owned();
        Some(h)
    }
}

pub(crate) fn part(e: &Engine, id: &Id, audience: &Audience) -> Option<PartView> {
    let p = &e.view();
    let id = p.resolve(id)?;
    let ident = p.identity(&id)?;
    let mut claims = values(p, &id);
    claims.retain(|c| visible(c, audience));
    let reduced = e.reduce_with(&refs(&claims), &e.policy(), &e.reliability());
    let mut terms: Vec<zs_model::TermsRef> = Vec::new();
    let properties = reduced
        .iter()
        .map(|(prop, r)| PropertyView {
            property: prop.clone(),
            reduced: r.clone(),
            display: display(&r.value),
            claims: claims
                .iter()
                .filter(|c| &c.property == prop)
                .map(|c| ClaimView {
                    claim: (**c).clone(),
                    licence: e.licence(std::slice::from_ref(&c.terms)),
                    chosen: c.id == r.chosen,
                })
                .collect(),
        })
        .collect();
    terms.extend(claims.iter().map(|c| c.terms.clone()));
    let mut packages: Vec<Id> = claims
        .iter()
        .filter(|c| c.property == "rel.package")
        .filter_map(|c| c.value.as_text().and_then(|t| p.resolve(&Id(t.to_owned()))))
        .collect();
    let said = package_statement(p, &id);
    if let Some(pkg) = said.as_ref().and_then(|s| s.identity(p))
        && !packages.contains(&pkg)
    {
        packages.insert(0, pkg);
    }
    packages.dedup();
    let mut files = p.files_of(&id, None);
    for kind in K::ALL {
        files.extend(p.derived(&id, kind));
    }
    let artifacts: Vec<ArtifactView> = files
        .into_iter()
        .filter(|a| scope_visible(&a.scope, audience))
        .map(|a| {
            terms.extend(a.terms.iter().cloned());
            e.artifact_view_for(&a, audience)
        })
        .collect();
    let candidates = p
        .candidates_of(&id)
        .iter()
        .filter_map(|c| {
            let (a, b) = (p.resolve(&c.a)?, p.resolve(&c.b)?);
            let other = if a == id {
                b
            } else if b == id {
                a
            } else {
                return None;
            };
            Some(CandidateView {
                other_label: p.identity(&other).map(|i| i.label.clone()).unwrap_or_default(),
                other,
                score: c.score,
                reason: c.reason.clone(),
                advice: c.advice.clone(),
                resolved: c.resolved.clone(),
            })
        })
        .collect();
    let failed = e.card(p, &id, &reduced).failures().count();
    let verification = e.verification(p, &id, &reduced, failed).to_owned();
    let own = crate::upload::own(e, &id, K::PinTable, audience);
    let pins = match crate::card::pin_table(e, p, &id) {
        (rows, _) if rows.is_empty() => own.first().and_then(|a| e.decode(&a.hash)).unwrap_or_default(),
        (rows, _) => rows,
    };
    let pins = pins.into_iter().map(PinView::from).collect();
    let promotion = crate::mentions::promotion(e, p, &id);

    Some(PartView {
        label: ident.label.clone(),
        keys: ident.keys.clone(),
        mpn: mpn_of(p, &id),
        manufacturer: reduced
            .get("manufacturer")
            .map(|r| r.value.to_string())
            .unwrap_or_else(|| manufacturer_of(p, &id)),
        verification,
        orderables: e.orderables(p, &id),
        properties,
        package: said.map(|s| PackageView {
            outline: s.outline().map(|o| o.form()),
            assumed: s.resolved.assumed(),
            open: match &s.resolved {
                zs_identity::Resolved::Open { candidates, .. } => {
                    candidates.iter().map(|o| o.label()).collect()
                }
                _ => vec![],
            },
            label: s.name,
        }),
        packages,
        symbols: linked_symbols(p, &id),
        artifacts,
        candidates,
        promotion,
        sources: e.sources_of(p, &id),
        notices: e.notices(&terms),
        pins,
        pin_proposal: pin_proposal(e, p, &id),
        id,
    })
}

impl From<zs_extract::PinRow> for PinView {
    fn from(r: zs_extract::PinRow) -> PinView {
        PinView {
            number: r.number,
            name: r.name,
            pin_type: r.pin_type,
            description: r.description,
            page: (r.page > 0).then_some(r.page),
        }
    }
}

/// A value as text for people; a pin table as its pins instead of as JSON.
pub fn display(value: &Value) -> String {
    match proposed_rows(value) {
        Ok(rows) => {
            let pins: Vec<String> = rows.iter().map(|r| format!("{} {}", r.number, r.name)).collect();
            format!("{} pins: {}", rows.len(), pins.join(", "))
        }
        Err(_) => value.to_string(),
    }
}

/// The pin table of a part that waits for a person, if one does.
pub(crate) fn pin_proposal(e: &Engine, p: &Reader, part: &Id) -> Option<PinProposal> {
    let claims = p.claims_of(part, &[PROPOSAL]);
    if claims.iter().any(|c| c.route == Route::Review) {
        return None;
    }
    let c = claims
        .iter()
        .filter(|c| c.scope == Scope::Public)
        .max_by_key(|c| c.id)?;
    let Value::Json { json } = &c.value else {
        return None;
    };
    let at = c.evidence.first();
    let document = at.map(|a| a.document.clone());
    Some(PinProposal {
        claim: c.id,
        rows: proposed_rows(&c.value)
            .ok()?
            .into_iter()
            .map(PinView::from)
            .collect(),
        confidence: c.confidence,
        doubts: serde_json::from_value(json["doubts"].clone()).unwrap_or_default(),
        viewable: document
            .as_ref()
            .and_then(|d| e.artifact(d))
            .is_some_and(|a| a.viewable),
        document,
        page: at.map(|a| a.page).filter(|n| *n > 0),
    })
}

pub(crate) fn lineage(e: &Engine, hash: &Hash) -> LineageView {
    let p = &e.view();
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let mut roots = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut queue = VecDeque::from([hash.clone()]);
    while let Some(h) = queue.pop_front() {
        if !seen.insert(h.clone()) {
            continue;
        }
        let Some(a) = p.artifact(&h).filter(|a| a.scope == Scope::Public) else {
            continue;
        };
        let root = a.inputs.is_empty();
        nodes.push(LineageNode {
            hash: h.clone(),
            kind: a.kind.name().to_owned(),
            origin: a.origin.clone(),
            licence: class_name(e.licence(&a.terms).class),
            root,
        });
        for i in &a.inputs {
            edges.push((i.clone(), h.clone()));
            queue.push_back(i.clone());
        }
        if root {
            roots.extend(root_of(e, &a));
        }
    }
    LineageView {
        nodes,
        edges,
        roots: roots.into_iter().collect(),
    }
}

/// Where an input-less artifact comes from: the upstream of the locator it was fetched from or of the
/// connection that imported it, else the terms it carries.
fn root_of(e: &Engine, a: &zs_model::Artifact) -> Vec<String> {
    // A fetched file knows where its locator came from.
    if let Some(o) = must(e.store.facts().observed_as(&a.hash)) {
        return vec![o.upstream.unwrap_or(o.connection)];
    }
    if !a.origin.contains('@') {
        let up = e
            .providers
            .iter()
            .map(|x| x.descriptor())
            .find(|d| d.id == a.origin)
            .and_then(|d| d.upstream_of_all);
        return vec![up.unwrap_or_else(|| a.origin.clone())];
    }
    let ids: Vec<String> = a
        .terms
        .iter()
        .map(|t| t.id.clone())
        .filter(|t| t != "zapsourcing")
        .collect();
    if ids.is_empty() {
        vec!["zapsourcing".into()]
    } else {
        ids
    }
}

pub(crate) fn claim_views(e: &Engine, claims: &[&Claim], chosen: u64) -> Vec<ClaimView> {
    claims
        .iter()
        .map(|c| ClaimView {
            claim: (*c).clone(),
            licence: e.licence(std::slice::from_ref(&c.terms)),
            chosen: c.id == chosen,
        })
        .collect()
}

pub(crate) fn review_queue(e: &Engine) -> Vec<ReviewItem> {
    let p = &e.view();
    let rel = e.reliability();
    let policy = e.policy();
    let mut out = Vec::new();
    for ident in p.identities(EntityKind::Part) {
        let id = &ident.id;
        let claims = public_claims(p, id);
        let claims = refs(&claims);
        let reduced = e.reduce_with(&claims, &policy, &rel);
        for (prop, r) in &reduced {
            let of: Vec<&Claim> = claims.iter().copied().filter(|c| &c.property == prop).collect();
            if r.status == Status::Open {
                out.push(ReviewItem {
                    subject: id.clone(),
                    label: ident.label.clone(),
                    property: prop.clone(),
                    reason: format!("conflict: {}", r.why),
                    claims: claim_views(e, &of, r.chosen),
                    anchor_page: anchor(&of),
                });
                continue;
            }
            if r.status == Status::Resolved {
                continue;
            }
            if let Some(low) = of
                .iter()
                .find(|c| c.route == Route::Extract && c.confidence < e.config.review_confidence)
            {
                out.push(ReviewItem {
                    subject: id.clone(),
                    label: ident.label.clone(),
                    property: prop.clone(),
                    reason: format!("extracted with confidence {:.2}", low.confidence),
                    claims: claim_views(e, &of, r.chosen),
                    anchor_page: anchor(&[*low]),
                });
            }
        }
        for c in e.checks(p, id).unwrap_or_default() {
            if matches!(c.status, CheckStatus::Fail | CheckStatus::Warn) {
                out.push(ReviewItem {
                    subject: id.clone(),
                    label: ident.label.clone(),
                    property: format!("check.{}", c.check),
                    reason: format!("{:?}: {}", c.status, c.detail).to_lowercase(),
                    claims: vec![],
                    anchor_page: None,
                });
            }
        }
    }
    for c in e.store.candidates() {
        if c.resolved.is_some() || c.advice != "review" {
            continue;
        }
        let label = p.identity(&c.a).map(|i| i.label.clone()).unwrap_or_default();
        let other = p
            .identity(&c.b)
            .map(|i| format!("{} ({})", i.label, c.b))
            .unwrap_or_else(|| c.b.to_string());
        out.push(ReviewItem {
            subject: c.a.clone(),
            label,
            property: "identity".into(),
            reason: format!("candidate {other}: {}", c.reason),
            claims: vec![],
            anchor_page: None,
        });
    }
    out.extend(crate::mentions::review_items(e));
    out
}

fn anchor(claims: &[&Claim]) -> Option<(Hash, u32, Option<[f32; 4]>)> {
    claims
        .iter()
        .find_map(|c| c.evidence.first())
        .map(|a| (a.document.clone(), a.page, a.bbox))
}

pub(crate) fn conflicts(e: &Engine) -> Vec<ConflictView> {
    let p = &e.view();
    let rel = e.reliability();
    let policy = e.policy();
    let mut out = Vec::new();
    for ident in p.identities(EntityKind::Part) {
        let claims = public_claims(p, &ident.id);
        let claims = refs(&claims);
        for (prop, r) in e.reduce_with(&claims, &policy, &rel) {
            if r.status != Status::Open {
                continue;
            }
            let values = claims
                .iter()
                .filter(|c| c.property == prop)
                .map(|c| {
                    (
                        format!("{} ({:?})", c.source.connection, c.route).to_lowercase(),
                        c.value.to_string(),
                    )
                })
                .collect();
            out.push(ConflictView {
                subject: ident.id.clone(),
                label: ident.label.clone(),
                property: prop,
                values,
                chosen: r.value.to_string(),
                why: r.why,
            });
        }
    }
    out
}

pub(crate) fn sources(e: &Engine) -> Vec<SourceView> {
    let rel = e.reliability();
    let counts = must(e.store.facts().counts()).claims;
    e.providers
        .iter()
        .map(|prov| {
            let d = prov.descriptor();
            let last_sync = must(e.store.facts().last_activity(&d.id, "sync"))
                .and_then(|v| serde_json::from_value(v).ok());
            let (claims, identities) = counts
                .iter()
                .find(|(connection, ..)| *connection == d.id)
                .map_or((0, 0), |(_, claims, subjects)| (*claims, *subjects));
            let prefix = format!("{}/", d.id);
            let reliability = rel
                .counts
                .iter()
                .filter_map(|(k, (ok, n))| {
                    let rest = k.strip_prefix(&prefix)?;
                    let prop = rest.split_once('/').map_or(rest, |(_, prop)| prop);
                    Some((prop.to_owned(), *ok, *n))
                })
                .collect();
            SourceView {
                id: d.id.clone(),
                name: d.name.clone(),
                capabilities: d
                    .capabilities
                    .iter()
                    .map(|c| format!("{c:?}").to_lowercase())
                    .collect(),
                latency: format!("{:?}", d.latency).to_lowercase(),
                trust: d.trust,
                terms: e
                    .store
                    .latest_terms(&d.terms.id)
                    .map_or_else(|| d.terms.clone(), |t| (*t).clone()),
                last_sync,
                identities,
                claims,
                reliability,
            }
        })
        .collect()
}

pub(crate) fn stats(e: &Engine) -> Stats {
    let p = &e.view();
    let rel = e.reliability();
    let policy = e.policy();
    let identities = EntityKind::ALL
        .iter()
        .map(|k| (k.prefix().to_owned(), p.identities(*k).len()))
        .collect();
    let mut artifacts: BTreeMap<String, usize> = BTreeMap::new();
    for a in p.all_artifacts() {
        *artifacts.entry(a.kind.name().to_owned()).or_default() += 1;
    }
    let mut conflicts_open = 0;
    let mut by_level: BTreeMap<String, usize> = BTreeMap::new();
    let mut promoted: BTreeMap<String, usize> = BTreeMap::new();
    for ident in p.identities(EntityKind::Part) {
        if let Some(by) = crate::mentions::promotion(e, p, &ident.id).map(|x| x.by) {
            *promoted.entry(by.name().to_owned()).or_default() += 1;
        }
        let claims = public_claims(p, &ident.id);
        let claims = refs(&claims);
        let reduced = e.reduce_with(&claims, &policy, &rel);
        conflicts_open += reduced.values().filter(|r| r.status == Status::Open).count();
        *by_level
            .entry({
                let failed = e.card(p, &ident.id, &reduced).failures().count();
                e.verification(p, &ident.id, &reduced, failed).to_owned()
            })
            .or_default() += 1;
    }
    Stats {
        head: e.store.head(),
        identities,
        claims: must(e.store.facts().counts())
            .claims
            .iter()
            .map(|(_, n, _)| n)
            .sum::<usize>()
            + must(e.store.cache().claim_counts()).0,
        artifacts: artifacts.into_iter().collect(),
        candidates_open: e
            .store
            .candidates()
            .iter()
            .filter(|c| c.resolved.is_none())
            .count(),
        conflicts_open,
        jobs_queued: must(e.store.cache().jobs()).len(),
        parts_by_verification: by_level.into_iter().collect(),
        mentions: crate::mentions::counts(e),
        promoted: promoted.into_iter().collect(),
    }
}

fn job_view(done: &Done) -> JobView {
    let (status, detail) = match &done.result {
        Ok(h) => ("done", h.to_string()),
        Err(reason) => ("failed", reason.clone()),
    };
    JobView {
        key: done.job.key.clone(),
        subject: done.job.subject.clone(),
        kind: done.job.kind.name().to_owned(),
        rule: done.job.rule.clone(),
        status: status.to_owned(),
        detail,
    }
}

/// The goal that continues a chain after a job of `rule` finished.
fn next_goal(rule: &str) -> Option<K> {
    Some(match rule {
        "fetch.document" | "extract.pages" => K::PinTable,
        "extract.datasheet" => K::Symbol,
        "fetch.model3d" => K::Body,
        _ => return None,
    })
}

pub(crate) fn work(e: &mut Engine, limit: usize) -> Vec<JobView> {
    let planner = e.planner();
    let mut views = Vec::new();
    while views.len() < limit {
        let taken = planner.take(&e.store, limit - views.len()).unwrap_or_default();
        if taken.is_empty() {
            break;
        }
        for t in taken {
            let Ok(done) = planner.finish(&e.store, &mut Connections(&mut e.providers), t) else {
                continue;
            };
            views.push(follow_up(e, &planner, &done));
        }
    }
    views
}

/// The jobs of one part, each chain to its end or to the limit.
pub(crate) fn work_for(e: &mut Engine, part: &Id, limit: usize) -> Vec<JobView> {
    let id = e.resolve(part);
    let planner = e.planner();
    let mut views = Vec::new();
    while views.len() < limit {
        let Ok(Some(taken)) = planner.take_for(&e.store, &id) else {
            break;
        };
        match planner.finish(&e.store, &mut Connections(&mut e.providers), taken) {
            Ok(done) => views.push(follow_up(e, &planner, &done)),
            Err(_) => break,
        }
    }
    views
}
/// What a finished job makes possible: new identities, and the next step of its chain.
fn follow_up(e: &Engine, planner: &Planner, done: &Done) -> JobView {
    let view = job_view(done);
    // An extraction without pins still states its values and ordering rows, and asking for the symbol
    // gives its answer a clean reason.
    let extracted = view.rule == "extract.datasheet";
    if extracted {
        let _ = crate::discover::packages_of(e, std::slice::from_ref(&view.subject));
        let _ = crate::mentions::after_extraction(e, &view.key);
    }
    // A model file the library lacks: the plan names the next one.
    let goes_on = done.result.is_ok() || extracted || view.rule == "fetch.model3d";
    if let Some(k) = next_goal(&view.rule).filter(|_| goes_on) {
        let _ = planner.need(&e.store, &Goal::new(view.subject.clone(), k));
    }
    view
}
