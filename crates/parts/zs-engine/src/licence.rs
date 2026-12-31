//! Licence enforcement at every exit (`docs/parts/11-trust.typ`, "Licence tracking"). Terms references are
//! always evaluated against the current version of their record, so a terms change narrows what is
//! served without touching the artifacts.

use crate::util::*;
use crate::view::ArtifactView;
use crate::{Engine, Result};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use zs_connect::Provider;
use zs_model::{Artifact, Claim, Hash, Licence, LicenceClass, TermsRecord, TermsRef};
use zs_store::{ChangeSet, Event, Reads, must};
use zs_terms::{Audience, Exit, Refusal};

fn unknown(r: &TermsRef) -> TermsRecord {
    TermsRecord {
        id: r.id.clone(),
        connection: r.id.clone(),
        version: r.version,
        url: String::new(),
        fetched: None,
        text_hash: None,
        licence: Licence {
            spdx: None,
            class: LicenceClass::Unknown,
            obligations: vec![],
        },
        verified: false,
        note: "no terms recorded".into(),
    }
}

/// What makes two declarations of the same terms differ.
fn digest(t: &TermsRecord) -> String {
    let v = json!({ "url": t.url, "licence": t.licence, "verified": t.verified, "note": t.note, "text_hash": t.text_hash, "version": t.version });
    Hash::of(v.to_string().as_bytes()).0
}

impl Engine {
    /// Record each provider's declared terms and ours when first seen or when the declaration changed.
    /// A version recorded by a person (`record_terms`) is not overwritten by an unchanged declaration.
    pub(crate) fn record_declared_terms(&mut self) -> Result<()> {
        let mut declared: Vec<TermsRecord> = self.providers.iter().map(|p| p.descriptor().terms).collect();
        for id in ["zapsourcing", "manufacturer", "review", crate::upload::TERMS] {
            declared.push(zs_connect::providers::terms(id));
        }
        let mut seen = BTreeSet::new();
        let mut events = Vec::new();
        let p = &self.store;
        for t in declared {
            if !seen.insert(t.id.clone()) {
                continue;
            }
            let d = digest(&t);
            if p.state(DECLARED, &t.id) == Some(json!(d)) {
                continue;
            }
            let mut rec = t.clone();
            rec.fetched = rec.fetched.or_else(|| Some(zs_model::now()));
            let same = p.latest_terms(&t.id).is_some_and(|l| {
                l.licence == t.licence && l.url == t.url && l.verified == t.verified && l.note == t.note
            });
            if !same {
                if let Some(l) = p.latest_terms(&t.id) {
                    rec.version = rec.version.max(l.version + 1);
                }
                events.push(Event::TermsRecorded { terms: rec });
            }
            events.push(Event::State {
                ns: DECLARED.into(),
                key: t.id.clone(),
                value: json!(d),
            });
        }
        self.store.append(events).map_err(err)?;
        Ok(())
    }

    /// The current record of every terms id referenced, once per id.
    pub fn current_terms(&self, refs: &[TermsRef]) -> Vec<TermsRecord> {
        let p = &self.store;
        let mut ids = BTreeSet::new();
        refs.iter()
            .filter(|r| ids.insert(r.id.clone()))
            .map(|r| p.latest_terms(&r.id).map_or_else(|| unknown(r), |t| (*t).clone()))
            .collect()
    }

    pub fn licence(&self, refs: &[TermsRef]) -> Licence {
        let recs = self.current_terms(refs);
        zs_terms::effective(&recs.iter().collect::<Vec<_>>())
    }

    pub fn permit_artifact(
        &self,
        a: &Artifact,
        exit: Exit,
        audience: &Audience,
    ) -> std::result::Result<(), Refusal> {
        zs_terms::permit(&self.licence(&a.terms), &a.scope, exit, audience)
    }

    pub fn permit_claim(
        &self,
        c: &Claim,
        exit: Exit,
        audience: &Audience,
    ) -> std::result::Result<(), Refusal> {
        zs_terms::permit(
            &self.licence(std::slice::from_ref(&c.terms)),
            &c.scope,
            exit,
            audience,
        )
    }

    pub(crate) fn artifact_view(&self, a: &Artifact) -> ArtifactView {
        self.artifact_view_for(a, &Audience::Anyone)
    }

    pub(crate) fn artifact_view_for(&self, a: &Artifact, audience: &Audience) -> ArtifactView {
        let licence = self.licence(&a.terms);
        let viewable = zs_terms::permit(&licence, &a.scope, Exit::Web, audience).is_ok();
        ArtifactView {
            hash: a.hash.clone(),
            kind: a.kind.name().to_owned(),
            media_type: a.media_type.clone(),
            subject: a.subject.clone(),
            origin: a.origin.clone(),
            inputs: a.inputs.clone(),
            licence,
            labels: a.labels.clone(),
            size: a.size,
            created: a.created.to_rfc3339(),
            viewable,
        }
    }

    /// An artifact as far as an audience may know of it. The same bytes can be recorded for everybody and
    /// in a tenant's scope; the hash finds the public record, so the tenant's own is looked for as well.
    pub(crate) fn artifact_of(&self, hash: &Hash, audience: &Audience) -> Option<Arc<Artifact>> {
        {
            let found = self.view().artifact(hash)?;
            if scope_visible(&found.scope, audience) {
                return Some(found);
            }
            must(self.store.facts().records_of(hash))
                .into_iter()
                .find(|a| scope_visible(&a.scope, audience))
                .map(Arc::new)
        }
    }
    /// Notices for everything resting on these terms.
    pub fn notices(&self, refs: &[TermsRef]) -> String {
        let recs = self.current_terms(refs);
        zs_terms::notices(&recs.iter().collect::<Vec<_>>())
    }
}

pub(crate) fn artifact_bytes(e: &Engine, hash: &Hash, audience: &Audience) -> Result<Vec<u8>> {
    let a = e
        .artifact_of(hash, audience)
        .ok_or_else(|| format!("no artifact {hash}"))?;
    e.permit_artifact(&a, Exit::Web, audience)
        .map_err(|r| r.to_string())?;
    e.store.read_artifact(hash).map_err(err)
}

pub(crate) fn record_terms(
    e: &mut Engine,
    mut record: TermsRecord,
    author: &str,
    reason: &str,
) -> Result<Vec<ArtifactView>> {
    if let Some(l) = e.store.latest_terms(&record.id) {
        record.version = record.version.max(l.version + 1);
    }
    record.fetched = record.fetched.or_else(|| Some(zs_model::now()));
    let id = record.id.clone();
    let cs = ChangeSet {
        id: 0,
        author: author.into(),
        reason: reason.into(),
        time: zs_model::now(),
    };
    e.store
        .append(vec![Event::ChangeSet(cs), Event::TermsRecorded { terms: record }])
        .map_err(err)?;
    let affected = terms_changed(e, &id);
    let detail = json!({ "terms": id, "artifacts": affected.iter().map(|a| &a.hash).collect::<Vec<_>>() });
    e.store
        .append(vec![Event::Activity {
            connection: id,
            kind: "terms_changed".into(),
            detail,
        }])
        .map_err(err)?;
    Ok(affected)
}

pub(crate) fn terms_changed(e: &Engine, terms_id: &str) -> Vec<ArtifactView> {
    e.view()
        .all_artifacts()
        .iter()
        .filter(|a| a.terms.iter().any(|t| t.id == terms_id))
        .map(|a| e.artifact_view(a))
        .collect()
}
