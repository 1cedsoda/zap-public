//! Extractor tiers: a more expensive extractor only sees what the cheaper ones left open.

use crate::{Extraction, Extractor, Hint, PageText};
use serde::{Deserialize, Serialize};

/// What one run of an extractor costs, cheapest first. The order is the order of the tiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cost {
    /// Rules over the page text.
    Free,
    /// Seconds to minutes of CPU per document: rendering and OCR.
    Slow,
    /// Money per call.
    Paid,
}

/// What a document has not answered yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub pins: bool,
    pub ordering: bool,
    pub properties: Vec<String>,
}

impl Open {
    /// Everything the most capable extractor can read. A caller that knows a property does not apply
    /// to the part (no output voltage on a transistor) passes less: an open property is what a paid
    /// call is spent on.
    pub fn all() -> Open {
        Open {
            pins: true,
            ordering: true,
            properties: crate::model::PROPERTIES.iter().map(|p| (*p).to_owned()).collect(),
        }
    }

    /// What is worth asking for a part of this category (a distributor's or library's text, empty when
    /// unknown): the wanted questions of its first [`Tiers`]. Only the paid tier is held to it, the free
    /// extractors always report all they find. The ordering table is never a reason to pay: many
    /// datasheets have none, and nothing tells that from one that was not read.
    pub fn for_category(category: &str) -> Open {
        const SUPPLY: &[&str] = &["supply_voltage.abs_max", "supply_voltage.recommended"];
        const AMBIENT: &[&str] = &["ambient_temperature.recommended"];
        const MAXIMUM: &[&str] = &["junction_temperature.abs_max", "storage_temperature.abs_max"];
        const OUTPUT: &[&str] = &["output_voltage.nominal", "output_current.recommended"];
        const PACKAGE: &[&str] = &["package", "pitch"];
        let c = category.to_lowercase();
        let any = |words: &[&str]| words.iter().any(|w| c.contains(w));
        let word = |w: &str| c.split(|x: char| !x.is_alphanumeric()).any(|x| x == w);
        // The order matters: `Crystal Oscillators` and `LED Drivers` have a supply, crystals and LEDs
        // have none.
        let (pins, properties): (bool, Vec<&[&str]>) = if any(&["oscillator", "driver"]) {
            (true, vec![SUPPLY, AMBIENT, MAXIMUM, PACKAGE])
        } else if any(&["resistor", "capacitor", "inductor", "ferrite", "crystal", "fuse"]) {
            (false, vec![AMBIENT, &["package"]])
        } else if any(&["connector", "header", "switch, ", "socket"]) {
            (true, vec![AMBIENT, PACKAGE])
        } else if any(&[
            "mosfet",
            "bjt",
            "transistor",
            "diode",
            "tvs",
            "esd",
            "thyristor",
            "rectifier",
        ]) || word("led")
            || word("leds")
        {
            (true, vec![MAXIMUM, PACKAGE])
        } else if any(&[
            "regulator",
            "ldo",
            "dc-dc",
            "converters - dc",
            "voltage reference",
        ]) {
            (true, vec![SUPPLY, OUTPUT, AMBIENT, MAXIMUM, PACKAGE])
        } else if any(&[
            "microcontroller",
            "mcu",
            "amplifier",
            "register",
            "logic",
            "eeprom",
            "flash",
            "memory",
            "comparator",
            "usb converter",
            "interface",
            "sensor",
            "timer",
            "gate",
        ]) {
            (true, vec![SUPPLY, AMBIENT, MAXIMUM, PACKAGE])
        } else {
            return Open {
                ordering: false,
                ..Open::all()
            };
        };
        Open {
            pins,
            ordering: false,
            properties: properties
                .into_iter()
                .flatten()
                .map(|p| (*p).to_owned())
                .collect(),
        }
    }
    pub fn is_empty(&self) -> bool {
        !self.pins && !self.ordering && self.properties.is_empty()
    }

    /// Any answer closes a question, also a partial pin table: the first non-empty table wins in
    /// [`crate::merge`], so reading a second one would be thrown away.
    fn close(&mut self, got: &Extraction) {
        self.pins &= got.pins.is_empty();
        self.ordering &= got.ordering.is_empty();
        self.properties
            .retain(|p| !got.values.iter().any(|v| &v.property == p));
    }

    /// The part of an extraction that answers an open question.
    pub fn keep(&self, mut got: Extraction) -> Extraction {
        if !self.pins {
            got.pins.clear();
        }
        if !self.ordering {
            got.ordering.clear();
        }
        got.values.retain(|v| self.properties.contains(&v.property));
        got
    }
}

/// One pass over a document's extractors, which are given in order of cost.
pub struct Tiers {
    cost: Cost,
    /// Open when the current tier began. Extractors of one tier do not see each other's answers.
    open: Open,
    left: Open,
}

impl Tiers {
    pub fn new(wanted: Open) -> Tiers {
        Tiers {
            cost: Cost::Free,
            open: wanted.clone(),
            left: wanted,
        }
    }

    /// Whether [`Tiers::extract`] would run this extractor now. Lets a caller put off work the
    /// extractor needs, such as OCR.
    pub fn due(&mut self, ex: &dyn Extractor) -> bool {
        if ex.cost() > self.cost {
            self.cost = ex.cost();
            self.open = self.left.clone();
        }
        ex.cost() == Cost::Free || ex.fills(&self.open)
    }

    /// `None` when cheaper extractors answered everything this one could.
    pub fn extract(
        &mut self,
        ex: &dyn Extractor,
        doc: &PageText,
        hint: &Hint,
    ) -> Option<Result<Extraction, String>> {
        if !self.due(ex) {
            return None;
        }
        let got = if ex.cost() == Cost::Free {
            ex.extract(doc, hint)
        } else {
            ex.extract_open(doc, hint, &self.open)
        };
        if let Ok(x) = &got {
            self.left.close(x);
        }
        Some(got)
    }

    /// What no extractor has answered so far.
    pub fn left(&self) -> &Open {
        &self.left
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Extracted, ModelExtractor, PinRow, merge};
    use std::cell::Cell;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use zs_model::Value;

    struct Fixed {
        cost: Cost,
        out: Extraction,
        runs: Cell<u32>,
    }

    impl Extractor for Fixed {
        fn name(&self) -> &str {
            "fixed"
        }
        fn version(&self) -> u32 {
            1
        }
        fn cost(&self) -> Cost {
            self.cost
        }
        fn extract(&self, _: &PageText, _: &Hint) -> Result<Extraction, String> {
            self.runs.set(self.runs.get() + 1);
            Ok(self.out.clone())
        }
    }

    fn value(property: &str, text: &str) -> Extracted {
        Extracted {
            property: property.into(),
            value: Value::text(text),
            conditions: Vec::new(),
            page: 1,
            bbox: None,
            text: text.into(),
            confidence: 0.9,
        }
    }

    fn pin(number: &str, name: &str) -> PinRow {
        PinRow {
            number: number.into(),
            name: name.into(),
            pin_type: None,
            description: String::new(),
            page: 1,
            bbox: None,
        }
    }

    fn fixed(cost: Cost, values: Vec<Extracted>, pins: Vec<PinRow>) -> Fixed {
        Fixed {
            cost,
            out: Extraction {
                values,
                pins,
                ..Extraction::default()
            },
            runs: Cell::new(0),
        }
    }

    #[test]
    fn a_category_asks_for_what_its_parts_have() {
        let all = Open::all().properties;
        let asks = |c: &str, p: &str| Open::for_category(c).properties.iter().any(|x| x == p);
        // The categories of the loop's parts.
        for (category, pins, supply, output) in [
            (
                "Voltage Regulators - Linear, Low Drop Out (LDO) Regulators",
                true,
                true,
                true,
            ),
            ("DC-DC Converters", true, true, true),
            ("MOSFETs", true, false, false),
            ("Bipolar (BJT)", true, false, false),
            ("ESD and Surge Protection (TVS/ESD)", true, false, false),
            ("LED Indication - Discrete", true, false, false),
            (
                "Multilayer Ceramic Capacitors MLCC - SMD/SMT",
                false,
                false,
                false,
            ),
            ("Chip Resistor - Surface Mount", false, false, false),
            ("Crystals", false, false, false),
            ("Crystal Oscillators", true, true, false),
            ("Operational Amplifier", true, true, false),
            ("Microcontrollers (MCU/MPU/SOC)", true, true, false),
            ("Shift Registers", true, true, false),
            ("NOR FLASH", true, true, false),
            ("USB Converters", true, true, false),
            ("USB Connectors", true, false, false),
            ("LED Drivers", true, true, false),
            ("MOSFET Gate Drivers", true, true, false),
            ("Schottky Barrier Rectifiers", true, false, false),
        ] {
            let open = Open::for_category(category);
            assert_eq!(open.pins, pins, "{category}");
            assert_eq!(asks(category, "supply_voltage.recommended"), supply, "{category}");
            assert_eq!(asks(category, "output_voltage.nominal"), output, "{category}");
            assert!(asks(category, "package") && !open.ordering, "{category}");
            assert!(open.properties.iter().all(|p| all.contains(p)), "{category}");
        }
        for unknown in ["", "New Arrivals", "SMT"] {
            assert_eq!(Open::for_category(unknown).properties, all);
        }
    }

    #[test]
    fn a_transistor_with_everything_read_costs_nothing() {
        let (doc, hint) = (PageText::default(), Hint::default());
        let open = Open::for_category("MOSFETs");
        let values = open.properties.iter().map(|p| value(p, "x")).collect();
        let free = fixed(Cost::Free, values, vec![pin("1", "G")]);
        let model = ModelExtractor::new("http://127.0.0.1:1", "fake", "no-key");
        let mut t = Tiers::new(open);
        t.extract(&free, &doc, &hint).unwrap().unwrap();
        assert!(t.extract(&model, &doc, &hint).is_none());
    }
    fn wanted(properties: &[&str]) -> Open {
        Open {
            pins: true,
            ordering: false,
            properties: properties.iter().map(|p| (*p).to_owned()).collect(),
        }
    }

    #[test]
    fn a_dearer_tier_runs_only_for_what_is_open() {
        let (doc, hint) = (PageText::default(), Hint::default());
        let free = fixed(Cost::Free, vec![value("a", "x")], vec![pin("1", "IN")]);
        let slow = fixed(Cost::Slow, vec![value("a", "y"), value("b", "z")], vec![]);
        let paid = fixed(Cost::Paid, vec![value("b", "never")], vec![]);
        let mut t = Tiers::new(wanted(&["a", "b"]));
        let parts: Vec<Extraction> = [&free, &slow, &paid]
            .into_iter()
            .filter_map(|e| t.extract(e, &doc, &hint))
            .map(Result::unwrap)
            .collect();
        let got = merge(parts);
        assert_eq!(got.values, vec![value("a", "x"), value("b", "z")]);
        assert_eq!((slow.runs.get(), paid.runs.get()), (1, 0));
        assert!(t.left().is_empty());
    }

    #[test]
    fn extractors_of_one_tier_all_run_in_full() {
        let (doc, hint) = (PageText::default(), Hint::default());
        let first = fixed(Cost::Free, vec![value("a", "1")], vec![]);
        let second = fixed(Cost::Free, vec![value("a", "2"), value("other", "3")], vec![]);
        let mut t = Tiers::new(wanted(&["a"]));
        t.extract(&first, &doc, &hint).unwrap().unwrap();
        let got = t.extract(&second, &doc, &hint).unwrap().unwrap();
        assert_eq!(got.values.len(), 2);
    }

    #[test]
    fn ocr_is_not_due_once_pins_are_known() {
        let (doc, hint) = (PageText::default(), Hint::default());
        let mut t = Tiers::new(Open::all());
        assert!(t.due(&crate::OcrPinout));
        let mut t = Tiers::new(Open::all());
        let table = fixed(Cost::Free, vec![], vec![pin("1", "IN")]);
        t.extract(&table, &doc, &hint).unwrap().unwrap();
        assert!(!t.due(&crate::OcrPinout));
    }

    /// Answers one chat/completions request with `content` and returns the request body.
    fn endpoint(content: &str) -> (String, std::thread::JoinHandle<String>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let body = serde_json::json!({"choices": [{"message": {"content": content}}]}).to_string();
        let handle = std::thread::spawn(move || {
            let (stream, _) = server.accept().unwrap();
            let mut r = BufReader::new(stream);
            let mut len = 0;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut got = vec![0; len];
            r.read_exact(&mut got).unwrap();
            write!(
                r.get_mut(),
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            String::from_utf8(got).unwrap()
        });
        (base, handle)
    }

    #[test]
    fn the_model_is_asked_for_the_open_questions_only() {
        let (doc, hint) = (PageText::default(), Hint::default());
        let [known, open] = [crate::model::PROPERTIES[0], "package"];
        let (base, server) = endpoint(
            &serde_json::json!({
                "values": [
                    {"property": known, "value": 99, "unit": "V", "page": 1},
                    {"property": open, "value": "SOIC-8", "page": 2, "text": "SOIC-8"}
                ],
                "pins": [{"number": "1", "name": "WRONG"}]
            })
            .to_string(),
        );
        let model = ModelExtractor::new(&base, "fake", "no-key");
        let free = fixed(Cost::Free, vec![value(known, "6 V")], vec![pin("1", "IN")]);
        let mut t = Tiers::new(wanted(&[known, open]));
        t.extract(&free, &doc, &hint).unwrap().unwrap();
        let got = t.extract(&model, &doc, &hint).unwrap().unwrap();
        assert_eq!(got.values.len(), 1);
        assert_eq!(got.values[0].property, open);
        assert!(got.pins.is_empty());
        let asked = server.join().unwrap();
        assert!(asked.contains("Still open: package."), "{asked}");
    }

    #[test]
    fn nothing_open_means_no_paid_call() {
        let (doc, hint) = (PageText::default(), Hint::default());
        // Nothing listens there: a call would be an error, not `None`.
        let model = ModelExtractor::new("http://127.0.0.1:1", "fake", "no-key");
        let free = fixed(Cost::Free, vec![value("a", "x")], vec![pin("1", "IN")]);
        let mut t = Tiers::new(wanted(&["a"]));
        t.extract(&free, &doc, &hint).unwrap().unwrap();
        assert!(t.extract(&model, &doc, &hint).is_none());
    }
}
