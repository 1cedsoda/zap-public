use std::collections::BTreeMap;

use serde::Serialize;
use zs_check::card::QualityCard;
use zs_derive::Answer;
use zs_engine::Engine;
use zs_engine::view::{BundleView, PinView};
use zs_ir::{PinType, natural};
use zs_model::Id;
use zs_target::{Evidence, Loss, PartBundle, Profile};
use zs_terms::Audience;

use super::answer::{Explanation, explain};

/// Everything the drawings of a part answer: the models, what is missing, pins, checks, formats.
#[derive(Debug, Serialize)]
pub struct ModelsView {
    pub bundle: BundleView,
    pub missing: Vec<MissingModel>,
    pub pins: Vec<PinRow>,
    pub quality: QualityCard,
    pub formats: Vec<Format>,
}

#[derive(Debug, Serialize)]
pub struct MissingModel {
    pub kind: &'static str,
    /// `None` while a job that may still make it is waiting.
    pub explanation: Option<Explanation>,
}

#[derive(Debug, Serialize)]
pub struct PinRow {
    pub number: String,
    pub pads: Vec<String>,
    pub name: String,
    pub pin_type: Option<PinType>,
    pub functions: Vec<String>,
    pub description: String,
    /// The datasheet's name where the symbol has another one.
    pub datasheet_name: Option<String>,
    pub in_symbol: bool,
    pub in_datasheet: bool,
}

/// A CAD format the part can be downloaded in.
#[derive(Debug, Serialize)]
pub struct Format {
    pub id: String,
    pub label: String,
    pub format: String,
    pub experimental: bool,
    pub evidence: Vec<Evidence>,
    /// What this part loses in the format.
    pub losses: Vec<Loss>,
}

impl ModelsView {
    pub fn load(engine: &mut Engine, id: &Id, audience: &Audience) -> Result<ModelsView, String> {
        let bundle = engine.bundle(id, audience)?;
        let part = engine.part_for(id, audience).ok_or("The part is gone.")?;
        let export = part_bundle(&bundle);
        Ok(ModelsView {
            missing: missing(&bundle, part.pin_proposal.is_some()),
            pins: pins(&export, &part.pins),
            quality: engine.quality_card(id),
            formats: formats(&export),
            bundle,
        })
    }
}

/// The formats without a part: what a parts list can be downloaded in.
pub fn formats_of_lists() -> Vec<Format> {
    describe(|_| vec![])
}

fn formats(part: &PartBundle) -> Vec<Format> {
    describe(|target| target.plan(part, &Profile::default()).losses)
}

fn describe(losses: impl Fn(&dyn zs_target::Target) -> Vec<Loss>) -> Vec<Format> {
    zs_target::targets()
        .iter()
        .filter(|target| target.id() != "web")
        .map(|target| {
            let descriptor = target.descriptor();
            Format {
                id: descriptor.id,
                label: descriptor.label,
                format: descriptor.format,
                experimental: descriptor.experimental,
                evidence: descriptor.evidence,
                losses: losses(target.as_ref()),
            }
        })
        .collect()
}

/// The preferred model of each kind, as an export takes them.
fn part_bundle(bundle: &BundleView) -> PartBundle {
    PartBundle {
        record: bundle.record.clone(),
        footprint: bundle.footprints.first().map(|(_, footprint)| footprint.clone()),
        symbol: bundle.symbols.first().map(|(_, symbol)| symbol.clone()),
        body: bundle.bodies.first().map(|(_, body)| body.clone()),
        pin_map: bundle.pin_map.clone(),
        facts: Default::default(),
        model_files: vec![],
    }
}

fn missing(bundle: &BundleView, proposed: bool) -> Vec<MissingModel> {
    [
        ("symbol", bundle.symbols.is_empty()),
        ("footprint", bundle.footprints.is_empty()),
        ("body", bundle.bodies.is_empty()),
    ]
    .into_iter()
    .filter(|(_, is_missing)| *is_missing)
    .map(|(kind, _)| {
        let answers = || {
            bundle
                .answers
                .iter()
                .filter(|(route, _)| makes(route, kind))
                .map(|(_, answer)| answer)
        };
        let waiting = answers().any(|answer| matches!(answer, Answer::Pending { .. }));
        let reasons: Vec<zs_derive::Reason> = answers()
            .filter_map(|answer| match answer {
                Answer::Impossible { reasons } => Some(reasons.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        let explanation = (!waiting && !reasons.is_empty()).then(|| explain(kind, &reasons, proposed));
        MissingModel { kind, explanation }
    })
    .collect()
}

/// Whether a route such as `import.kicad.symbol@1` or `body.model@1` makes this kind of model.
fn makes(route: &str, kind: &str) -> bool {
    let rule = route.split('@').next().unwrap_or_default();
    rule.split('.').any(|part| part == kind)
}

fn pins(part: &PartBundle, table: &[PinView]) -> Vec<PinRow> {
    let mut rows: BTreeMap<String, PinRow> = BTreeMap::new();
    for pin in part.symbol.iter().flat_map(|symbol| symbol.pins()) {
        rows.entry(pin.number.clone()).or_insert_with(|| PinRow {
            number: pin.number.clone(),
            pads: part.pads_of(pin),
            name: pin.name.clone(),
            pin_type: Some(pin.pin_type),
            functions: pin.alternates.iter().map(|function| function.name.clone()).collect(),
            description: String::new(),
            datasheet_name: None,
            in_symbol: true,
            in_datasheet: false,
        });
    }
    for pin in table {
        // A pin by convention (a diode, a crystal) has no page. It fills a gap and corrects no symbol.
        let read = pin.page.is_some();
        if !read && rows.contains_key(&pin.number) {
            continue;
        }
        let row = rows.entry(pin.number.clone()).or_insert_with(|| PinRow {
            number: pin.number.clone(),
            pads: vec![],
            name: pin.name.clone(),
            pin_type: pin.pin_type,
            functions: vec![],
            description: String::new(),
            datasheet_name: None,
            in_symbol: false,
            in_datasheet: false,
        });
        row.in_datasheet = read;
        row.description = pin.description.clone();
        if bare(&row.name) != bare(&pin.name) {
            row.datasheet_name = Some(pin.name.clone());
        }
    }
    let mut rows: Vec<PinRow> = rows.into_values().collect();
    rows.sort_by(|a, b| natural(&a.number, &b.number));
    rows
}

/// A pin name without markup and separators, for telling a spelling from another name.
fn bare(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric() || "+-".contains(*c))
        .flat_map(char::to_lowercase)
        .collect()
}
