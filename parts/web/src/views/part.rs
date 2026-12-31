use std::collections::BTreeSet;

use serde::Serialize;
use zs_engine::Engine;
use zs_engine::view::{
    AlternateView, ArtifactView, OrderableView, PackageView, PartHit, PartView, PinProposal, PromotionView,
    PropertyView,
};
use zs_model::{Condition, Hash, Id};
use zs_overlap::Status;
use zs_schema::PropertyDef;

use super::search::{Quality, Thumbnails};

#[derive(Debug, Serialize)]
pub struct PartPage {
    pub id: Id,
    pub mpn: String,
    pub manufacturer: String,
    pub description: Option<String>,
    pub package: Option<PackageView>,
    pub category: Option<String>,
    pub quality: Quality,
    /// Properties whose sources disagree.
    pub conflicts: usize,
    /// Why it is a part, if a datasheet named the number before anything confirmed it.
    pub promotion: Option<PromotionView>,
    /// Pins read too uncertainly to use, until a person has compared them with the datasheet.
    pub pin_proposal: Option<PinProposal>,
    pub orderables: Vec<OrderableView>,
    pub specifications: Vec<Specification>,
    pub related: Related,
    pub datasheets: Vec<Datasheet>,
    pub datasheet_url: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Specification {
    /// The id the claims page lists it under.
    pub property: String,
    pub quantity: String,
    /// `abs_max`, `recommended`, `guaranteed`, `typical` or `nominal`; `None` for a source's own attribute.
    pub basis: Option<&'static str>,
    pub value: String,
    pub conditions: Vec<Condition>,
    /// The connection the shown value comes from.
    pub source: String,
    /// Independent sources that state the same value.
    pub confirmed_by: Vec<String>,
    /// Values of sources that disagree.
    pub disagreeing: Vec<OtherValue>,
    pub evidence: Option<Evidence>,
}

#[derive(Debug, Serialize)]
pub struct OtherValue {
    pub source: String,
    pub value: String,
}

#[derive(Debug, Serialize)]
pub struct Evidence {
    pub document: Hash,
    pub page: u32,
}

/// Parts related by their number. Whether one can replace the other is what [`AlternatesView`] says.
#[derive(Debug, Serialize)]
pub struct Related {
    /// The same number from other manufacturers.
    pub same_number: Vec<RelatedPart>,
    /// Other parts the datasheet's ordering table names.
    pub versions: Vec<RelatedPart>,
}

/// Parts that were compared with this one, loaded after the page: it reads up to some hundred parts.
#[derive(Debug, Serialize)]
pub struct AlternatesView {
    /// Best first.
    pub alternates: Vec<Alternate>,
    /// The same function, but worse in at least one property.
    pub rejected: Vec<Alternate>,
    pub compared: usize,
    pub of: usize,
    /// Why nothing was compared at all.
    pub not_compared: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Alternate {
    pub part: RelatedPart,
    pub grade: zs_alternates::Grade,
    pub differences: Vec<zs_alternates::Difference>,
}

#[derive(Debug, Serialize)]
pub struct RelatedPart {
    pub id: Id,
    pub mpn: String,
    pub manufacturer: String,
    pub package: Option<String>,
    pub stock: Option<i64>,
    pub models: Thumbnails,
}

#[derive(Debug, Serialize)]
pub struct Datasheet {
    pub hash: Hash,
    pub size: u64,
    pub fetched: String,
    /// Whether the licence allows showing the file here.
    pub viewable: bool,
    /// Uploaded by the user who looks at it.
    pub own: bool,
}

/// Facts of the header, links of the store and wording: no specification of the part.
const NOT_SPECIFICATIONS: [&str; 20] = [
    "mpn",
    "manufacturer",
    "category",
    "description",
    "keywords",
    "package_text",
    "names_part",
    "value",
    "reference",
    "footprint",
    "librepcb_device",
    "library",
    "stock",
    "moq",
    "price_breaks",
    "datasheet_url",
    "pad_count",
    "package",
    "pin_count",
    "pin_table.proposal",
];

impl PartPage {
    pub fn new(part: PartView, engine: &Engine) -> PartPage {
        let hit = engine.part_hit(&part.id);
        let text = |name: &str| {
            part.properties
                .iter()
                .find(|property| property.property == name)
                .map(|property| property.display.clone())
                .filter(|text| !text.is_empty())
        };
        PartPage {
            description: text("description"),
            category: text("category"),
            datasheet_url: text("datasheet_url"),
            package: part.package.clone(),
            quality: hit.as_ref().map_or(Quality::Unchecked, Quality::of),
            conflicts: part
                .properties
                .iter()
                .filter(|p| p.reduced.status == Status::Open)
                .count(),
            specifications: specifications(&part),
            related: Related::new(&part, engine),
            datasheets: part
                .artifacts
                .iter()
                .filter(|a| a.kind == "document")
                .map(Datasheet::new)
                .collect(),
            id: part.id,
            mpn: part.mpn,
            manufacturer: part.manufacturer,
            orderables: part.orderables,
            promotion: part.promotion,
            pin_proposal: part.pin_proposal,
        }
    }
}

/// The mirror of a distributor's catalogue repeats its attributes; the same statement once is enough.
fn specifications(part: &PartView) -> Vec<Specification> {
    let mut out: Vec<Specification> = Vec::new();
    for spec in part.properties.iter().filter_map(Specification::new) {
        let said = |other: &Specification| {
            (&other.quantity, other.basis, &other.value) == (&spec.quantity, spec.basis, &spec.value)
                && other.conditions == spec.conditions
        };
        if !out.iter().any(said) {
            out.push(spec);
        }
    }
    out
}
impl Specification {
    fn new(property: &PropertyView) -> Option<Specification> {
        let id = property.property.as_str();
        if NOT_SPECIFICATIONS.contains(&id) || id.starts_with("rel.") || id.starts_with("locator.") {
            return None;
        }
        let chosen = property
            .claims
            .iter()
            .find(|claim| claim.chosen)
            .or(property.claims.first())?;
        let claim = &chosen.claim;
        // A store written before the registry still has the first model's names.
        let current = zs_schema::migrate_claim(claim);
        let definition: Option<&PropertyDef> =
            zs_schema::get(id).or_else(|| zs_schema::get(&current.as_ref()?.property));
        let quantity = match definition {
            Some(definition) => definition.quantity.to_owned(),
            None => zs_schema::parse_free(id)
                .map_or(id.trim_start_matches("attr."), |(_, raw)| raw)
                .to_owned(),
        };
        let open = property.reduced.status == Status::Open;
        Some(Specification {
            property: id.to_owned(),
            quantity,
            basis: definition
                .and_then(|definition| definition.basis)
                .map(|basis| basis.suffix()),
            value: property.display.clone(),
            conditions: current.map_or_else(|| claim.conditions.clone(), |current| current.conditions),
            source: claim.source.connection.clone(),
            confirmed_by: property.reduced.confirmations.clone(),
            disagreeing: property
                .claims
                .iter()
                .filter(|other| open && !other.chosen)
                .map(|other| OtherValue {
                    source: other.claim.source.connection.clone(),
                    value: other.claim.value.to_string(),
                })
                .filter(|other| other.value != property.display)
                .collect(),
            evidence: claim.evidence.first().map(|anchor| Evidence {
                document: anchor.document.clone(),
                page: anchor.page,
            }),
        })
    }
}

impl Related {
    fn new(part: &PartView, engine: &Engine) -> Related {
        let mut seen = BTreeSet::from([&part.id]);
        // Candidates also link symbols; only parts have a hit.
        let versions = engine.named_in_datasheet(&part.id);
        let versions = versions
            .iter()
            .filter(|id| seen.insert(id))
            .filter_map(|id| engine.part_hit(id))
            .map(RelatedPart::from)
            .collect();
        let same_number = part
            .candidates
            .iter()
            .filter(|candidate| seen.insert(&candidate.other))
            .filter_map(|candidate| engine.part_hit(&candidate.other))
            .map(RelatedPart::from)
            .collect();
        Related { same_number, versions }
    }
}

impl From<PartHit> for RelatedPart {
    fn from(hit: PartHit) -> RelatedPart {
        RelatedPart {
            models: Thumbnails::of(&hit),
            id: hit.id,
            mpn: hit.mpn,
            manufacturer: hit.manufacturer,
            package: hit.package,
            stock: hit.stock,
        }
    }
}

impl AlternatesView {
    pub fn load(engine: &Engine, id: &Id) -> Result<AlternatesView, String> {
        let found = engine.alternates(id)?;
        Ok(AlternatesView {
            alternates: found.alternates.into_iter().map(Alternate::from).collect(),
            rejected: found.rejected.into_iter().map(Alternate::from).collect(),
            compared: found.compared,
            of: found.of,
            not_compared: found.not_compared,
        })
    }
}

impl From<AlternateView> for Alternate {
    fn from(alternate: AlternateView) -> Alternate {
        Alternate {
            part: alternate.part.into(),
            grade: alternate.grade,
            differences: alternate.differences,
        }
    }
}

impl Datasheet {
    fn new(artifact: &ArtifactView) -> Datasheet {
        Datasheet {
            hash: artifact.hash.clone(),
            size: artifact.size,
            fetched: artifact.created.clone(),
            viewable: artifact.viewable,
            own: artifact.origin.starts_with("upload."),
        }
    }
}
