//! What a method answers: the label file reduced to its sections, each given or abstained from, with the
//! place where the method has one. Also the shape a model is asked for, and how it becomes an answer.

use crate::truth::format::{Alternate, Amount, Basis, Bbox, Condition, Joined, Limits, Meaning, Span, Use};
use crate::truth::{Ask, norm};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use zs_extract::{Extraction, PageText};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Field<T> {
    Abstained {
        abstained: String,
    },
    Given {
        rows: T,
        /// Whether the method claims that nothing is missing. A document counts as delivered only then.
        complete: bool,
        /// The method's own, 0 to 1.
        confidence: Option<f64>,
    },
}

impl<T> Field<T> {
    pub fn abstain(why: &str) -> Field<T> {
        Field::Abstained {
            abstained: why.to_owned(),
        }
    }

    pub fn rows(&self) -> Option<&T> {
        match self {
            Field::Given { rows, .. } => Some(rows),
            Field::Abstained { .. } => None,
        }
    }

    pub fn rows_mut(&mut self) -> Option<&mut T> {
        match self {
            Field::Given { rows, .. } => Some(rows),
            Field::Abstained { .. } => None,
        }
    }

    pub fn unasked(&self) -> bool {
        matches!(self, Field::Abstained { abstained } if abstained == NOT_ASKED)
    }
    /// Delivered, or never asked for.
    pub fn closed(&self) -> bool {
        self.delivered() || self.unasked()
    }
    /// Given, and by its own word all of it.
    pub fn delivered(&self) -> bool {
        matches!(self, Field::Given { complete: true, .. })
    }

    pub fn confidence(&self) -> f64 {
        match self {
            Field::Given { confidence, .. } => confidence.unwrap_or(1.0),
            Field::Abstained { .. } => 0.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub page: Option<u32>,
    pub bbox: Option<Bbox>,
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PinRow {
    pub number: String,
    /// `None`: the document gives the pin no name.
    pub name: Option<String>,
    pub r#type: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub r#use: Option<Use>,
    #[serde(default)]
    pub alternates: Vec<Alternate>,
    pub at: Place,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DimensionRow {
    pub symbol: Option<String>,
    pub meaning: Meaning,
    pub span: Span,
    pub at: Place,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RatingRow {
    pub quantity: String,
    pub basis: Basis,
    pub conditions: Vec<Condition>,
    /// `None`: not stated.
    pub limits: Option<Limits>,
    /// The unit or side it is stated for, in the method's words.
    #[serde(default)]
    pub on: Option<String>,
    pub at: Place,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrderRow {
    pub number: String,
    pub package: Option<String>,
    pub packing: Option<String>,
    pub at: Place,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackageRow {
    pub family: Option<String>,
    pub standard: Option<String>,
    pub at: Place,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellRow {
    /// Of the cells asked for, counted from 1.
    pub cell: usize,
    /// `None`: not stated.
    pub value: Option<Amount>,
    pub at: Place,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CodeRow {
    pub code: String,
    pub before: String,
    pub meaning: String,
    pub options: Vec<OptionRow>,
    pub at: Place,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionRow {
    pub code: String,
    pub means: Option<Amount>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContactRow {
    /// A position, or `always`.
    pub position: String,
    pub returns: Option<bool>,
    /// `None`: not stated.
    pub joined: Option<Joined>,
    pub at: Place,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MechanicalRow {
    pub on: Option<String>,
    pub quantity: String,
    pub basis: Basis,
    pub conditions: Vec<Condition>,
    pub from: Option<String>,
    pub value: Option<Amount>,
    pub at: Place,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoleRow {
    pub unit: String,
    pub r#trait: String,
    pub role: String,
    pub terminals: Vec<String>,
    pub at: Place,
}

/// Why a section is empty that the part's category does not ask.
const NOT_ASKED: &str = "not asked";

fn not_asked<T>() -> Field<T> {
    Field::abstain(NOT_ASKED)
}
/// `pin_pages` and its sisters, by name.
pub type PageLists = BTreeMap<String, Vec<u32>>;

/// Rows that are given but empty say `not_stated`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub pages: Field<PageLists>,
    pub pins: Field<Vec<PinRow>>,
    pub package: Field<Vec<PackageRow>>,
    pub dimensions: Field<Vec<DimensionRow>>,
    pub land_pattern: Field<Vec<DimensionRow>>,
    pub ratings: Field<Vec<RatingRow>>,
    pub ordering: Field<Vec<OrderRow>>,
    // Answers from before guideline 3 have none of these.
    #[serde(default = "not_asked")]
    pub table: Field<Vec<CellRow>>,
    #[serde(default = "not_asked")]
    pub codes: Field<Vec<CodeRow>>,
    #[serde(default = "not_asked")]
    pub contacts: Field<Vec<ContactRow>>,
    #[serde(default = "not_asked")]
    pub mechanical: Field<Vec<MechanicalRow>>,
    #[serde(default = "not_asked")]
    pub roles: Field<Vec<RoleRow>>,
}

pub const PAGE_LISTS: [&str; 4] = ["pin_pages", "drawing_pages", "rating_pages", "ordering_pages"];

/// The lists of guideline 3, with the question they belong to.
pub const MORE_LISTS: [(&str, Ask); 2] = [("table_pages", Ask::Table), ("mechanical_pages", Ask::Mechanical)];
impl Answer {
    pub fn abstain(why: &str) -> Answer {
        Answer {
            pages: Field::abstain(why),
            pins: Field::abstain(why),
            package: Field::abstain(why),
            dimensions: Field::abstain(why),
            land_pattern: Field::abstain(why),
            ratings: Field::abstain(why),
            ordering: Field::abstain(why),
            table: Field::abstain(why),
            codes: Field::abstain(why),
            contacts: Field::abstain(why),
            mechanical: Field::abstain(why),
            roles: Field::abstain(why),
        }
    }

    /// Marks what the category does not ask, so that nobody takes it for an abstention.
    pub fn only(&mut self, asks: &[Ask]) {
        fn mark<T>(f: &mut Field<T>, asked: bool) {
            if !asked {
                *f = not_asked();
            }
        }
        let asked = |a: Ask| asks.contains(&a);
        mark(&mut self.pins, asked(Ask::Pins));
        mark(&mut self.ratings, asked(Ask::Ratings));
        mark(&mut self.table, asked(Ask::Table));
        mark(&mut self.codes, asked(Ask::Table));
        mark(&mut self.contacts, asked(Ask::Contacts));
        mark(&mut self.mechanical, asked(Ask::Mechanical));
        // An old prompt does not ask for roles, whatever the category.
        let roles = asked(Ask::Pins) && self.roles.rows().is_some();
        mark(&mut self.roles, roles);
    }
    /// Every place of the answer.
    pub fn places(&mut self) -> Vec<&mut Place> {
        fn of<R>(f: &mut Field<Vec<R>>, at: fn(&mut R) -> &mut Place) -> Vec<&mut Place> {
            match f {
                Field::Given { rows, .. } => rows.iter_mut().map(at).collect(),
                Field::Abstained { .. } => Vec::new(),
            }
        }
        let mut out = of(&mut self.pins, |r| &mut r.at);
        out.extend(of(&mut self.package, |r| &mut r.at));
        out.extend(of(&mut self.dimensions, |r| &mut r.at));
        out.extend(of(&mut self.land_pattern, |r| &mut r.at));
        out.extend(of(&mut self.ratings, |r| &mut r.at));
        out.extend(of(&mut self.ordering, |r| &mut r.at));
        out.extend(of(&mut self.table, |r| &mut r.at));
        out.extend(of(&mut self.codes, |r| &mut r.at));
        out.extend(of(&mut self.contacts, |r| &mut r.at));
        out.extend(of(&mut self.mechanical, |r| &mut r.at));
        out.extend(of(&mut self.roles, |r| &mut r.at));
        out
    }

    /// Boxes from the text layer for rows that only quote what they were read from. A picture has none.
    pub fn anchor(&mut self, doc: &PageText) {
        if let Field::Given { rows, .. } = &mut self.pins {
            for r in rows {
                let page = doc.pages.iter().find(|q| Some(q.number) == r.at.page);
                if let (None, Some(page), Some(name)) = (r.at.bbox, page, &r.name) {
                    r.at.bbox = pin_box(page, &r.number, name);
                }
                // The words are the row itself, no quotation that could be searched for.
                r.at.text = None;
            }
        }
        for p in self.places() {
            if let (None, Some(page), Some(text)) = (p.bbox, p.page, &p.text)
                && let Some(page) = doc.pages.iter().find(|q| q.number == page)
            {
                p.bbox = row_box(page, text);
            }
        }
    }
}

/// Around number and name in the row that begins with the number: a subscript is a word of its own, so the
/// name may be made of several.
fn pin_box(page: &zs_extract::Page, number: &str, name: &str) -> Option<Bbox> {
    let (number, name) = (norm::plain(number), norm::plain(name));
    zs_extract::row_words(page).iter().find_map(|row| {
        let at = row.iter().position(|w| norm::plain(&w.text) == number)?;
        // The name stands to the right of its number, or in a drawing to the left.
        [run(&row[at + 1..], &name), run(&row[..at], &name)]
            .into_iter()
            .flatten()
            .next()
            .map(|n| around([&row[at]].into_iter().chain(n)))
    })
}

/// Around the words of a quotation that stand in one row, with whatever is left out between its parts.
fn row_box(page: &zs_extract::Page, text: &str) -> Option<Bbox> {
    let parts = norm::quoted(text);
    // A bare number stands on every page somewhere.
    if parts.iter().map(|p| p.chars().count()).sum::<usize>() < 3 {
        return None;
    }
    zs_extract::row_words(page).iter().find_map(|row| {
        let mut words = Vec::new();
        let mut rest = &row[..];
        for p in &parts {
            let hit = run(rest, p)?;
            let last = *hit.last()?;
            let end = rest.iter().position(|w| std::ptr::eq(w, last))?;
            rest = &rest[end + 1..];
            words.extend(hit);
        }
        Some(around(words))
    })
}

/// The neighbouring words that together read `text`.
fn run<'a>(row: &'a [zs_extract::Word], text: &str) -> Option<Vec<&'a zs_extract::Word>> {
    (0..row.len()).find_map(|i| {
        let mut rest = text;
        for (j, w) in row[i..].iter().enumerate() {
            rest = rest.strip_prefix(norm::plain(&w.text).as_str())?;
            if rest.is_empty() {
                return Some(row[i..=i + j].iter().collect());
            }
        }
        None
    })
}

fn around<'a>(words: impl IntoIterator<Item = &'a zs_extract::Word>) -> Bbox {
    words
        .into_iter()
        .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, w| {
            let w = w.bbox.map(f64::from);
            [b[0].min(w[0]), b[1].min(w[1]), b[2].max(w[2]), b[3].max(w[3])]
        })
}
/// What today's extractors found, as an answer. What they do not look for is abstained from, and what
/// they did not find too: they cannot tell missing from not stated.
pub fn of_extraction(x: &Extraction, asked: &crate::truth::Asked) -> Answer {
    let place = |page: u32, bbox: Option<[f32; 4]>, text: &str| Place {
        page: (page > 0).then_some(page),
        bbox: bbox.map(|b| b.map(f64::from)),
        text: (!text.is_empty()).then(|| text.to_owned()),
    };
    let sure = |what: &str| x.judged.get(what).map(|j| f64::from(j.confidence));
    let mut out = Answer::abstain("not looked for");
    out.pins = if x.pins.is_empty() {
        Field::abstain("not found")
    } else {
        Field::Given {
            rows: x
                .pins
                .iter()
                .map(|p| PinRow {
                    number: p.number.clone(),
                    name: Some(p.name.clone()).filter(|n| !n.is_empty()),
                    r#type: None,
                    group: None,
                    r#use: None,
                    alternates: Vec::new(),
                    at: place(p.page, p.bbox, ""),
                })
                .collect(),
            complete: true,
            confidence: sure("pins"),
        }
    };
    let find = |property: &str| x.values.iter().find(|v| v.property == property);
    out.package = match find("package") {
        Some(v) => Field::Given {
            rows: vec![PackageRow {
                family: Some(v.value.to_string()),
                standard: None,
                at: place(v.page, v.bbox, &v.text),
            }],
            complete: true,
            confidence: sure("package"),
        },
        None => Field::abstain("not found"),
    };
    out.dimensions = match find("pitch").and_then(|v| Some((v, limits(&v.value)?))) {
        Some((v, l)) => Field::Given {
            rows: vec![DimensionRow {
                symbol: None,
                meaning: Meaning::Pitch,
                span: Span {
                    min: None,
                    nom: l.max.map(|m| (m * 1e6).round() / 1e3),
                    max: None,
                    unit: "mm".into(),
                },
                at: place(v.page, v.bbox, &v.text),
            }],
            complete: false,
            confidence: sure("pitch"),
        },
        None => Field::abstain("not found"),
    };
    let mut rows = Vec::new();
    let mut open = false;
    for (quantity, bases) in asked {
        for basis in bases {
            let name = serde_json::to_value(basis).unwrap_or_default();
            let property = format!("{quantity}.{}", name.as_str().unwrap_or_default());
            let before = rows.len();
            for v in x.values.iter().filter(|v| v.property == property) {
                let Some(l) = limits(&v.value) else { continue };
                rows.push(RatingRow {
                    quantity: quantity.clone(),
                    basis: *basis,
                    conditions: v
                        .conditions
                        .iter()
                        .map(|c| Condition {
                            name: c.name.clone(),
                            value: c.value.to_string(),
                            unit: None,
                        })
                        .collect(),
                    limits: Some(l),
                    on: None,
                    at: place(v.page, v.bbox, &v.text),
                });
            }
            open |= rows.len() == before;
        }
    }
    out.ratings = if rows.is_empty() {
        Field::abstain("not found")
    } else {
        Field::Given {
            rows,
            complete: !open,
            confidence: None,
        }
    };
    out.ordering = if x.ordering.is_empty() {
        Field::abstain("not found")
    } else {
        Field::Given {
            rows: x
                .ordering
                .iter()
                .map(|o| OrderRow {
                    number: o.mpn.clone(),
                    package: Some(o.package.clone()).filter(|p| !p.is_empty()),
                    packing: None,
                    at: place(o.page, o.bbox, &o.text),
                })
                .collect(),
            complete: true,
            confidence: None,
        }
    };
    out
}

/// A bare quantity is an upper end, as the extractors state limits.
fn limits(v: &zs_model::Value) -> Option<Limits> {
    match v {
        zs_model::Value::Quantity { value, unit } => Some(Limits {
            min: None,
            typ: None,
            max: Some(*value),
            unit: unit.symbol().to_owned(),
        }),
        zs_model::Value::Range { min, max, unit } => Some(Limits {
            min: *min,
            typ: None,
            max: *max,
            unit: unit.symbol().to_owned(),
        }),
        _ => None,
    }
}

const MEANINGS: [Meaning; 12] = [
    Meaning::Pitch,
    Meaning::LeadSpan,
    Meaning::BodyLength,
    Meaning::BodyWidth,
    Meaning::Height,
    Meaning::Standoff,
    Meaning::LeadWidth,
    Meaning::LeadLength,
    Meaning::LeadThickness,
    Meaning::PadLength,
    Meaning::PadWidth,
    Meaning::Other,
];

/// Every field is required and nullable, since strict modes know no optional ones.
fn object(fields: Vec<(&str, Value)>) -> Value {
    let names: Vec<&str> = fields.iter().map(|f| f.0).collect();
    let properties: serde_json::Map<String, Value> =
        fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    json!({"type": "object", "properties": properties, "required": names, "additionalProperties": false})
}

fn section(row: Value) -> Value {
    object(vec![
        (
            "status",
            json!({"type": "string", "enum": ["complete", "partial", "not_stated", "unsure"]}),
        ),
        ("confidence", json!({"type": "number"})),
        ("rows", json!({"type": "array", "items": row})),
    ])
}

/// What a prompt asks for. A prompt from before guideline 3 keeps its shape to the letter: the shape is part of the request,
/// whose hash names the kept answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Old,
    /// The sections of these questions.
    For(Vec<Ask>),
}

impl Shape {
    fn asks(&self, a: Ask) -> bool {
        matches!(self, Shape::For(all) if all.contains(&a))
    }

    pub fn schema(&self) -> Value {
        match self {
            Shape::Old => schema(),
            Shape::For(_) => self.newer(),
        }
    }

    /// The page lists alone: the first of two steps.
    pub fn pages_schema(&self) -> Value {
        let mut all: Vec<(&str, Value)> = PAGE_LISTS.iter().map(|n| (*n, pages())).collect();
        all.extend(self.more_lists().map(|n| (n, pages())));
        object(all)
    }

    fn more_lists(&self) -> impl Iterator<Item = &'static str> {
        MORE_LISTS.into_iter().filter(|(_, a)| self.asks(*a)).map(|x| x.0)
    }

    /// The old sections as they were, without those that are not asked, and the new ones.
    fn newer(&self) -> Value {
        let text = || json!({"type": "string"});
        let text_or = || json!({"type": ["string", "null"]});
        let number_or = || json!({"type": ["number", "null"]});
        let page = || json!({"type": ["integer", "null"]});
        let list = |of: Value| json!({"type": "array", "items": of});
        let basis = || json!({"type": "string", "enum": ["abs_max", "recommended", "guaranteed", "typical", "nominal"]});
        let condition = || object(vec![("name", text()), ("value", text()), ("unit", text_or())]);
        // One amount, several for a list, none for not stated.
        let amounts = || {
            list(object(vec![
                ("min", number_or()),
                ("nom", number_or()),
                ("max", number_or()),
                ("unit", text_or()),
                ("words", text_or()),
            ]))
        };
        let old = schema();
        let mut all: Vec<(&str, Value)> = PAGE_LISTS.iter().map(|n| (*n, pages())).collect();
        all.extend(self.more_lists().map(|n| (n, pages())));
        if self.asks(Ask::Pins) {
            let mut pin = vec![("number", text()), ("name", text_or()), ("type", text_or())];
            if self.asks(Ask::Functions) {
                pin.extend([
                    ("group", text_or()),
                    (
                        "use",
                        json!({"type": ["string", "null"], "enum": ["user", "dedicated", "both", null]}),
                    ),
                    (
                        "alternates",
                        list(object(vec![("heading", text()), ("name", text())])),
                    ),
                ]);
            }
            pin.push(("page", page()));
            all.push(("pins", section(object(pin))));
            all.push((
                "roles",
                section(object(vec![
                    ("unit", text()),
                    ("trait", text()),
                    ("role", text()),
                    ("terminals", list(text())),
                    ("page", page()),
                ])),
            ));
        }
        for name in ["package", "dimensions", "land_pattern", "ordering"] {
            all.push((name, old["properties"][name].clone()));
        }
        if self.asks(Ask::Ratings) {
            all.push((
                "ratings",
                section(object(vec![
                    ("quantity", text()),
                    ("basis", basis()),
                    ("on", text_or()),
                    ("stated", json!({"type": "boolean"})),
                    ("min", number_or()),
                    ("typ", number_or()),
                    ("max", number_or()),
                    ("unit", text_or()),
                    ("conditions", list(condition())),
                    ("page", page()),
                    ("text", text()),
                ])),
            ));
        }
        if self.asks(Ask::Table) {
            all.push((
                "table",
                section(object(vec![
                    ("cell", json!({"type": "integer"})),
                    ("value", amounts()),
                    ("page", page()),
                    ("text", text()),
                ])),
            ));
            let option = object(vec![("code", text()), ("means", amounts())]);
            all.push((
                "codes",
                section(object(vec![
                    ("code", text()),
                    ("before", text()),
                    ("meaning", text()),
                    ("options", list(option)),
                    ("page", page()),
                    ("text", text()),
                ])),
            ));
        }
        if self.asks(Ask::Contacts) {
            all.push((
                "contacts",
                section(object(vec![
                    ("position", text()),
                    ("returns", json!({"type": ["boolean", "null"]})),
                    ("stated", json!({"type": "boolean"})),
                    ("joined", list(list(text()))),
                    ("page", page()),
                ])),
            ));
        }
        if self.asks(Ask::Mechanical) {
            all.push((
                "mechanical",
                section(object(vec![
                    ("on", text_or()),
                    ("quantity", text()),
                    ("basis", basis()),
                    ("conditions", list(condition())),
                    ("from", text_or()),
                    ("value", amounts()),
                    ("page", page()),
                    ("text", text()),
                ])),
            ));
        }
        object(all)
    }
}

fn pages() -> Value {
    json!({"type": "array", "items": {"type": "integer"}})
}

pub fn schema() -> Value {
    let text = || json!({"type": "string"});
    let text_or = || json!({"type": ["string", "null"]});
    let number_or = || json!({"type": ["number", "null"]});
    let page = || json!({"type": ["integer", "null"]});
    let dimension = || {
        object(vec![
            ("symbol", text_or()),
            ("meaning", json!({"type": "string", "enum": MEANINGS})),
            ("min", number_or()),
            ("nom", number_or()),
            ("max", number_or()),
            ("unit", text()),
            ("page", page()),
            ("text", text()),
        ])
    };
    let condition = object(vec![("name", text()), ("value", text()), ("unit", text_or())]);
    let mut all: Vec<(&str, Value)> = PAGE_LISTS.iter().map(|n| (*n, pages())).collect();
    all.extend([
        (
            "pins",
            section(object(vec![
                ("number", text()),
                ("name", text_or()),
                ("type", text_or()),
                ("page", page()),
            ])),
        ),
        (
            "package",
            section(object(vec![
                ("family_as_printed", text_or()),
                ("standard", text_or()),
                ("page", page()),
            ])),
        ),
        ("dimensions", section(dimension())),
        ("land_pattern", section(dimension())),
        (
            "ratings",
            section(object(vec![
                ("quantity", text()),
                (
                    "basis",
                    json!({"type": "string", "enum": ["abs_max", "recommended", "guaranteed", "typical"]}),
                ),
                ("stated", json!({"type": "boolean"})),
                ("min", number_or()),
                ("typ", number_or()),
                ("max", number_or()),
                ("unit", text_or()),
                ("conditions", json!({"type": "array", "items": condition})),
                ("page", page()),
                ("text", text()),
            ])),
        ),
        (
            "ordering",
            section(object(vec![
                ("number", text()),
                ("package", text_or()),
                ("packing", text_or()),
                ("page", page()),
            ])),
        ),
    ]);
    object(all)
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Complete,
    Partial,
    NotStated,
    Unsure,
}

#[derive(Deserialize)]
struct Said<R> {
    status: Status,
    confidence: f64,
    rows: Vec<R>,
}

#[derive(Deserialize)]
struct SaidPin {
    number: String,
    name: Option<String>,
    r#type: Option<String>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    r#use: Option<Use>,
    #[serde(default)]
    alternates: Vec<Alternate>,
    page: Option<u32>,
}

#[derive(Deserialize)]
struct SaidPackage {
    family_as_printed: Option<String>,
    standard: Option<String>,
    page: Option<u32>,
}

#[derive(Deserialize)]
struct SaidDimension {
    symbol: Option<String>,
    meaning: Meaning,
    min: Option<f64>,
    nom: Option<f64>,
    max: Option<f64>,
    unit: String,
    page: Option<u32>,
    text: String,
}

#[derive(Deserialize)]
struct SaidRating {
    quantity: String,
    basis: Basis,
    stated: bool,
    min: Option<f64>,
    typ: Option<f64>,
    max: Option<f64>,
    unit: Option<String>,
    #[serde(default)]
    on: Option<String>,
    conditions: Vec<Condition>,
    page: Option<u32>,
    text: String,
}

#[derive(Deserialize)]
struct SaidOrder {
    number: String,
    package: Option<String>,
    packing: Option<String>,
    page: Option<u32>,
}

#[derive(Deserialize)]
pub struct SaidPages {
    pin_pages: Vec<u32>,
    drawing_pages: Vec<u32>,
    rating_pages: Vec<u32>,
    ordering_pages: Vec<u32>,
    #[serde(default)]
    table_pages: Option<Vec<u32>>,
    #[serde(default)]
    mechanical_pages: Option<Vec<u32>>,
}

impl SaidPages {
    /// In the order of the lists: the pins matter most when there are too many.
    pub fn lists(self) -> Vec<Vec<u32>> {
        let mut out = vec![
            self.pin_pages,
            self.drawing_pages,
            self.rating_pages,
            self.ordering_pages,
        ];
        out.extend([self.table_pages, self.mechanical_pages].into_iter().flatten());
        out
    }
}

#[derive(Deserialize)]
struct SaidAmount {
    min: Option<f64>,
    nom: Option<f64>,
    max: Option<f64>,
    unit: Option<String>,
    words: Option<String>,
}

fn amount(all: Vec<SaidAmount>) -> Option<Amount> {
    let mut list: Vec<Amount> = all
        .into_iter()
        .filter_map(|a| match a.words.filter(|w| !w.trim().is_empty()) {
            Some(words) => Some(Amount::Words { words }),
            None if a.min.or(a.nom).or(a.max).is_none() => None,
            None => Some(Amount::Number(Span {
                min: a.min,
                nom: a.nom,
                max: a.max,
                unit: a.unit.unwrap_or_default(),
            })),
        })
        .collect();
    if list.len() > 1 {
        Some(Amount::List { list })
    } else {
        list.pop()
    }
}

#[derive(Deserialize)]
struct SaidCell {
    cell: usize,
    value: Vec<SaidAmount>,
    page: Option<u32>,
    text: String,
}

#[derive(Deserialize)]
struct SaidOption {
    code: String,
    means: Vec<SaidAmount>,
}

#[derive(Deserialize)]
struct SaidCode {
    code: String,
    before: String,
    meaning: String,
    options: Vec<SaidOption>,
    page: Option<u32>,
    text: String,
}

#[derive(Deserialize)]
struct SaidContact {
    position: String,
    returns: Option<bool>,
    stated: bool,
    joined: Joined,
    page: Option<u32>,
}

#[derive(Deserialize)]
struct SaidMechanical {
    on: Option<String>,
    quantity: String,
    basis: Basis,
    conditions: Vec<Condition>,
    from: Option<String>,
    value: Vec<SaidAmount>,
    page: Option<u32>,
    text: String,
}

#[derive(Deserialize)]
struct SaidRole {
    unit: String,
    r#trait: String,
    role: String,
    terminals: Vec<String>,
    page: Option<u32>,
}

/// Which sections have to be there is the shape's to say.
#[derive(Deserialize)]
struct SaidAll {
    #[serde(flatten)]
    pages: SaidPages,
    pins: Option<Said<SaidPin>>,
    package: Said<SaidPackage>,
    dimensions: Said<SaidDimension>,
    land_pattern: Said<SaidDimension>,
    ratings: Option<Said<SaidRating>>,
    ordering: Said<SaidOrder>,
    table: Option<Said<SaidCell>>,
    codes: Option<Said<SaidCode>>,
    contacts: Option<Said<SaidContact>>,
    mechanical: Option<Said<SaidMechanical>>,
    roles: Option<Said<SaidRole>>,
}

fn section_of<R, T>(
    s: Option<Said<R>>,
    asked: bool,
    name: &str,
    f: impl Fn(R) -> T,
) -> Result<Field<Vec<T>>, String> {
    match s {
        Some(s) if asked => given(s, f),
        None if asked => Err(format!("missing field `{name}`")),
        _ => Ok(not_asked()),
    }
}
fn given<R, T>(s: Said<R>, f: impl Fn(R) -> T) -> Result<Field<Vec<T>>, String> {
    let complete = match s.status {
        Status::Unsure => return Ok(Field::abstain("unsure")),
        Status::Partial => false,
        Status::NotStated if !s.rows.is_empty() => {
            return Err("a section is not_stated and has rows".into());
        }
        Status::Complete if s.rows.is_empty() => {
            return Err("a section is complete and has no rows".into());
        }
        Status::Complete | Status::NotStated => true,
    };
    Ok(Field::Given {
        rows: s.rows.into_iter().map(f).collect(),
        complete,
        confidence: Some(s.confidence.clamp(0.0, 1.0)),
    })
}

/// A model's text as JSON. Fences are forgiven, prose around it is not: the repair is counted.
pub fn parse<T: serde::de::DeserializeOwned>(content: &str) -> Result<T, String> {
    let t = content.trim();
    let t = t
        .strip_prefix("```json")
        .or_else(|| t.strip_prefix("```"))
        .and_then(|t| t.strip_suffix("```"))
        .unwrap_or(t);
    serde_json::from_str(t.trim()).map_err(|e| e.to_string())
}

pub fn of_model(content: &str, shape: &Shape) -> Result<Answer, String> {
    let a: SaidAll = parse(content)?;
    let at = |page: Option<u32>, text: String| Place {
        page,
        bbox: None,
        text: Some(text).filter(|t| !t.trim().is_empty()),
    };
    let dimension = |d: SaidDimension| DimensionRow {
        symbol: d.symbol,
        meaning: d.meaning,
        span: Span {
            min: d.min,
            nom: d.nom,
            max: d.max,
            unit: d.unit,
        },
        at: at(d.page, d.text),
    };
    let old = *shape == Shape::Old;
    let asked = |a: Ask| shape.asks(a);
    let names = PAGE_LISTS
        .into_iter()
        .chain(
            [
                a.pages.table_pages.as_ref().map(|_| MORE_LISTS[0].0),
                a.pages.mechanical_pages.as_ref().map(|_| MORE_LISTS[1].0),
            ]
            .into_iter()
            .flatten(),
        )
        .collect::<Vec<_>>();
    let lists = a.pages.lists();
    Ok(Answer {
        pages: Field::Given {
            rows: names
                .into_iter()
                .zip(lists)
                .map(|(n, mut l)| {
                    l.sort_unstable();
                    l.dedup();
                    ((*n).to_owned(), l)
                })
                .collect(),
            complete: true,
            confidence: None,
        },
        pins: section_of(a.pins, old || asked(Ask::Pins), "pins", |p| PinRow {
            // Number and name stand in one row or side by side: that is where the box is looked for.
            at: at(
                p.page,
                format!("{} … {}", p.number, p.name.as_deref().unwrap_or_default()),
            ),
            number: p.number,
            name: p.name.filter(|n| !n.trim().is_empty()),
            r#type: p.r#type,
            group: p.group,
            r#use: p.r#use,
            alternates: p.alternates,
        })?,
        package: given(a.package, |p| PackageRow {
            at: at(p.page, p.family_as_printed.clone().unwrap_or_default()),
            family: p.family_as_printed,
            standard: p.standard,
        })?,
        dimensions: given(a.dimensions, dimension)?,
        land_pattern: given(a.land_pattern, dimension)?,
        ratings: section_of(a.ratings, old || asked(Ask::Ratings), "ratings", |x| RatingRow {
            quantity: x.quantity,
            basis: x.basis,
            conditions: x.conditions,
            on: x.on,
            limits: x.stated.then_some(Limits {
                min: x.min,
                typ: x.typ,
                max: x.max,
                unit: x.unit.unwrap_or_default(),
            }),
            at: at(x.page, x.text),
        })?,
        ordering: given(a.ordering, |o| OrderRow {
            at: at(o.page, o.number.clone()),
            number: o.number,
            package: o.package,
            packing: o.packing,
        })?,
        table: section_of(a.table, asked(Ask::Table), "table", |c| CellRow {
            cell: c.cell,
            value: amount(c.value),
            at: at(c.page, c.text),
        })?,
        codes: section_of(a.codes, asked(Ask::Table), "codes", |c| CodeRow {
            code: c.code,
            before: c.before,
            meaning: c.meaning,
            options: c
                .options
                .into_iter()
                .map(|o| OptionRow {
                    code: o.code,
                    means: amount(o.means),
                })
                .collect(),
            at: at(c.page, c.text),
        })?,
        contacts: section_of(a.contacts, asked(Ask::Contacts), "contacts", |c| ContactRow {
            position: c.position,
            returns: c.returns,
            joined: c.stated.then_some(c.joined),
            at: at(c.page, String::new()),
        })?,
        mechanical: section_of(a.mechanical, asked(Ask::Mechanical), "mechanical", |m| {
            MechanicalRow {
                on: m.on,
                quantity: m.quantity,
                basis: m.basis,
                conditions: m.conditions,
                from: m.from,
                value: amount(m.value),
                at: at(m.page, m.text),
            }
        })?,
        roles: section_of(a.roles, asked(Ask::Pins), "roles", |r| RoleRow {
            unit: r.unit,
            r#trait: r.r#trait,
            role: r.role,
            terminals: r.terminals,
            at: at(r.page, String::new()),
        })?,
    })
}
