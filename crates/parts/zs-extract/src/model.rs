//! Extraction by an OpenAI-compatible chat model over the page text. Only offered when
//! `ZS_EXTRACT_MODEL` and `ZS_EXTRACT_KEY` are set; `ZS_EXTRACT_MODEL` is `<model>` (OpenAI's endpoint)
//! or `<base url>|<model>` for any compatible `/chat/completions` endpoint.

use crate::units::{parse, unit_text};
use crate::{
    Cost, Extracted, Extraction, Extractor, Hint, Open, OrderRow, PageText, PinRow, layout, pin_type,
};
use serde::Deserialize;
use serde_json::json;
use zs_model::Value;

const DEFAULT_BASE: &str = "https://api.openai.com/v1";
const MAX_CHARS: usize = 100_000;

const PROMPT: &str = "You read electronic component datasheets. Answer with one JSON object only: \
{\"values\":[{\"property\":string,\"value\":number|string|null,\"min\":number|null,\"max\":number|null,\
\"unit\":string|null,\"page\":number,\"text\":string}],\
\"pins\":[{\"number\":string,\"name\":string,\"description\":string,\"page\":number}],\
\"ordering\":[{\"mpn\":string,\"package\":string}]}. \
Properties, by the table the value stands in: supply_voltage.abs_max (absolute maximum supply/input voltage, value), \
supply_voltage.recommended (recommended supply range, min and max), \
ambient_temperature.recommended, junction_temperature.recommended (operating conditions, min and max), \
ambient_temperature.abs_max, junction_temperature.abs_max, storage_temperature.abs_max (maximum ratings, min and max; \
min null if only the upper limit is stated), output_current.recommended (rated output current, value), \
output_voltage.nominal (fixed output voltage, value), package (name as written), pitch (unit mm). Pins only for the package of the given part. \
`text` quotes the datasheet line the value is read from. Leave out what the datasheet does not state.";

/// The properties [`PROMPT`] explains: what counts as open for the paid tier.
pub(crate) const PROPERTIES: &[&str] = &[
    "supply_voltage.abs_max",
    "supply_voltage.recommended",
    "ambient_temperature.recommended",
    "junction_temperature.recommended",
    "ambient_temperature.abs_max",
    "junction_temperature.abs_max",
    "storage_temperature.abs_max",
    "output_current.recommended",
    "output_voltage.nominal",
    "package",
    "pitch",
];

pub struct ModelExtractor {
    pub base: String,
    pub model: String,
    key: String,
}

impl ModelExtractor {
    pub fn new(base: &str, model: &str, key: &str) -> ModelExtractor {
        ModelExtractor {
            base: base.trim().trim_end_matches('/').to_owned(),
            model: model.trim().to_owned(),
            key: key.to_owned(),
        }
    }
    pub fn from_env() -> Option<ModelExtractor> {
        let spec = std::env::var("ZS_EXTRACT_MODEL")
            .ok()
            .filter(|s| !s.trim().is_empty())?;
        let key = std::env::var("ZS_EXTRACT_KEY")
            .ok()
            .filter(|s| !s.trim().is_empty())?;
        let (base, model) = match spec.split_once('|') {
            Some((b, m)) => (b.trim().trim_end_matches('/').to_owned(), m.trim().to_owned()),
            None => (DEFAULT_BASE.to_owned(), spec.trim().to_owned()),
        };
        Some(ModelExtractor { base, model, key })
    }

    fn ask(&self, doc: &PageText, hint: &Hint, open: Option<&Open>) -> Result<Extraction, String> {
        let body = request(&self.model, doc, hint, open);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(300)))
            .build()
            .into();
        let mut r = agent
            .post(&format!("{}/chat/completions", self.base))
            .header("authorization", &format!("Bearer {}", self.key))
            .header("content-type", "application/json")
            .send(body.to_string())
            .map_err(|e| format!("model request: {e}"))?;
        let text = r
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("model answer: {e}"))?;
        let mut got = parse_answer(&text)?;
        if !got.pins.is_empty() {
            // Held to the same facts as any other reading.
            let hint = crate::package::trusted(doc, hint);
            let facts = crate::pins::facts(doc, &hint, &got.pins, false);
            let judged = crate::confidence::judge(crate::confidence::PINS, facts);
            got.judged.insert(crate::confidence::PINS.into(), judged);
        }
        Ok(got)
    }
}

impl Extractor for ModelExtractor {
    fn name(&self) -> &str {
        "model"
    }
    fn version(&self) -> u32 {
        3
    }
    fn cost(&self) -> Cost {
        Cost::Paid
    }
    fn extract(&self, doc: &PageText, hint: &Hint) -> Result<Extraction, String> {
        self.ask(doc, hint, None)
    }
    /// Asks for the open questions only, and drops what the model answers beyond them.
    fn extract_open(&self, doc: &PageText, hint: &Hint, open: &Open) -> Result<Extraction, String> {
        self.ask(doc, hint, Some(open)).map(|x| open.keep(x))
    }
}

fn open_line(open: &Open) -> String {
    let mut names: Vec<&str> = open.properties.iter().map(String::as_str).collect();
    if open.pins {
        names.push("pins");
    }
    if open.ordering {
        names.push("ordering");
    }
    format!("\nStill open: {}. Answer only these.", names.join(", "))
}

fn request(model: &str, doc: &PageText, hint: &Hint, open: Option<&Open>) -> serde_json::Value {
    let mut text = String::new();
    for p in &doc.pages {
        text.push_str(&format!("\n=== page {} ===\n", p.number));
        for r in layout::rows(p) {
            text.push_str(&r.text());
            text.push('\n');
        }
        if text.len() > MAX_CHARS {
            break;
        }
    }
    if text.len() > MAX_CHARS {
        let mut i = MAX_CHARS;
        while !text.is_char_boundary(i) {
            i -= 1;
        }
        text.truncate(i);
    }
    let part = format!(
        "Part: {} (package: {}, pins: {})",
        hint.mpn,
        hint.package.as_deref().unwrap_or("unknown"),
        hint.pin_count.map_or("unknown".to_owned(), |n| n.to_string())
    );
    json!({
        "model": model,
        "temperature": 0,
        "response_format": {"type": "json_object"},
        "messages": [
            {"role": "system", "content": PROMPT},
            {"role": "user", "content": format!("{part}{}\n{text}", open.map(open_line).unwrap_or_default())},
        ],
    })
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    values: Vec<AnswerValue>,
    #[serde(default)]
    pins: Vec<AnswerPin>,
    #[serde(default)]
    ordering: Vec<AnswerOrder>,
}

#[derive(Deserialize)]
struct AnswerValue {
    property: String,
    #[serde(default)]
    value: Option<serde_json::Value>,
    #[serde(default)]
    min: Option<f64>,
    #[serde(default)]
    max: Option<f64>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize)]
struct AnswerPin {
    number: serde_json::Value,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    page: Option<u32>,
}

#[derive(Deserialize)]
struct AnswerOrder {
    mpn: String,
    #[serde(default)]
    package: String,
}

fn value_of(v: &AnswerValue) -> Option<Value> {
    let unit = v.unit.as_deref().and_then(unit_text);
    if v.property == "package" {
        return v.value.as_ref().and_then(|x| x.as_str()).map(Value::text);
    }
    if v.min.is_some() || v.max.is_some() {
        let (scale, u) = unit?;
        return Some(Value::Range {
            min: v.min.map(|x| x * scale),
            max: v.max.map(|x| x * scale),
            unit: u,
        });
    }
    match v.value.as_ref()? {
        serde_json::Value::Number(n) => {
            let (scale, u) = unit?;
            Some(Value::qty(n.as_f64()? * scale, u))
        }
        serde_json::Value::String(s) => {
            let with_unit = match &v.unit {
                Some(u) if !s.ends_with(u.as_str()) => format!("{s}{u}"),
                _ => s.clone(),
            };
            Some(
                parse(&with_unit)
                    .map(|(val, _)| val)
                    .unwrap_or_else(|| Value::text(s.as_str())),
            )
        }
        _ => None,
    }
}

/// The extraction in a chat/completions answer whose message content is the JSON object of `PROMPT`.
pub(crate) fn parse_answer(body: &str) -> Result<Extraction, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("model answer is not JSON: {e}"))?;
    let content = v
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .ok_or("model answer has no message content")?;
    let content = content
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```");
    let a: Answer = serde_json::from_str(content.trim()).map_err(|e| format!("model content: {e}"))?;
    let values = a
        .values
        .iter()
        .filter_map(|x| {
            // A model invents names and shapes; only what a definition fits is a claim.
            let value = zs_schema::get(&x.property)?.fit_upper_end(&value_of(x)?)?;
            Some(Extracted {
                property: x.property.clone(),
                value,
                conditions: Vec::new(),
                page: x.page.unwrap_or(0),
                bbox: None,
                text: x.text.clone().unwrap_or_default(),
                confidence: 0.7,
            })
        })
        .collect();
    let pins = a
        .pins
        .into_iter()
        .map(|p| {
            let number = match p.number {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            };
            PinRow {
                pin_type: pin_type(&p.name, &p.description),
                number,
                name: p.name,
                description: p.description,
                page: p.page.unwrap_or(0),
                bbox: None,
            }
        })
        .collect();
    let ordering = a
        .ordering
        .into_iter()
        .map(|o| OrderRow {
            mpn: o.mpn,
            package: o.package,
            ..OrderRow::default()
        })
        .collect();
    Ok(Extraction {
        values,
        pins,
        ordering,
        judged: Default::default(),
    })
}
