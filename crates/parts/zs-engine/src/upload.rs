//! A datasheet a user uploads for a part. The file and everything read from it belong to that user: they
//! are recorded files in the tenant's scope and no claims, so no rule reads them, no public view shows them
//! and nothing derived for everybody rests on them.

use crate::util::*;
use crate::{Engine, ExtractorFactory, PagesFn, Result};
use zs_extract::confidence::PINS;
use zs_extract::{Hint, PinRow};
use zs_identity::{Stated, resolve_name};
use zs_model::{Artifact, ArtifactKind as K, Hash, Id, Scope, TermsRef};
use zs_store::Reads;
use zs_terms::Audience;

/// Terms of what a user brings along.
pub(crate) const TERMS: &str = "upload";
const ORIGIN: &str = "upload.datasheet@1";
/// Drawn from pins that were not read surely enough; the drawing keeps saying so.
const UNCONFIRMED: &str = "upload.datasheet.unconfirmed@1";

/// Everything reading a datasheet takes, so that it can be read without holding the engine: it takes
/// seconds, and everybody else would wait.
pub struct UploadQuestion {
    hint: Hint,
    category: String,
    extractors: ExtractorFactory,
    pages: PagesFn,
}

/// What an uploaded datasheet says.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub pins: Vec<PinRow>,
    pub package: Option<String>,
    /// The pins were not read surely enough to rely on them.
    pub uncertain: bool,
    /// What went wrong, in words.
    pub notes: Vec<String>,
}

/// What an upload gave its owner.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Uploaded {
    pub document: Hash,
    pub pins: usize,
    pub package: Option<String>,
    pub symbol: bool,
    pub footprint: bool,
    pub notes: Vec<String>,
}

impl UploadQuestion {
    pub fn read(&self, pdf: &[u8]) -> Reading {
        let mut out = Reading::default();
        let doc = match (self.pages)(pdf) {
            Ok(doc) => doc,
            Err(why) => {
                out.notes.push(why);
                return out;
            }
        };
        let mut tiers = zs_extract::Tiers::new(zs_extract::Open::for_category(&self.category));
        let mut sure = 0.0;
        for ex in &(self.extractors)() {
            match tiers.extract(ex.as_ref(), &doc, &self.hint) {
                Some(Ok(x)) => {
                    for v in x.values.iter().filter(|v| v.property == "package") {
                        if v.confidence > sure
                            && let Some(name) = v.value.as_text()
                        {
                            sure = v.confidence;
                            out.package = Some(name.to_owned());
                        }
                    }
                    if out.pins.is_empty() {
                        out.uncertain = !x.judged.get(PINS).is_some_and(|j| j.stands(PINS));
                        out.pins = x.pins;
                    }
                }
                Some(Err(why)) => out.notes.push(why),
                None => {}
            }
        }
        // The table of another package of the same datasheet is no answer.
        let mut numbers: Vec<&str> = out.pins.iter().map(|p| p.number.as_str()).collect();
        numbers.sort_unstable();
        numbers.dedup();
        let n = numbers.len() as u32;
        if let Some(want) = self.hint.pin_count.filter(|w| n > 0 && w.abs_diff(n) > 1) {
            out.notes
                .push(format!("{n} pins were read, the package has {want} terminals"));
            out.pins.clear();
        }
        out.uncertain &= !out.pins.is_empty();
        if out.uncertain {
            out.notes
                .push("the reading is uncertain, so compare the pins with the datasheet".into());
        }
        out
    }
}

/// The files of a tenant about a part, the latest first.
pub(crate) fn own(e: &Engine, part: &Id, kind: K, audience: &Audience) -> Vec<Artifact> {
    let Audience::Tenant(t) = audience else {
        return vec![];
    };
    let mine = Scope::Tenant(t.clone());
    let files = e.store.files_of(part, Some(kind));
    files
        .iter()
        .rev()
        .filter(|a| a.scope == mine)
        .map(|a| (**a).clone())
        .collect()
}

impl Engine {
    /// What to read an uploaded datasheet of this part with.
    pub fn upload_question(&self, part: &Id) -> UploadQuestion {
        let p = &self.view();
        let id = self.resolve(part);
        let said = package_statement(p, &id);
        UploadQuestion {
            hint: Hint {
                mpn: mpn_of(p, &id),
                pin_count: said.as_ref().and_then(|s| s.outline()).map(|o| o.pins()),
                package: said.map(|s| s.name),
            },
            category: text(p, &id, "category").unwrap_or_default(),
            extractors: self.config.extractors.clone(),
            pages: self.config.pages,
        }
    }

    /// Keeps a datasheet a user uploaded, and the drawings that follow from what was read in it, for that
    /// user alone.
    pub fn add_document(
        &mut self,
        part: &Id,
        pdf: &[u8],
        reading: &Reading,
        tenant: &str,
    ) -> Result<Uploaded> {
        if !pdf.starts_with(b"%PDF") {
            return Err("the file is not a PDF".into());
        }
        if tenant.is_empty() {
            return Err("an upload needs an owner".into());
        }
        let id = self
            .store
            .resolve(part)
            .ok_or_else(|| format!("{part} is not a part"))?;
        let terms = vec![current_ref(&self.store, TERMS)];
        let origin = |kind| match kind {
            K::PinTable | K::Symbol if reading.uncertain => UNCONFIRMED,
            _ => ORIGIN,
        };
        let keep = |kind, bytes: &[u8], media: &str, inputs: Vec<Hash>, terms: Vec<TermsRef>| {
            self.store
                .put_artifact(
                    bytes,
                    Artifact {
                        hash: Hash(String::new()),
                        kind,
                        media_type: media.into(),
                        subject: Some(id.clone()),
                        origin: origin(kind).into(),
                        inputs,
                        terms,
                        scope: Scope::Tenant(tenant.into()),
                        created: zs_model::now(),
                        size: 0,
                        labels: vec!["your datasheet".into()],
                    },
                )
                .map_err(err)
        };
        let document = keep(K::Document, pdf, "application/pdf", vec![], terms.clone())?.hash;
        let mut both = terms;
        both.push(current_ref(&self.store, "zapsourcing"));
        let draw = |kind, value: serde_json::Value| {
            let bytes = serde_json::to_vec_pretty(&value).map_err(err)?;
            keep(
                kind,
                &bytes,
                "application/json",
                vec![document.clone()],
                both.clone(),
            )
        };
        let mut out = Uploaded {
            document: document.clone(),
            pins: reading.pins.len(),
            package: reading.package.clone(),
            symbol: false,
            footprint: false,
            notes: reading.notes.clone(),
        };
        if !reading.pins.is_empty() {
            draw(K::PinTable, serde_json::to_value(&reading.pins).map_err(err)?)?;
            let rows: Vec<zs_gen::symbol::PinRow> = reading
                .pins
                .iter()
                .map(|r| zs_gen::symbol::PinRow {
                    number: r.number.clone(),
                    name: r.name.clone(),
                    pin_type: r.pin_type.unwrap_or(zs_ir::PinType::Unspecified),
                })
                .collect();
            let symbol = zs_gen::symbol::ic(&mpn_of(&self.store, &id), &rows);
            draw(K::Symbol, serde_json::to_value(&symbol).map_err(err)?)?;
            out.symbol = true;
        }
        let known = package_statement(&self.view(), &id).is_some_and(|s| s.outline().is_some());
        // Only a package no source settles is taken from the upload; a settled one has its footprint.
        if let Some(name) = reading.package.as_deref().filter(|_| !known) {
            match resolve_name(name, &Stated::default()).chosen() {
                Some(outline) => match zs_gen::footprint::generate(outline) {
                    Ok(fp) => {
                        draw(K::Footprint, serde_json::to_value(&fp).map_err(err)?)?;
                        out.footprint = true;
                    }
                    Err(why) => out.notes.push(why),
                },
                None => out
                    .notes
                    .push(format!("the package {name} does not name one outline")),
            }
        }
        Ok(out)
    }
}
