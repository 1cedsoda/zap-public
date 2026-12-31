//! Datasheet extraction (`docs/parts/07-datasheets.typ`). A PDF becomes [`PageText`] (words with boxes per
//! page); [`Extractor`]s read values, pin tables, the package and the ordering table from it, every value
//! with the page, box and text it came from (an anchor) and a confidence. Extractors are versioned so the
//! derivation memo re-runs only what a new version changes.
//!
//! This file is the contract with `zs-engine`; the extractors live in their own modules.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zs_ir::PinType;
use zs_model::{Condition, Value};

pub mod confidence;
mod discretes;
mod drawing;
pub mod facts;
mod layout;
mod model;
pub mod ocr;
mod ordering;
mod package;
mod pdf;
mod pinlist;
mod pins;
mod pitch;
mod ratings;
mod score;
mod terminals;
#[cfg(test)]
mod tests;
mod tiers;
pub mod units;

pub use discretes::{Discretes, PROPERTIES as DISCRETE_PROPERTIES};
pub use model::ModelExtractor;
pub use ocr::OcrPinout;
pub use ordering::{OrderRow, OrderingTable};
pub use package::{NOMINAL_CONFIDENCE, PackageText};
pub use pdf::parse_bbox;
pub use pins::{PinTable, pin_role, pin_type};
pub use ratings::Ratings;
pub use tiers::{Cost, Open, Tiers};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    /// xmin, ymin, xmax, ymax in PDF points, origin top left.
    pub bbox: [f32; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    pub bbox: [f32; 4],
    pub words: Vec<Word>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    /// 1-based.
    pub number: u32,
    pub width: f32,
    pub height: f32,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageText {
    pub pages: Vec<Page>,
    /// OCR words of pages whose pinout is an image or outlined text ([`ocr`]); only the OCR pinout
    /// extractor reads them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ocr: Vec<Page>,
}

/// The version of what [`pages`] produces: bump with [`ocr::OCR_VERSION`] or the text pass.
pub const PAGES_VERSION: u32 = 1 + ocr::OCR_VERSION;

/// Text and word boxes of every page (via `pdftotext -bbox-layout`), plus OCR words of the pages
/// that likely hold the pinout when `tesseract` is installed.
pub fn pages(pdf: &[u8]) -> Result<PageText, String> {
    let mut doc = text_pages(pdf)?;
    doc.ocr = ocr_pages(pdf, &doc);
    Ok(doc)
}

/// The free half of [`pages`]: the text layer without OCR.
pub fn text_pages(pdf: &[u8]) -> Result<PageText, String> {
    pdf::pages(pdf)
}

/// The slow half of [`pages`]: OCR words of the pages of `doc` that likely hold the pinout. Only an
/// extractor with [`Extractor::reads_ocr`] needs them.
pub fn ocr_pages(pdf: &[u8], doc: &PageText) -> Vec<Page> {
    ocr::pages(pdf, doc)
}

/// One page as PNG at `dpi`, for review crops (via poppler's `pdftocairo`).
pub fn render_page(pdf: &[u8], page: u32, dpi: u32) -> Result<Vec<u8>, String> {
    pdf::render_page(pdf, page, dpi)
}

/// A box of a page (PDF points from the top left) as PNG at `dpi`.
pub fn render_region(pdf: &[u8], page: u32, bbox: [f32; 4], dpi: u32) -> Result<Vec<u8>, String> {
    pdf::render_region(pdf, page, bbox, dpi)
}

/// Whether anything is printed in a box of a page (PDF points from the top left).
pub fn has_ink(pdf: &[u8], page: u32, bbox: [f32; 4]) -> Result<bool, String> {
    ocr::has_ink(pdf, page, bbox)
}

/// The rows of a page from top to bottom as text: what a reader of the text layer sees.
pub fn page_rows(page: &Page) -> Vec<String> {
    layout::rows(page).iter().map(layout::Row::text).collect()
}

/// The words of each such row.
pub fn row_words(page: &Page) -> Vec<Vec<Word>> {
    layout::rows(page).into_iter().map(|r| r.words).collect()
}

/// What the caller already knows about the part, to pick the right column, table and package.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Hint {
    pub mpn: String,
    pub package: Option<String>,
    pub pin_count: Option<u32>,
}

/// One value with its anchor. `property` is an id of `zs-schema`, with the basis of the table the
/// value stands in (`supply_voltage.abs_max`, `package`, `pitch`, ...). Values are in base units (`pitch` in
/// metres); `package` is the normalized name (`SOT-23-5`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Extracted {
    pub property: String,
    pub value: Value,
    pub conditions: Vec<Condition>,
    pub page: u32,
    pub bbox: Option<[f32; 4]>,
    pub text: String,
    pub confidence: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PinRow {
    pub number: String,
    pub name: String,
    pub pin_type: Option<PinType>,
    pub description: String,
    pub page: u32,
    pub bbox: Option<[f32; 4]>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Extraction {
    pub values: Vec<Extracted>,
    /// The pin table for the package in the hint (or the only one).
    pub pins: Vec<PinRow>,
    /// The numbers the ordering table lists, with their package text. Being listed makes none of them a
    /// part.
    pub ordering: Vec<OrderRow>,
    /// How sure `pins`, `package` and `pitch` are, and from what ([`confidence`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub judged: BTreeMap<String, confidence::Judged>,
}

pub trait Extractor {
    fn name(&self) -> &str;
    fn version(&self) -> u32;
    fn extract(&self, doc: &PageText, hint: &Hint) -> Result<Extraction, String>;
    /// The tier the extractor belongs to ([`Tiers`]).
    fn cost(&self) -> Cost {
        Cost::Free
    }
    /// Whether the extractor can answer any of the open questions.
    fn fills(&self, open: &Open) -> bool {
        !open.is_empty()
    }
    /// Whether the extractor reads [`PageText::ocr`].
    fn reads_ocr(&self) -> bool {
        false
    }
    /// [`Extractor::extract`] for the open questions only.
    fn extract_open(&self, doc: &PageText, hint: &Hint, open: &Open) -> Result<Extraction, String> {
        self.extract(doc, hint).map(|x| open.keep(x))
    }
}

/// The extractors in order of cost, as [`Tiers`] takes them. Text extractors always; a model-based
/// extractor only when its key is configured (`ZS_EXTRACT_MODEL`, `ZS_EXTRACT_KEY`).
pub fn extractors() -> Vec<Box<dyn Extractor>> {
    let mut out: Vec<Box<dyn Extractor>> = vec![
        Box::new(PinTable),
        Box::new(PackageText),
        Box::new(Ratings),
        Box::new(Discretes),
        Box::new(OrderingTable),
        Box::new(OcrPinout),
    ];
    if let Some(m) = ModelExtractor::from_env() {
        out.push(Box::new(m));
    }
    out
}

/// Several extractions as one: all values, the first non-empty pin table, the ordering rows once.
pub fn merge(parts: impl IntoIterator<Item = Extraction>) -> Extraction {
    let mut out = Extraction::default();
    for p in parts {
        for (answer, j) in p.judged {
            // The judgement of the answer that is taken: the first.
            let first = match answer.as_str() {
                confidence::PINS => out.pins.is_empty(),
                other => !out.values.iter().any(|v| v.property == other),
            };
            if first {
                out.judged.insert(answer, j);
            }
        }
        out.values.extend(p.values);
        if out.pins.is_empty() {
            out.pins = p.pins;
        }
        for o in p.ordering {
            if !out.ordering.contains(&o) {
                out.ordering.push(o);
            }
        }
    }
    out
}

/// A test extractor that returns what it was given, for tests without PDFs or model calls.
pub struct Fake {
    pub out: Extraction,
}

impl Extractor for Fake {
    fn name(&self) -> &str {
        "fake"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extract(&self, _: &PageText, _: &Hint) -> Result<Extraction, String> {
        Ok(self.out.clone())
    }
}

/// A hand-checked part: the truth extraction is measured against.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GoldEntry {
    pub mpn: String,
    pub lcsc: Option<String>,
    /// Normalized package name (`SOT-23-5`).
    pub package: String,
    /// In millimetres.
    pub pitch: Option<f64>,
    /// Datasheet the entry was checked against: URL and revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The package the store holds for the part (what the engine passes as the hint), when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store_package: Option<String>,
    /// (number, name).
    pub pins: Vec<(String, String)>,
    pub values: Vec<(String, Value)>,
}

/// A gold entry from its JSON file (`data/gold/*.json`).
pub fn load_gold(path: &std::path::Path) -> Result<GoldEntry, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Accuracy of an extraction against a gold entry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Score {
    pub pins_correct: usize,
    pub pins_total: usize,
    pub package_correct: bool,
    pub pitch_correct: Option<bool>,
    pub values_correct: usize,
    pub values_total: usize,
}

pub fn score(got: &Extraction, gold: &GoldEntry) -> Score {
    score::score(got, gold)
}

/// For the accuracy harness: the tables the pin and the ratings extractor see, and the rows of `page`.
#[doc(hidden)]
pub fn debug_dump(doc: &PageText, page: Option<u32>) -> String {
    let mut s = format!(
        "# pin tables\n{}\n# ratings tables\n{}",
        pins::debug(doc),
        ratings::debug(doc)
    );
    if let Some(p) = page {
        s.push_str(&format!(
            "\n# rows of page {p}\n{}",
            layout::describe_rows(doc, p)
        ));
        s.push_str(&format!(
            "\n# drawing pairs of page {p}\n{}",
            drawing::debug(doc, p)
        ));
        for (i, ocr) in ocr::passes(doc).iter().enumerate() {
            s.push_str(&format!(
                "\n# OCR pass {i} rows of page {p}\n{}\n# OCR pass {i} drawing pairs of page {p}\n{}",
                layout::describe_rows(ocr, p),
                drawing::debug(ocr, p)
            ));
        }
    }
    s
}
