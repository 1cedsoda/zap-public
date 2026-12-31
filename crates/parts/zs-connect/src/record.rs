use serde::{Deserialize, Serialize};
use zs_model::{ArtifactKind, Condition, EntityKind, Hash, Key, Time, Value};
use zs_schema::Mapped;

/// Which identity a fact is about: the record's own or its parent's (an orderable's part).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Own,
    Parent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub target: Target,
    pub property: String,
    pub value: Value,
    pub conditions: Vec<Condition>,
    /// Where the source got it, if not its own.
    pub upstream: Option<String>,
}

impl Fact {
    /// A source's field as its table maps it (`zs-schema`).
    pub fn mapped(target: Target, m: Mapped) -> Fact {
        Fact {
            target,
            property: m.property,
            value: m.value,
            conditions: m.conditions,
            upstream: None,
        }
    }
    pub fn own(property: &str, value: Value) -> Fact {
        Fact {
            target: Target::Own,
            property: property.into(),
            value,
            conditions: vec![],
            upstream: None,
        }
    }
    pub fn parent(property: &str, value: Value) -> Fact {
        Fact {
            target: Target::Parent,
            property: property.into(),
            value,
            conditions: vec![],
            upstream: None,
        }
    }
    pub fn with_upstream(mut self, upstream: impl Into<String>) -> Fact {
        self.upstream = Some(upstream.into());
        self
    }
    pub fn with_conditions(mut self, c: Vec<Condition>) -> Fact {
        self.conditions = c;
        self
    }
}

/// A file a record carries, already read, or a locator to fetch later through [`crate::Provider::document`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileRef {
    pub kind: ArtifactKind,
    pub name: String,
    pub media_type: String,
    pub target: Target,
    /// Inline bytes for small files (library sources); `None` means pull on demand via `locator`.
    #[serde(with = "opt_bytes")]
    pub bytes: Option<Vec<u8>>,
    pub locator: Option<String>,
    pub upstream: Option<String>,
}

/// A relation to another identity by key: `footprint` from a symbol to a package, `package` from a part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub relation: String,
    pub entity: EntityKind,
    pub keys: Vec<Key>,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parent {
    pub entity: EntityKind,
    pub keys: Vec<Key>,
    pub label: String,
}

/// One record of one source, as the source sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub key: String,
    pub entity: EntityKind,
    pub label: String,
    pub keys: Vec<Key>,
    pub parent: Option<Parent>,
    pub facts: Vec<Fact>,
    pub files: Vec<FileRef>,
    pub links: Vec<Link>,
}

impl Record {
    /// A fingerprint over everything the record states, for change detection between syncs. Volatile
    /// values (stock) are excluded: they are offers, not master data.
    pub fn fingerprint(&self) -> Hash {
        let mut stable = self.clone();
        stable.facts.retain(|f| !VOLATILE.contains(&f.property.as_str()));
        Hash::of(&serde_json::to_vec(&stable).expect("record serializes"))
    }
}

pub const VOLATILE: &[&str] = &["stock", "price_breaks"];

/// What to list. Keywords drive search-shaped sources; `mpns` and `packages` let library-shaped sources
/// import only what the store already knows about (pull-based scope).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ListScope {
    pub keywords: Vec<String>,
    pub mpns: Vec<String>,
    /// Numbers only a datasheet names. A source lists what carries exactly this number: whatever merely
    /// starts like it confirms nothing.
    pub mentions: Vec<String>,
    pub packages: Vec<String>,
    pub per_keyword: usize,
    /// Also what the store does not know: every part of a maker that the source names.
    pub catalogue: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceBreak {
    pub quantity: u64,
    pub unit_price: f64,
}

/// Whether a source's prices contain sales tax. `Unstated` where its documentation does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tax {
    Excluded,
    #[default]
    Unstated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Packaging {
    CutTape,
    Reel,
    /// A reel the distributor winds to the ordered quantity, usually for a fee.
    CustomReel,
    Tray,
    Tube,
    Bulk,
    Other(String),
}

impl Packaging {
    /// Distributors name the same packaging differently (`Cut Tape (CT)`, `MouseReel`, `Digi-Reel®`).
    pub fn parse(text: &str) -> Packaging {
        let t = text.to_lowercase();
        if t.contains("digi-reel") || t.contains("mousereel") || t.contains("re-reel") {
            Packaging::CustomReel
        } else if t.contains("cut tape") {
            Packaging::CutTape
        } else if t.contains("reel") {
            Packaging::Reel
        } else if t.contains("tray") {
            Packaging::Tray
        } else if t.contains("tube") {
            Packaging::Tube
        } else if t.contains("bulk") {
            Packaging::Bulk
        } else {
            Packaging::Other(text.trim().to_owned())
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    Active,
    NotForNewDesigns,
    /// Last orders are taken or announced.
    EndOfLife,
    Obsolete,
    /// The source says nothing, or something we do not know how to read.
    #[default]
    Unknown,
}

impl Lifecycle {
    pub fn parse(text: &str) -> Lifecycle {
        let t = text.to_lowercase();
        if t.contains("obsolete") || t.contains("discontinued") || t.contains("no longer") {
            Lifecycle::Obsolete
        } else if t.contains("not for new") || t.contains("nrnd") {
            Lifecycle::NotForNewDesigns
        } else if t.contains("end of life") || t.contains("last time buy") {
            Lifecycle::EndOfLife
        } else if t == "active" || t == "stocked" {
            Lifecycle::Active
        } else {
            Lifecycle::Unknown
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warehouse {
    pub name: String,
    pub stock: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub connection: String,
    pub sku: String,
    pub mpn: String,
    pub manufacturer: String,
    pub stock: u64,
    pub moq: u64,
    /// `None` where the source does not state one; the quantity asked for may then be refused.
    #[serde(default)]
    pub order_multiple: Option<u64>,
    #[serde(default)]
    pub max_quantity: Option<u64>,
    pub currency: String,
    #[serde(default)]
    pub tax: Tax,
    pub price_breaks: Vec<PriceBreak>,
    /// Every packaging this SKU can be ordered in.
    #[serde(default)]
    pub packaging: Vec<Packaging>,
    /// Lead time when the stock does not cover the order.
    #[serde(default)]
    pub lead_time_days: Option<u32>,
    #[serde(default)]
    pub lifecycle: Lifecycle,
    #[serde(default)]
    pub url: Option<String>,
    /// Whether the seller is authorised by the manufacturer; `None` unless the source states it.
    #[serde(default)]
    pub authorised: Option<bool>,
    /// The regional store the price and stock are for.
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub warehouses: Vec<Warehouse>,
    /// Offers recorded before this field existed read as the epoch, so they count as stale.
    #[serde(default)]
    pub fetched_at: Time,
    pub attributes: Vec<(String, String)>,
}

impl Offer {
    /// An offer that states only what every source states; the rest is unknown until set.
    pub fn new(connection: &str, sku: &str, manufacturer: &str, mpn: &str) -> Offer {
        Offer {
            connection: connection.to_owned(),
            sku: sku.to_owned(),
            mpn: mpn.to_owned(),
            manufacturer: manufacturer.to_owned(),
            stock: 0,
            moq: 1,
            order_multiple: None,
            max_quantity: None,
            currency: String::new(),
            tax: Tax::Unstated,
            price_breaks: vec![],
            packaging: vec![],
            lead_time_days: None,
            lifecycle: Lifecycle::Unknown,
            url: None,
            authorised: None,
            region: None,
            warehouses: vec![],
            fetched_at: zs_model::now(),
            attributes: vec![],
        }
    }
}

mod opt_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(b) => s.serialize_some(&zs_model::Hash::of(b).0),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<u8>>, D::Error> {
        let _ = Option::<String>::deserialize(d)?;
        Ok(None)
    }
}
