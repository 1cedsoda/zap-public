//! The exits for one part: the web bundle and target emissions. Every artifact passes the licence check
//! for its exit and audience; what may not leave is left out and named as a loss.

use crate::util::*;
use crate::view::{ArtifactView, BundleView, EmissionView, LibraryView};
use crate::{Engine, Result};
use serde::de::DeserializeOwned;
use serde_json::json;
use zs_derive::{Answer, Reason, Why};
use zs_model::{Artifact, ArtifactKind as K, EntityKind, Hash, Id, Obligation, Scope, TermsRecord, TermsRef};
use zs_store::Reads;
use zs_target::library::{LibraryItem, Notice};
use zs_target::{Loss, PartBundle, Profile, Target};
use zs_terms::{Audience, Exit};

impl Engine {
    pub(crate) fn decode<T: DeserializeOwned>(&self, h: &Hash) -> Option<T> {
        serde_json::from_slice(&self.store.read_artifact(h).ok()?).ok()
    }

    /// The fields every target maps, from the values the audience may see.
    pub fn part_record(&self, id: &Id, audience: &Audience) -> zs_ir::PartRecord {
        let p = &self.view();
        let reduced = self.reduced(id, audience);
        let val = |k: &str| reduced.get(k).map(|r| r.value.to_string());
        let category = val("category").unwrap_or_default();
        let value = ["resistance.nominal", "capacitance.nominal", "inductance.nominal"]
            .iter()
            .find_map(|k| val(k))
            .unwrap_or_else(|| mpn_of(p, id));
        let orderables = p
            .children(id)
            .into_iter()
            .filter(|i| i.kind == EntityKind::Orderable)
            .map(|i| {
                (
                    p.claims(&i.id)
                        .first()
                        .map(|c| c.source.connection.clone())
                        .unwrap_or_default(),
                    i.label.clone(),
                )
            })
            .collect();
        let refs: Vec<TermsRef> = p
            .claims(id)
            .into_iter()
            .filter(|c| visible(c, audience))
            .filter(|c| reduced.get(&c.property).is_some_and(|r| r.chosen == c.id))
            .map(|c| c.terms.clone())
            .collect();
        zs_ir::PartRecord {
            mpn: mpn_of(p, id),
            manufacturer: val("manufacturer").unwrap_or_else(|| manufacturer_of(p, id)),
            description: val("description").unwrap_or_default(),
            value,
            datasheet: val("datasheet_url"),
            orderables,
            package: package_statement(p, id)
                .map(|s| s.name)
                .or_else(|| val("package_text")),
            reference: reference_for(&category).to_owned(),
            licence: class_name(self.licence(&refs).class),
        }
    }
}

fn licence_loss(element: &str, reason: String) -> Loss {
    Loss {
        code: "licence".into(),
        element: element.into(),
        reason,
    }
}

pub(crate) fn bundle(e: &mut Engine, part: &Id, audience: &Audience) -> Result<BundleView> {
    let id = e.resolve(part);
    if e.store.identity(&id).is_none_or(|i| i.kind != EntityKind::Part) {
        return Err(format!("{part} is not a part"));
    }
    let mut answers: Vec<(String, Answer)> = Vec::new();
    let mut losses: Vec<Loss> = Vec::new();
    let mut footprints: Vec<(ArtifactView, zs_ir::Footprint)> = Vec::new();
    let mut symbols: Vec<(ArtifactView, zs_ir::Symbol)> = Vec::new();
    let mut bodies: Vec<(ArtifactView, zs_ir::Body)> = Vec::new();
    for kind in [K::Footprint, K::Symbol, K::Body] {
        // The routes alone leave the goal unanswered, and then neither the quality card nor a list knows the
        // drawing the page shows.
        let _ = e.need(&id, kind);
        for (route, answer) in e.routes(&id, kind) {
            let Some(h) = answer.artifact().cloned() else {
                answers.push((route, answer));
                continue;
            };
            let Some(a) = e.view().artifact(&h) else {
                answers.push((
                    route,
                    Answer::Impossible {
                        reasons: vec![Reason::new("", format!("artifact {h} missing"))],
                    },
                ));
                continue;
            };
            if let Err(r) = e.permit_artifact(&a, Exit::Web, audience) {
                losses.push(licence_loss(&route, r.to_string()));
                answers.push((
                    route,
                    Answer::Impossible {
                        reasons: vec![Reason::new("", Why::new("licence", r.to_string()))],
                    },
                ));
                continue;
            }
            let view = e.artifact_view(&a);
            let ok = match kind {
                K::Footprint => e.decode(&h).map(|v| footprints.push((view, v))),
                K::Symbol => e.decode(&h).map(|v| symbols.push((view, v))),
                _ => e.decode(&h).map(|v| bodies.push((view, v))),
            };
            if ok.is_none() {
                answers.push((
                    route,
                    Answer::Impossible {
                        reasons: vec![Reason::new("", format!("artifact {h} does not decode"))],
                    },
                ));
            }
        }
    }
    for a in crate::upload::own(e, &id, K::Footprint, audience).iter().take(1) {
        footprints.extend(e.decode(&a.hash).map(|v| (e.artifact_view_for(a, audience), v)));
    }
    for a in crate::upload::own(e, &id, K::Symbol, audience).iter().take(1) {
        symbols.extend(e.decode(&a.hash).map(|v| (e.artifact_view_for(a, audience), v)));
    }
    let pin_map: Option<zs_ir::PinMap> = match e.need(&id, K::PinMap) {
        a @ (Answer::Ready { .. } | Answer::Degraded { .. }) => {
            let h = a.artifact().cloned().unwrap_or(Hash(String::new()));
            match e.view().artifact(&h) {
                Some(art) if e.permit_artifact(&art, Exit::Web, audience).is_ok() => e.decode(&h),
                Some(_) => {
                    losses.push(licence_loss("pin_map", "not shown under its licence".into()));
                    None
                }
                None => None,
            }
        }
        other => {
            answers.push(("pin_map".into(), other));
            None
        }
    };
    let record = e.part_record(&id, audience);
    let preview = PartBundle {
        record: record.clone(),
        footprint: footprints.first().map(|(_, f)| f.clone()),
        symbol: symbols.first().map(|(_, s)| s.clone()),
        body: bodies.first().map(|(_, b)| b.clone()),
        pin_map: pin_map.clone(),
        facts: e.facts(&id, audience),
        model_files: vec![],
    };
    losses.extend(zs_target::web::Web.plan(&preview, &Profile::default()).losses);
    Ok(BundleView {
        part: id,
        record,
        footprints,
        symbols,
        bodies,
        pin_map,
        losses,
        answers,
    })
}

/// The preferred models of a part as far as they may leave, and what they rest on.
struct Export {
    bundle: PartBundle,
    used: Vec<Artifact>,
    losses: Vec<Loss>,
}

fn export(e: &mut Engine, id: &Id, exit: Exit, audience: &Audience) -> Export {
    let mut bundle = PartBundle {
        record: e.part_record(id, audience),
        facts: e.facts(id, audience),
        ..Default::default()
    };
    let mut used: Vec<Artifact> = Vec::new();
    let mut losses: Vec<Loss> = Vec::new();
    for kind in [K::Footprint, K::Symbol, K::Body, K::PinMap] {
        let answer = e.need(id, kind);
        let public = answer.artifact().and_then(|h| e.view().artifact(h));
        // What follows from the user's own datasheet fills a gap; it replaces nothing.
        let own = || crate::upload::own(e, id, kind, audience).into_iter().next();
        let Some(a) = public.map(|a| (*a).clone()).or_else(own) else {
            let reason = match &answer {
                Answer::Pending { job, .. } => format!("pending (job {job})"),
                Answer::Impossible { reasons } => zs_derive::joined(reasons),
                _ => "the file is missing".into(),
            };
            losses.push(Loss {
                code: format!("{}_{}", kind.name(), answer.name()),
                element: kind.name().into(),
                reason,
            });
            continue;
        };
        if let Err(r) = e.permit_artifact(&a, exit, audience) {
            losses.push(licence_loss(kind.name(), r.to_string()));
            continue;
        }
        let h = &a.hash;
        match kind {
            K::Footprint => bundle.footprint = e.decode(h),
            K::Symbol => bundle.symbol = e.decode(h),
            K::PinMap => bundle.pin_map = e.decode(h),
            _ => {
                let body: Option<zs_ir::Body> = e.decode(h);
                if let Some(zs_ir::Body {
                    shape: zs_ir::BodyShape::Model { artifact, format },
                    ..
                }) = &body
                {
                    let model = Hash(artifact.clone());
                    match e.view().artifact(&model) {
                        Some(m) if e.permit_artifact(&m, exit, audience).is_ok() => {
                            if let Ok(bytes) = e.store.read_artifact(&model) {
                                let name = m
                                    .labels
                                    .first()
                                    .and_then(|l| l.rsplit(['/', ':']).next().map(str::to_owned))
                                    .unwrap_or_else(|| format!("{}.{format}", model.short()));
                                bundle.model_files.push((name, bytes));
                                used.push((*m).clone());
                            }
                        }
                        Some(_) => losses.push(licence_loss(
                            "model3d",
                            "the 3D model may not leave under its licence".into(),
                        )),
                        None => {}
                    }
                }
                bundle.body = body;
            }
        }
        used.push(a);
    }
    Export { bundle, used, losses }
}

fn part_id(e: &Engine, part: &Id) -> Result<Id> {
    let id = e.resolve(part);
    match e.store.identity(&id) {
        Some(i) if i.kind == EntityKind::Part => Ok(id),
        _ => Err(format!("{part} is not a part")),
    }
}

/// One library for many parts, with the notices of everything in it. Nothing of it is stored.
pub(crate) fn library(
    e: &mut Engine,
    parts: &[Id],
    target_id: &str,
    audience: &Audience,
) -> Result<LibraryView> {
    let target = zs_target::target(target_id).ok_or_else(|| format!("unknown target {target_id}"))?;
    let mut items = Vec::new();
    let mut left_out = Vec::new();
    for part in parts {
        let id = part_id(e, part)?;
        let Export { bundle, used, losses } = export(e, &id, Exit::Export, audience);
        left_out.extend(losses.into_iter().map(|l| (id.clone(), l)));
        let terms = zs_terms::merge_refs(used.iter().map(|a| a.terms.as_slice()));
        let notices = e.current_terms(&terms).into_iter().map(notice).collect();
        items.push(LibraryItem {
            part: bundle,
            notices,
        });
    }
    let out = zs_target::library::export(target.as_ref(), &items, &Profile::default());
    Ok(LibraryView {
        target: out.target,
        format: out.format,
        files: out.files.into_iter().map(|f| (f.path, f.bytes)).collect(),
        parts: out.parts,
        refused: out.refused,
        left_out,
    })
}

fn notice(t: TermsRecord) -> Notice {
    let licence = t.licence;
    Notice {
        source: t.connection,
        attribution: licence
            .obligations
            .iter()
            .find_map(|o| match o {
                Obligation::Attribute { text } => Some(text.clone()),
                _ => None,
            })
            .unwrap_or_default(),
        licence: licence.spdx.unwrap_or_else(|| class_name(licence.class)),
        url: Some(t.url).filter(|u| !u.is_empty()),
    }
}

pub(crate) fn emit(e: &mut Engine, part: &Id, target_id: &str, audience: &Audience) -> Result<EmissionView> {
    let target = zs_target::target(target_id).ok_or_else(|| format!("unknown target {target_id}"))?;
    let exit = if target_id == "web" {
        Exit::Web
    } else {
        Exit::Export
    };
    let id = part_id(e, part)?;
    let Export {
        bundle,
        used,
        mut losses,
    } = export(e, &id, exit, audience);
    let emission = target.emit(&bundle, &Profile::default()).map_err(|r| {
        format!(
            "{}: {}",
            r.reason,
            r.losses
                .iter()
                .map(|l| l.code.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;
    losses.extend(emission.fidelity.losses.iter().cloned());
    let mut terms = zs_terms::merge_refs(used.iter().map(|a| a.terms.as_slice()));
    let ours = current_ref(&e.store, "zapsourcing");
    if !terms.contains(&ours) {
        terms.push(ours);
    }
    let scope = used
        .iter()
        .find(|a| a.scope != Scope::Public)
        .map(|a| a.scope.clone())
        .unwrap_or(Scope::Public);
    let inputs: Vec<Hash> = used.iter().map(|a| a.hash.clone()).collect();
    let origin = format!("target.{}@1", target.id());
    let meta = |media: &str, label: String| Artifact {
        hash: Hash(String::new()),
        kind: K::Emission,
        media_type: media.into(),
        subject: Some(id.clone()),
        origin: origin.clone(),
        inputs: inputs.clone(),
        terms: terms.clone(),
        scope: scope.clone(),
        created: zs_model::now(),
        size: 0,
        labels: vec![label],
    };
    let mut files = Vec::new();
    for f in &emission.files {
        let a = e
            .store
            .put_derived_file(&f.bytes, meta(&f.media_type, f.path.clone()))
            .map_err(err)?;
        files.push((f.path.clone(), a.hash));
    }
    let listing =
        json!({ "target": emission.target, "format": emission.format, "files": files, "losses": losses });
    let listing_bytes = serde_json::to_vec_pretty(&listing).map_err(err)?;
    let listing = e
        .store
        .put_derived_file(&listing_bytes, meta("application/json", "listing".into()))
        .map_err(err)?;
    Ok(EmissionView {
        target: emission.target.clone(),
        format: emission.format.clone(),
        files,
        losses,
        notices: e.notices(&terms),
        artifact: listing.hash,
    })
}
