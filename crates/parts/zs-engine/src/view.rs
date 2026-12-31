//! Read models: plain serializable structs the surfaces render. The web app passes them as Inertia props,
//! the CLI prints them, MCP returns them as JSON.

pub use crate::mentions::{
    Asked, AskedAnswer, LookUp, MentionCounts, MentionView, NamedBy, PromotedBy, PromotionView, Verdict,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zs_connect::record::{Lifecycle, Packaging, Tax, Warehouse};
use zs_model::{Claim, Hash, Id, Key, Licence, Value};
use zs_overlap::Reduced;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SyncReport {
    pub connection: String,
    pub listed: usize,
    pub new: usize,
    pub changed: usize,
    pub unchanged: usize,
    pub gone: usize,
    pub identities_created: usize,
    pub claims_written: usize,
    pub artifacts_written: usize,
    pub candidates: usize,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SearchQuery {
    pub text: String,
    pub source: Option<String>,
    pub licence_class: Option<String>,
    pub verification: Option<String>,
    pub in_stock: bool,
    pub category: Option<String>,
    pub package: Option<String>,
    pub limit: usize,
    pub offset: usize,
    /// As the facet writes it.
    pub manufacturer: Option<String>,
    pub has_symbol: bool,
    pub has_footprint: bool,
    pub has_body: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PartHit {
    pub id: Id,
    pub mpn: String,
    pub manufacturer: String,
    pub description: String,
    pub package: Option<String>,
    pub category: Option<String>,
    pub sources: Vec<String>,
    pub orderables: Vec<String>,
    pub stock: Option<i64>,
    pub verification: String,
    pub open_conflicts: usize,
    /// Hashes of already-derived thumbnails (never derived for a list).
    pub symbol: Option<Hash>,
    pub footprint: Option<Hash>,
    pub body: Option<Hash>,
    /// The lowest price among the recorded offers in stock; a list never asks a distributor.
    pub best_offer: Option<BestOffer>,
    /// The licence classes of the values shown, the strictest last.
    pub licence_classes: Vec<String>,
    /// Checks of the quality card that failed.
    pub checks_failed: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BestOffer {
    pub connection: String,
    pub sku: String,
    /// The smallest quantity that can be ordered.
    pub quantity: u64,
    pub unit_price: f64,
    pub currency: String,
    pub fetched: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SearchPage {
    pub hits: Vec<PartHit>,
    pub total: usize,
    /// `maker`, `category` and `package`: values with their counts under all other filters.
    pub facets: BTreeMap<String, Vec<(String, usize)>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AlternateView {
    pub part: PartHit,
    pub grade: zs_alternates::Grade,
    pub differences: Vec<zs_alternates::Difference>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AlternatesView {
    /// Best first.
    pub alternates: Vec<AlternateView>,
    /// The same function, but worse in at least one property.
    pub rejected: Vec<AlternateView>,
    /// Parts looked at, of all in the category.
    pub compared: usize,
    pub of: usize,
    /// Why nothing was compared at all.
    pub not_compared: Option<String>,
}

/// A row of a part's pin table.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PinView {
    pub number: String,
    pub name: String,
    pub pin_type: Option<zs_ir::PinType>,
    pub description: String,
    /// Page of the datasheet; `None` for pins by convention.
    pub page: Option<u32>,
}

/// A parts list with what to buy where.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ListView {
    #[serde(flatten)]
    pub priced: zs_bom::PricedList,
    /// Rows that name no part, with their text.
    pub skipped: Vec<(u64, String)>,
    /// Distributors that gave no answer about a part.
    pub unanswered: Vec<(Id, OfferAnswer)>,
    /// Where the exchange rates come from and of which day they are, when something was converted.
    pub rate_source: Option<String>,
    pub rate_date: Option<String>,
}

/// One library for many parts, its files not stored anywhere.
#[derive(Clone, Debug, Serialize)]
pub struct LibraryView {
    pub target: String,
    pub format: String,
    #[serde(skip)]
    pub files: Vec<(String, Vec<u8>)>,
    pub parts: Vec<zs_target::library::LibraryEntry>,
    pub refused: Vec<zs_target::library::RefusedPart>,
    /// What stayed out of the library and why: not made yet, impossible, or not allowed to leave.
    pub left_out: Vec<(Id, zs_target::Loss)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClaimView {
    pub claim: Claim,
    pub licence: Licence,
    pub chosen: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PropertyView {
    pub property: String,
    pub reduced: Reduced,
    pub display: String,
    pub claims: Vec<ClaimView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArtifactView {
    pub hash: Hash,
    pub kind: String,
    pub media_type: String,
    pub subject: Option<Id>,
    pub origin: String,
    pub inputs: Vec<Hash>,
    pub licence: Licence,
    pub labels: Vec<String>,
    pub size: u64,
    pub created: String,
    /// Whether the bytes may be shown or downloaded on the web.
    pub viewable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderableView {
    pub id: Id,
    pub connection: String,
    pub sku: String,
    pub library: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CandidateView {
    pub other: Id,
    pub other_label: String,
    pub score: f32,
    pub reason: String,
    pub advice: String,
    pub resolved: Option<String>,
}

/// The package of a part as its outline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackageView {
    /// Canonical form (`so-8_3.9x4.9_p1.27_s6_ccw`); `None` for a name no outline is known for.
    pub outline: Option<String>,
    pub label: String,
    /// Why the outline is an assumption and what else it could be; `None` when the sources settle it.
    pub assumed: Option<String>,
    /// The outlines the name can mean when no source decides and none is usual enough to assume; `outline`
    /// is `None` then.
    pub open: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PartView {
    pub id: Id,
    pub label: String,
    pub keys: Vec<Key>,
    pub mpn: String,
    pub manufacturer: String,
    pub verification: String,
    pub orderables: Vec<OrderableView>,
    pub properties: Vec<PropertyView>,
    pub package: Option<PackageView>,
    pub packages: Vec<Id>,
    pub symbols: Vec<Id>,
    pub artifacts: Vec<ArtifactView>,
    pub candidates: Vec<CandidateView>,
    /// Why this is a part, if a datasheet named the number first.
    pub promotion: Option<PromotionView>,
    pub sources: Vec<String>,
    pub notices: String,
    /// The pin table, in the order of the datasheet.
    pub pins: Vec<PinView>,
    /// Pins read from the datasheet, but not surely enough: nothing is made from them until a person has
    /// accepted or corrected them.
    pub pin_proposal: Option<PinProposal>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PinProposal {
    /// The claim a [`ReviewDecision`] names.
    pub claim: u64,
    pub rows: Vec<PinView>,
    /// The share of readings like this one that are right.
    pub confidence: f32,
    /// What speaks against it, in words.
    pub doubts: Vec<String>,
    pub document: Option<Hash>,
    pub page: Option<u32>,
    /// Whether the licence allows showing the document.
    pub viewable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OfferView {
    pub connection: String,
    pub sku: String,
    pub mpn: String,
    pub manufacturer: String,
    pub stock: u64,
    pub moq: u64,
    /// `None` where the source states none; the quantity asked for may then be refused.
    pub order_multiple: Option<u64>,
    pub max_quantity: Option<u64>,
    pub currency: String,
    pub tax: Tax,
    pub price_breaks: Vec<(u64, f64)>,
    /// Every packaging this SKU can be ordered in.
    pub packaging: Vec<Packaging>,
    pub lead_time_days: Option<u32>,
    pub lifecycle: Lifecycle,
    pub url: Option<String>,
    /// Whether the maker authorises the seller; `None` unless the source states it.
    pub authorised: Option<bool>,
    pub region: Option<String>,
    pub warehouses: Vec<Warehouse>,
    pub fetched: String,
    pub expires: String,
    pub library: Option<String>,
    /// (fetched, stock, unit price at 1) per recorded fetch.
    pub history: Vec<(String, u64, Option<f64>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferState {
    Answered,
    /// It said no, or something nobody could read.
    NoAnswer,
    TimedOut,
}

/// What one distributor said about one of its numbers.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OfferAnswer {
    pub connection: String,
    /// Its name for people.
    pub distributor: String,
    /// Empty when it was asked for the part number instead of its own.
    pub sku: String,
    pub state: OfferState,
    /// Why there is no answer.
    pub reason: Option<String>,
    /// Without an answer these are the ones recorded last; their `fetched` says how old they are.
    pub offers: Vec<OfferView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EmissionView {
    pub target: String,
    pub format: String,
    pub files: Vec<(String, Hash)>,
    pub losses: Vec<zs_target::Loss>,
    pub notices: String,
    /// The artifact holding the emitted files (a zip-less bundle: JSON listing with blobs).
    pub artifact: Hash,
}

/// What the web renderers draw. Each artifact also comes with its hash and meta for `ViewMeta`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BundleView {
    pub part: Id,
    pub record: zs_ir::PartRecord,
    /// Footprints by origin (`generate.footprint@1`, `kicad`, `librepcb`), each with its artifact.
    pub footprints: Vec<(ArtifactView, zs_ir::Footprint)>,
    pub symbols: Vec<(ArtifactView, zs_ir::Symbol)>,
    pub bodies: Vec<(ArtifactView, zs_ir::Body)>,
    pub pin_map: Option<zs_ir::PinMap>,
    /// Losses of the web target and the answers for goals not ready (`Pending`, `Impossible`).
    pub losses: Vec<zs_target::Loss>,
    pub answers: Vec<(String, zs_derive::Answer)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LineageNode {
    pub hash: Hash,
    pub kind: String,
    pub origin: String,
    pub licence: String,
    pub root: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LineageView {
    pub nodes: Vec<LineageNode>,
    /// (input, output)
    pub edges: Vec<(Hash, Hash)>,
    pub roots: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewItem {
    pub subject: Id,
    pub label: String,
    pub property: String,
    pub reason: String,
    pub claims: Vec<ClaimView>,
    /// A page crop (artifact hash of the page image) and box, when an anchor exists.
    pub anchor_page: Option<(Hash, u32, Option<[f32; 4]>)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewDecision {
    pub subject: Id,
    pub property: String,
    /// `accept` (take the value of `claim`), `correct` (take `value`), `reject` (retract `claim`).
    /// For the property `mention`, `accept` makes the number a part and `reject` says there is none.
    pub action: String,
    pub claim: Option<u64>,
    pub value: Option<Value>,
    pub author: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConflictView {
    pub subject: Id,
    pub label: String,
    pub property: String,
    pub values: Vec<(String, String)>,
    pub chosen: String,
    pub why: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceView {
    pub id: String,
    pub name: String,
    pub capabilities: Vec<String>,
    pub latency: String,
    pub trust: f32,
    pub terms: zs_model::TermsRecord,
    pub last_sync: Option<SyncReport>,
    pub identities: usize,
    pub claims: usize,
    /// (property, agreed, total) against the gold set.
    pub reliability: Vec<(String, u32, u32)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Stats {
    pub head: u64,
    pub identities: Vec<(String, usize)>,
    pub claims: usize,
    pub artifacts: Vec<(String, usize)>,
    pub candidates_open: usize,
    pub conflicts_open: usize,
    pub jobs_queued: usize,
    pub parts_by_verification: Vec<(String, usize)>,
    /// Numbers only datasheets name; no parts, so not among the identities.
    pub mentions: MentionCounts,
    /// Parts that were mentions, by what confirmed them.
    pub promoted: Vec<(String, usize)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobView {
    pub key: String,
    pub subject: Id,
    pub kind: String,
    pub rule: String,
    pub status: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublishReport {
    pub version: String,
    pub parts: usize,
    pub artifacts: usize,
    pub refused: Vec<(Hash, String)>,
    pub manifest: Hash,
    pub notices: String,
    pub shards: Vec<ShardView>,
}

/// One manufacturer's part of a mirror, or the packages and symbols all of them share (`library`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShardView {
    pub name: String,
    /// Hash of the shard's manifest: equal while nothing in the shard changed.
    pub manifest: Hash,
    pub parts: usize,
    pub artifacts: usize,
    pub licences: Vec<String>,
}

/// What a pull from another installation's mirror brought.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PullReport {
    pub origin: String,
    /// Shards merged, and those that had not changed.
    pub shards: usize,
    pub unchanged: usize,
    /// Identities that were not known here.
    pub identities: usize,
    pub claims: usize,
    /// Claims of an earlier pull that the origin no longer states.
    pub withdrawn: usize,
    /// Claims whose terms, as they are known here, forbid keeping them.
    pub refused: usize,
    pub files: usize,
    pub candidates: usize,
}
