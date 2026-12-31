//! The lock file and supply snapshots as the tables a buyer reads. What a file lacks stays an empty cell: the
//! viewers show what is there, `zap check` says whether it is right.

use super::Data;

/// A table with typed columns. Titles are keys of the editor's texts (`table-parts`), which has them per language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    pub title: &'static str,
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    pub title: &'static str,
    /// Sorted and aligned as a number.
    pub number: bool,
    /// In characters.
    pub width: u16,
}

/// What a file says as a whole, and its tables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overview {
    pub facts: Vec<(&'static str, String)>,
    pub sheets: Vec<Sheet>,
}

const fn text(title: &'static str, width: u16) -> Column {
    Column {
        title,
        number: false,
        width,
    }
}

const fn number(title: &'static str, width: u16) -> Column {
    Column {
        title,
        number: true,
        width,
    }
}

fn cell(data: Option<&Data>) -> String {
    data.map(Data::shown).unwrap_or_default()
}

fn facts(entries: &[(&'static str, Option<&Data>)]) -> Vec<(&'static str, String)> {
    entries
        .iter()
        .filter_map(|(name, data)| Some((*name, data.as_ref()?.shown())))
        .filter(|(_, shown)| !shown.is_empty())
        .collect()
}

/// A file of `zap.lock/select`: the pinned part of every instance and the alternates that may take its place, for several
/// contexts one after the other. There is no column for the layers of the supply where the parts were chosen from a
/// single snapshot.
pub fn lock(data: &Data) -> Overview {
    let claims = data.get("pinned").map_or(&[][..], Data::items);
    let layers = pinned_layers(claims);
    let mut found: Vec<(&String, &Data, String)> = Vec::new();
    for claim in claims {
        let contexts = claim.get("used_by").map_or(&[][..], Data::items).iter();
        let contexts = contexts.map(Data::shown).collect::<Vec<_>>().join(", ");
        for (item, pin) in claim.get("items").map_or(&[][..], Data::entries) {
            if let Some(part) = pin.get("result") {
                found.push((item, part, contexts.clone()));
            }
        }
    }
    let mut parts = Vec::new();
    let mut alternates = Vec::new();
    for (instance, part, contexts) in found {
        let offer = part.get("offer");
        let of = |key: &str| cell(part.get(key));
        let offered = |key: &str| cell(offer.and_then(|o| o.get(key)));
        let values: Vec<String> = part
            .get("values")
            .map_or(&[][..], Data::entries)
            .iter()
            .map(|(k, v)| format!("{k} {}", v.shown()))
            .collect();
        // The pieces from shelves, and the layer the rest is bought from.
        let shelves = part.get("shelves").map_or(&[][..], Data::entries);
        let mut from: Vec<String> = shelves
            .iter()
            .map(|(layer, pieces)| format!("{layer}: {}", pieces.shown()))
            .collect();
        from.extend(Some(offered("layer")).filter(|layer| !layer.is_empty()));
        parts.push(vec![
            instance.clone(),
            contexts.clone(),
            of("manufacturer"),
            of("mpn"),
            values.join(", "),
            of("package"),
            from.join(", "),
            offered("distributor"),
            offered("sku"),
            offered("unit_price"),
            offered("currency"),
            of("origin"),
            of("reason"),
        ]);
        for alternate in part.get("alternates").map_or(&[][..], Data::items) {
            let offer = alternate.get("offer");
            let offered = |key: &str| cell(offer.and_then(|o| o.get(key)));
            alternates.push(vec![
                instance.clone(),
                contexts.clone(),
                cell(alternate.get("manufacturer")),
                cell(alternate.get("mpn")),
                offered("layer"),
                offered("distributor"),
                offered("sku"),
                offered("unit_price"),
                offered("currency"),
            ]);
        }
    }
    let mut facts = Vec::new();
    for (title, key) in [
        ("table-boards", "boards"),
        ("table-profile", "profile"),
        ("table-snapshot", "snapshot"),
        ("table-prices-of", "date"),
    ] {
        let mut said: Vec<String> = Vec::new();
        for claim in claims {
            let value = cell(claim.get("from").and_then(|f| f.get(key)));
            if !value.is_empty() && !said.contains(&value) {
                said.push(value);
            }
        }
        if !said.is_empty() {
            facts.push((title, said.join(", ")));
        }
    }
    if !layers.is_empty() {
        facts.push(("table-prices-of", layers.join(", ")));
    }
    let mut overview = Overview {
        facts,
        sheets: vec![
            Sheet {
                title: "table-parts",
                columns: vec![
                    text("table-instance", 14),
                    text(CONTEXTS, 14),
                    text("table-manufacturer", 18),
                    text("table-part-number", 24),
                    text("table-values", 26),
                    text("table-package", 18),
                    text(LAYER, 20),
                    text("table-distributor", 12),
                    text("table-sku", 12),
                    number("table-unit-price", 11),
                    text("table-currency", 9),
                    text("table-origin", 10),
                    text("table-why", 60),
                ],
                rows: parts,
            },
            Sheet {
                title: "table-alternates",
                columns: vec![
                    text("table-instance", 14),
                    text(CONTEXTS, 14),
                    text("table-manufacturer", 26),
                    text("table-part-number", 24),
                    text(LAYER, 20),
                    text("table-distributor", 12),
                    text("table-sku", 12),
                    number("table-unit-price", 11),
                    text("table-currency", 9),
                ],
                rows: alternates,
            },
        ],
    };
    for sheet in &mut overview.sheets {
        if layers.is_empty() {
            sheet.leave_out(LAYER);
        }
        if claims.len() < 2 {
            sheet.leave_out(CONTEXTS);
        }
    }
    overview
}

const LAYER: &str = "table-layer";
const CONTEXTS: &str = "context";

/// The supply layers of pinned parts with their dates: `"layer jlcpcb" = "<file> <date> <checksum>"` in what a result was
/// made from.
fn pinned_layers(claims: &[Data]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (name, value) in claims
        .iter()
        .filter_map(|c| c.get("from"))
        .flat_map(Data::entries)
    {
        let value = value.shown();
        let date = value.rsplit(' ').nth(1);
        if let (Some(layer), Some(date)) = (name.strip_prefix("layer "), date) {
            let said = format!("{layer} {date}");
            if !out.contains(&said) {
                out.push(said);
            }
        }
    }
    out
}

impl Sheet {
    fn leave_out(&mut self, title: &str) {
        let Some(at) = self.columns.iter().position(|c| c.title == title) else {
            return;
        };
        self.columns.remove(at);
        for row in &mut self.rows {
            row.remove(at);
        }
    }
}

/// A supply snapshot: every offer, by the part it was looked up for.
pub fn offers(data: &Data) -> Overview {
    let mut rows = Vec::new();
    let parts = data.get("parts").map_or(&[][..], Data::entries);
    for (wanted, offers) in parts {
        for offer in offers.items() {
            let of = |key: &str| cell(offer.get(key));
            let breaks = offer.get("price_breaks").map_or(&[][..], Data::items);
            let price = |at: Option<&Data>| cell(at.and_then(|b| b.get("unit_price")));
            let steps: Vec<String> = breaks
                .iter()
                .map(|b| format!("{}: {}", cell(b.get("quantity")), cell(b.get("unit_price"))))
                .collect();
            let attributes: Vec<String> = offer
                .get("attributes")
                .map_or(&[][..], Data::entries)
                .iter()
                .map(|(k, v)| format!("{k} {}", v.shown()))
                .collect();
            rows.push(vec![
                wanted.clone(),
                of("manufacturer"),
                of("mpn"),
                of("distributor"),
                of("sku"),
                of("stock"),
                of("moq"),
                price(breaks.first()),
                of("currency"),
                steps.join(", "),
                of("lifecycle"),
                of("package"),
                attributes.join(", "),
            ]);
        }
    }
    let sources: Vec<String> = data
        .get("sources")
        .map_or(&[][..], Data::items)
        .iter()
        .map(Data::shown)
        .collect();
    let mut facts = facts(&[("table-date", data.get("date"))]);
    if !sources.is_empty() {
        facts.push(("table-sources", sources.join(", ")));
    }
    facts.push(("table-looked-up", parts.len().to_string()));
    Overview {
        facts,
        sheets: vec![Sheet {
            title: "table-offers",
            columns: vec![
                text("table-wanted", 22),
                text("table-manufacturer", 26),
                text("table-part-number", 24),
                text("table-distributor", 12),
                text("table-sku", 12),
                number("table-stock", 10),
                number("table-minimum", 9),
                number("table-unit-price", 11),
                text("table-currency", 9),
                text("table-price-breaks", 40),
                text("table-lifecycle", 10),
                text("table-package", 12),
                text("table-attributes", 30),
            ],
            rows,
        }],
    }
}
