//! The inputs of the quality card (`zs_check::card`) from the part world. It only uses what is derived
//! already, so a list may ask for the card of every part it shows.

use crate::util::*;
use crate::{Engine, extent};
use std::collections::BTreeMap;
use zs_check::card::{
    self, BodyExtent, CardInput, CardStatus, Dimensions, InputFact, PadOrder, PinTable, QualityCard, TablePin,
};
use zs_derive::{Goal, Reader};
use zs_identity::{Numbering, Outline};
use zs_ir::{Body, BodyShape, Footprint, PinMap, Pt, Symbol};
use zs_model::{Artifact, ArtifactKind as K, Hash, Id, Scope};
use zs_overlap::Reduced;
use zs_store::Reads;

/// The values the drawings rest on.
const INPUTS: [&str; 3] = ["package", "pitch", "pin_count"];

fn dimensions(outline: &Outline, label: &str, assumed: Option<String>) -> Dimensions {
    let point = |(x, y): (f64, f64)| Pt::new(x, y);
    let standard = outline.standard().map(|s| format!("{label}, {s}"));
    Dimensions {
        source: standard.unwrap_or_else(|| label.to_owned()),
        assumed,
        // A tab tied to a lead is drawn with that lead's number.
        terminals: Some(outline.pins() - u32::from(outline.exposed_pad.is_some())),
        pitch: outline.pitch,
        lead_span: outline.family.leaded().then_some(outline.lead_span),
        body: Some(point(outline.body)),
        exposed_pad: outline.exposed_pad.map(point),
        order: Some(match outline.numbering {
            Numbering::CounterClockwise => PadOrder::CounterClockwise,
            Numbering::Row => PadOrder::Row,
            Numbering::TabIs(n) => PadOrder::Tab(n.to_string()),
            Numbering::Polarized { cathode } => PadOrder::Polarized {
                marked: cathode.to_string(),
            },
        }),
    }
}

fn library(origin: &str) -> Option<&'static str> {
    if origin.contains("librepcb") {
        Some("LibrePCB")
    } else if origin.contains("kicad") {
        Some("KiCad")
    } else {
        None
    }
}

/// The pin table as the extraction stores it, with whether it comes from a datasheet.
pub(crate) fn pin_table(e: &Engine, p: &Reader, part: &Id) -> (Vec<zs_extract::PinRow>, bool) {
    let found = p
        .cached(&Goal::new(part.clone(), K::PinTable))
        .and_then(|a| a.artifact().cloned());
    let Some(h) = found else {
        return (vec![], false);
    };
    let read = p
        .artifact(&h)
        .is_some_and(|a| !a.labels.iter().any(|l| l == "convention"));
    (e.decode(&h).unwrap_or_default(), read)
}

impl Engine {
    /// Where a body lies over the board, measured once per model file.
    fn body_extent(&self, p: &Reader, body: &Body) -> Option<BodyExtent> {
        let BodyShape::Model { artifact, format } = &body.shape else {
            return BodyExtent::of(body);
        };
        let hash = Hash(artifact.clone());
        let public = |a: &Artifact| a.scope == Scope::Public;
        p.artifact(&hash).filter(|a| public(a))?;
        let known = self.extents.borrow().get(&hash).copied();
        let bounds = known.unwrap_or_else(|| {
            let bytes = self.store.read_artifact(&hash).ok();
            let b = bytes.and_then(|b| extent::of_file(format, &b));
            self.extents.borrow_mut().insert(hash, b);
            b
        });
        let b = extent::placed(bounds?, body)?;
        Some(BodyExtent {
            lo: b.lo,
            hi: b.hi,
            pin1: None,
        })
    }

    pub(crate) fn card(&self, p: &Reader, part: &Id, reduced: &BTreeMap<String, Reduced>) -> QualityCard {
        let made = |kind| {
            p.cached(&Goal::new(part.clone(), kind))
                .and_then(|a| a.artifact().cloned())
        };
        let main = made(K::Footprint);
        let footprint: Option<Footprint> = main.as_ref().and_then(|h| self.decode(h));
        let symbol: Option<Symbol> = made(K::Symbol).and_then(|h| self.decode(&h));
        let pin_map: Option<PinMap> = made(K::PinMap).and_then(|h| self.decode(&h));
        let body: Option<Body> = made(K::Body).and_then(|h| self.decode(&h));
        let libraries: Vec<(String, Footprint)> = p
            .derived(part, K::Footprint)
            .iter()
            .filter(|a| Some(&a.hash) != main.as_ref())
            .filter_map(|a| Some((library(&a.origin)?.to_owned(), self.decode(&a.hash)?)))
            .collect();
        let (rows, from_datasheet) = pin_table(self, p, part);
        let pins = (!rows.is_empty()).then(|| PinTable {
            source: if from_datasheet {
                "datasheet".into()
            } else {
                "convention".into()
            },
            assumed: (!from_datasheet).then(|| "the usual pins of such a part".into()),
            pins: rows
                .into_iter()
                .map(|r| TablePin {
                    number: r.number,
                    name: r.name,
                    pin_type: r.pin_type,
                })
                .collect(),
        });
        let said = package_statement(p, part);
        let outline = said.as_ref().and_then(|s| s.outline());
        let open = said.as_ref().and_then(|s| s.resolved.assumed());
        // Without an outline nothing was assumed: the footprint, if any, comes from a library.
        let assumed = open.clone().filter(|_| outline.is_some());
        let dimensions = said
            .as_ref()
            .zip(outline)
            .map(|(s, o)| dimensions(o, &s.name, assumed.clone()));
        let inputs: Vec<InputFact> = INPUTS
            .iter()
            .filter_map(|name| {
                let r = reduced.get(*name)?;
                Some(InputFact {
                    property: (*name).to_owned(),
                    value: r.value.to_string(),
                    sources: r.confirmations.clone(),
                    assumed: assumed.clone().filter(|_| *name == "package"),
                })
            })
            .collect();
        let mut out = card::quality_card(&CardInput {
            footprint: footprint.as_ref(),
            symbol: symbol.as_ref(),
            pin_map: pin_map.as_ref(),
            body: body.as_ref().and_then(|b| self.body_extent(p, b)),
            dimensions: dimensions.as_ref(),
            pin_table: pins.as_ref(),
            libraries: &libraries,
            inputs: &inputs,
        });
        // "No dimensions known" hides which of the two it is: a choice nobody made, or a drawing we lack.
        if let (Some(s), None) = (&said, outline)
            && let Some(item) = out.items.iter_mut().find(|i| i.id == "pads.package")
            && item.status == CardStatus::NotChecked
        {
            item.detail = match open {
                Some(why) => format!("the package {} is not settled: {why}", s.name),
                None => format!("the package {} is known by name, its dimensions are not", s.name),
            };
        }
        out
    }
}
