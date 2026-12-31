//! The "insert part" dialog as data: which catalog entries match a search, which parameters it asks for
//! (quantities in a quantity field with their unit, the rest as text), and the arguments a filled form
//! gives the new instance.

use zap_base::units::Dim;
use zap_protocol::Query;
use zap_protocol::op::{CatalogEntry, CatalogParam};
use zap_protocol::parts::{PartHit, PartKind, PartsAnswer};

/// How many matches the dialog lists.
pub const SHOWN: usize = 8;

/// Asks for every component that the project can use as it is: the dialog and the panel search in what they have.
pub fn question() -> Query {
    Query::Parts {
        words: None,
        fits: None,
        any_package: None,
        like: None,
        what: Some(PartKind::Part),
        source: None,
        available: Some(true),
        package: None,
        pins: None,
        in_stock: None,
        price: None,
        quantity: None,
        limit: Some(i64::MAX),
    }
}

/// The components of the answer to [`question`]. What the root file itself declares needs no import and is left out: the
/// operation names a component by what `use` takes.
pub fn catalog(found: &PartsAnswer) -> Vec<CatalogEntry> {
    found.hits.iter().filter_map(PartHit::component).collect()
}
/// The entries whose name or path contains every word of `query` (any case), best first: name matches
/// before path or documentation matches, of these the ones that name the word earliest, then std's passives before
/// other modules, then by path. `3.3V` also finds `3.3 V`.
pub fn matches<'a>(catalog: &'a [CatalogEntry], query: &str) -> Vec<&'a CatalogEntry> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut hits: Vec<((u8, usize), &CatalogEntry)> = catalog
        .iter()
        .filter_map(|e| {
            let name = e.name.to_lowercase();
            let text = format!("{} {}", e.path.to_lowercase(), e.doc.to_lowercase());
            let close: String = text.split_whitespace().collect();
            let is_value = |w: &str| w.starts_with(|c: char| c.is_ascii_digit());
            let place = |w: &String| {
                text.find(w.as_str())
                    .or_else(|| close.find(w.as_str()).filter(|_| is_value(w)))
            };
            let places = words.iter().map(place).collect::<Option<Vec<usize>>>()?;
            let rank = match words.first() {
                Some(w) if name == *w => (0, 0),
                Some(w) if name.starts_with(w.as_str()) => (1, 0),
                Some(w) if name.contains(w.as_str()) => (2, 0),
                _ => (3, places.first().copied().unwrap_or(0)),
            };
            Some((rank, e))
        })
        .collect();
    hits.sort_by(|(ra, a), (rb, b)| {
        ra.cmp(rb)
            .then_with(|| (!a.path.starts_with("std::passive")).cmp(&!b.path.starts_with("std::passive")))
            .then_with(|| a.path.cmp(&b.path))
    });
    hits.into_iter().map(|(_, e)| e).collect()
}

/// What the parts view asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Words, or a part as a source has it (`Capacitor(value: 80nF .. 120nF)`): then the real parts it can be.
    pub words: String,
    pub source: Option<String>,
    pub package: String,
    /// With its currency (`0.05 USD`).
    pub price: String,
    pub in_stock: bool,
}

/// How many hits the parts view lists.
const LISTED: i64 = 100;

impl Filter {
    pub fn query(&self) -> Query {
        let text = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
        let (like, words) = match text(&self.words) {
            Some(part) if part.contains('(') => (Some(part), None),
            words => (None, words),
        };
        Query::Parts {
            words,
            fits: None,
            any_package: None,
            like,
            what: None,
            source: self.source.clone(),
            available: None,
            package: text(&self.package),
            pins: None,
            in_stock: self.in_stock.then_some(true),
            price: text(&self.price),
            quantity: None,
            limit: Some(LISTED),
        }
    }
}

/// What a line of the list says beside the name.
pub fn detail(hit: &PartHit) -> String {
    let own = [hit.source.as_str(), hit.value.as_str(), hit.package.as_str()];
    let own = own.into_iter().filter(|s| !s.is_empty() && *s != hit.name);
    own.collect::<Vec<_>>().join(" · ")
}

/// Whether somebody has to say something before the part is one: a parameter without a default.
pub fn has_open_params(entry: &CatalogEntry) -> bool {
    fields(entry).iter().any(|f| f.default.is_none())
}
/// How a parameter is entered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// A quantity of this dimension; bare numbers take `unit`.
    Quantity { dim: Dim, unit: &'static str },
    /// Expression text as written (`Chip(I0402)`, `4`).
    Text,
}

/// One parameter of the form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: String,
    pub kind: FieldKind,
    /// The default as written, shown as the placeholder; an empty field keeps it.
    pub default: Option<String>,
}

/// The dimension and default unit of a quantity type of std (`Resistance` → Ω).
pub fn quantity_kind(ty: &str) -> Option<(Dim, &'static str)> {
    Some(match ty {
        "Resistance" => (Dim::RESISTANCE, "Ω"),
        "Capacitance" => (Dim::CAPACITANCE, "F"),
        "Inductance" => (Dim::INDUCTANCE, "H"),
        // Untranslated: names and units of the language.
        "Voltage" => (Dim::VOLTAGE, "V"),
        "Current" => (Dim::CURRENT, "A"),
        "Wattage" | "Power" => (Dim::POWER, "W"),
        "Frequency" => (Dim::FREQUENCY, "Hz"),
        "Time" | "Duration" => (Dim::TIME, "s"),
        "Length" => (Dim::LENGTH, "m"),
        _ => return None,
    })
}

/// The form of `entry`: parameters without a default first (what the part needs), then the others; the
/// symbol is chosen by the part and left out.
pub fn fields(entry: &CatalogEntry) -> Vec<Field> {
    let field = |p: &CatalogParam| Field {
        name: p.name.clone(),
        ty: p.ty.clone(),
        kind: quantity_kind(&p.ty).map_or(FieldKind::Text, |(dim, unit)| FieldKind::Quantity { dim, unit }),
        default: p.default.clone(),
    };
    // What a real part is made of (`PartId { .. }`, `Land { .. }`) is its data, not a choice of who places it.
    // Untranslated: the name of a type.
    let is_data = |p: &&CatalogParam| {
        p.ty != "Package" && p.default.as_deref().is_some_and(|default| default.contains('{'))
    };
    let shown = entry.params.iter().filter(|p| p.name != "symbol" && !is_data(p));
    let (open, defaulted): (Vec<&CatalogParam>, Vec<&CatalogParam>) =
        shown.partition(|p| p.default.is_none());
    open.into_iter().chain(defaulted).map(field).collect()
}

/// The arguments of the new instance: every field with text, in form order.
pub fn args(fields: &[Field], texts: &[String]) -> Vec<(String, String)> {
    fields
        .iter()
        .zip(texts)
        .filter(|(f, t)| !t.trim().is_empty() && f.default.as_deref() != Some(t.trim()))
        .map(|(f, t)| (f.name.clone(), t.trim().to_owned()))
        .collect()
}
