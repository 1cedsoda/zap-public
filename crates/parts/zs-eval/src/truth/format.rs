//! The label file as types. `data/truth/FORMAT.md` is the contract, shared with the synthetic set; an
//! unknown field is an error, because a misspelt one would be a label nobody ever compares.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;

pub const VERSION: u32 = 1;
pub type Bbox = [f64; 4];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabelFile {
    pub version: u32,
    pub case: String,
    pub document: Source,
    pub manufacturer: String,
    /// Of taxonomy.toml: which sections are asked. Files from before guideline 3 have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Of classes.toml: which ratings are asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    pub target: Target,
    pub labels: Labels,
    pub provenance: Provenance,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub sha256: String,
    pub url: Option<String>,
    pub pages: u32,
    pub language: Option<String>,
    pub revision: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub part: String,
    pub package_as_printed: String,
    /// Without the exposed pad, also where the document gives the pad a number.
    pub terminals: u32,
    pub package_code: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Labels {
    pub pin_pages: Vec<u32>,
    pub drawing_pages: Vec<u32>,
    pub rating_pages: Vec<u32>,
    pub ordering_pages: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_pages: Option<Vec<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanical_pages: Option<Vec<u32>>,
    pub pins: Vec<Pin>,
    pub pins_complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins_sampled: Option<Vec<String>>,
    /// The sheet leaves the pinout to another file; `pins` is empty then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins_not_stated: Option<bool>,
    pub package: Package,
    pub land_pattern: LandPattern,
    pub ratings: Vec<Rating>,
    pub ordering: Vec<Order>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<Stated<Vec<Table>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codes: Option<Stated<Codes>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contacts: Option<Stated<Contacts>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<Node>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanical: Option<Stated<Vec<Mechanical>>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub number: String,
    pub name: Fact<String>,
    pub r#type: Option<Fact<String>>,
    pub function: Option<Fact<String>>,
    /// The bank or port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Fact<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#use: Option<Fact<Use>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternates: Option<Fact<Vec<Alternate>>>,
}

/// Of a configurable part: free for the design, reserved, or free after start-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Use {
    User,
    Dedicated,
    Both,
}

/// A function in a column of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alternate {
    pub heading: String,
    pub name: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub family_as_printed: Fact<String>,
    pub standard: Option<Fact<String>>,
    pub dimensions: Vec<Dimension>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Meaning {
    Pitch,
    LeadSpan,
    BodyLength,
    BodyWidth,
    Height,
    Standoff,
    LeadWidth,
    LeadLength,
    LeadThickness,
    PadLength,
    PadWidth,
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    /// The letter in the drawing; `None` where the number stands at the line itself.
    pub symbol: Option<String>,
    pub meaning: Meaning,
    pub value: Fact<Span>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub min: Option<f64>,
    pub nom: Option<f64>,
    pub max: Option<f64>,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum LandPattern {
    Dimensions(Vec<Dimension>),
    NotStated { not_stated: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    AbsMax,
    Recommended,
    Guaranteed,
    Typical,
    /// What the part is sold as.
    Nominal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rating {
    pub quantity: String,
    pub basis: Basis,
    /// The node it is stated for; the whole part without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    pub conditions: Vec<Condition>,
    pub value: Fact<Limits>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub name: String,
    pub value: String,
    pub unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub min: Option<f64>,
    pub typ: Option<f64>,
    pub max: Option<f64>,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub number: Fact<String>,
    pub package_as_printed: Fact<String>,
    pub terminals: Option<Fact<u32>>,
    pub packing: Option<Fact<String>>,
}

/// What a cell, an option of a code or a mechanical fact says: a number with its limits, words, or several.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Amount {
    Number(Span),
    Words { words: String },
    List { list: Vec<Amount> },
}

/// A section, or `{"not_stated": true}` for all of it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Stated<T> {
    Given(T),
    NotStated { not_stated: bool },
}

impl<T> Stated<T> {
    pub fn given(&self) -> Option<&T> {
        match self {
            Stated::Given(x) => Some(x),
            Stated::NotStated { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    /// `p<page>-<n>`: the n-th table of the page it begins on.
    pub id: String,
    /// What a row is chosen by; quantities.toml has the words.
    pub key: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// Every cell is labelled, not only the drawn ones.
    pub complete: bool,
    /// The rows on each page, needed to repeat the draw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extent: Option<Vec<Extent>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Extent {
    pub page: u32,
    pub rows: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub heading: String,
    pub quantity: Option<String>,
    pub basis: Option<Basis>,
    pub unit: Option<String>,
    pub conditions: Vec<Condition>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub key: String,
    /// Page and row on that page, where only drawn cells are labelled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[u32; 2]>,
    /// `None`: not drawn.
    pub cells: Vec<Option<Fact<Amount>>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Codes {
    pub number: String,
    pub positions: Vec<Position>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    /// Of the target; empty where it leaves the position out.
    pub code: String,
    /// The separator printed in front.
    pub before: String,
    pub meaning: String,
    pub options: Vec<CodeOption>,
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeOption {
    pub code: String,
    pub means: Fact<Amount>,
}

/// Terminals that are joined, each group once.
pub type Joined = Vec<Vec<String>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contacts {
    /// What is joined in every position, and not repeated there.
    pub always: Option<Fact<Joined>>,
    pub positions: Vec<ContactPosition>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactPosition {
    pub name: String,
    /// Whether it springs back from here; `None` where the sheet does not tell.
    pub returns: Option<bool>,
    pub joined: Fact<Joined>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Unit,
    Group,
    Feature,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    pub level: Level,
    /// Of nodes.toml, as are the roles.
    pub r#trait: String,
    pub count: u32,
    pub roles: Vec<Role>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub role: String,
    pub terminals: Fact<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mechanical {
    /// The node it is stated for; the whole part without one.
    pub on: Option<String>,
    pub quantity: String,
    pub basis: Basis,
    pub conditions: Vec<Condition>,
    /// What a position is measured from.
    #[serde(default)]
    pub from: Option<String>,
    pub value: Fact<Amount>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub guideline: String,
    pub labellers: Vec<Labeller>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<Decided>,
    /// What a labeller has to say that no field holds, such as a pin count that contradicts the target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Labeller {
    pub name: String,
    pub model: Option<String>,
    pub version: Option<String>,
    pub date: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decided {
    pub field: String,
    pub chosen: String,
    pub by: String,
    pub reason: String,
    pub a: Value,
    pub b: Value,
}

/// What the document says about one thing, with the place.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Fact<T> {
    Read {
        value: T,
        page: u32,
        bbox: Bbox,
        text: String,
    },
    /// Every value counts as right.
    Ambiguous {
        ambiguous: Vec<T>,
        reason: String,
        page: u32,
        bbox: Bbox,
    },
    /// Printed there, but a watermark or the scan hides it: not scored, whatever a method answers.
    Unreadable {
        unreadable: bool,
        page: u32,
        bbox: Bbox,
    },
    NotStated {
        not_stated: bool,
    },
}

impl<T> Fact<T> {
    /// The values that count as right; none when the document does not state it or hides it. A score has to
    /// tell these two apart.
    pub fn values(&self) -> &[T] {
        match self {
            Fact::Read { value, .. } => std::slice::from_ref(value),
            Fact::Ambiguous { ambiguous, .. } => ambiguous,
            Fact::Unreadable { .. } => &[],
            Fact::NotStated { .. } => &[],
        }
    }
}

// By hand: a derived untagged enum only says that nothing matched, and a labeller has to repair the file.
impl<'de, T: DeserializeOwned> Deserialize<'de> for Fact<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Read<T> {
            value: T,
            page: u32,
            bbox: Bbox,
            text: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Ambiguous<T> {
            ambiguous: Vec<T>,
            reason: String,
            page: u32,
            bbox: Bbox,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Unreadable {
            unreadable: bool,
            page: u32,
            bbox: Bbox,
        }
        let v = Value::deserialize(d)?;
        let shown = v.to_string();
        let bad = |e: serde_json::Error| D::Error::custom(format!("{e} in {shown}"));
        if v.get("not_stated").is_some() {
            not_stated(&v).map_err(D::Error::custom)?;
            Ok(Fact::NotStated { not_stated: true })
        } else if v.get("unreadable").is_some() {
            let u: Unreadable = serde_json::from_value(v).map_err(bad)?;
            if !u.unreadable {
                return Err(D::Error::custom(format!(
                    "`unreadable` can only be true in {shown}"
                )));
            }
            Ok(Fact::Unreadable {
                unreadable: true,
                page: u.page,
                bbox: u.bbox,
            })
        } else if v.get("ambiguous").is_some() {
            let a: Ambiguous<T> = serde_json::from_value(v).map_err(bad)?;
            Ok(Fact::Ambiguous {
                ambiguous: a.ambiguous,
                reason: a.reason,
                page: a.page,
                bbox: a.bbox,
            })
        } else {
            let r: Read<T> = serde_json::from_value(v).map_err(bad)?;
            Ok(Fact::Read {
                value: r.value,
                page: r.page,
                bbox: r.bbox,
                text: r.text,
            })
        }
    }
}

// By hand for the same reason.
impl<'de> Deserialize<'de> for Amount {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Words {
            words: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct List {
            list: Vec<Amount>,
        }
        let v = Value::deserialize(d)?;
        let shown = v.to_string();
        if v.get("words").is_some() {
            serde_json::from_value(v).map(|w: Words| Amount::Words { words: w.words })
        } else if v.get("list").is_some() {
            serde_json::from_value(v).map(|l: List| Amount::List { list: l.list })
        } else {
            serde_json::from_value(v).map(Amount::Number)
        }
        .map_err(|e| D::Error::custom(format!("{e} in {shown}")))
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Stated<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        if v.get("not_stated").is_some() {
            not_stated(&v).map_err(D::Error::custom)?;
            return Ok(Stated::NotStated { not_stated: true });
        }
        serde_json::from_value(v)
            .map(Stated::Given)
            .map_err(D::Error::custom)
    }
}
impl<'de> Deserialize<'de> for LandPattern {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        if v.is_array() {
            return serde_json::from_value(v)
                .map(LandPattern::Dimensions)
                .map_err(|e| D::Error::custom(format!("land_pattern: {e}")));
        }
        not_stated(&v).map_err(D::Error::custom)?;
        Ok(LandPattern::NotStated { not_stated: true })
    }
}

fn not_stated(v: &Value) -> Result<(), String> {
    if *v == serde_json::json!({"not_stated": true}) {
        return Ok(());
    }
    Err(format!("expected {{\"not_stated\": true}}, found {v}"))
}

impl LabelFile {
    /// The sections that are labelled when not all are (`partial: pins, ratings` in the remarks): a changed copy
    /// states the changed fact and nothing else.
    pub fn partial(&self) -> Option<Vec<&str>> {
        self.provenance
            .remarks
            .iter()
            .find_map(|r| r.strip_prefix("partial:"))
            .map(|r| r.split(',').map(str::trim).collect())
    }
    pub fn load(path: &std::path::Path) -> Result<LabelFile, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file: LabelFile = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if file.version != VERSION {
            return Err(format!(
                "{}: version {} instead of {VERSION}",
                path.display(),
                file.version
            ));
        }
        Ok(file)
    }

    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())? + "\n";
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
    }
}
