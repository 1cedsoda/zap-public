//! The bill of materials: part instances grouped by part, value, package, footprint and the other
//! parameters, with their references and quantity. A generic part (a resistor whose value is a derived
//! range) shows the range it resolved to and its nominal, so purchasing sees what any part in the range
//! satisfies. The manufacturer and manufacturer part number columns say what a line is bought as
//! ([`bought_as`]): the part that was chosen, else the one the design names (`std::parts`, the parameter
//! `part: PartId`). With a [`BomSupplier`] (the lock and supply snapshot, `zap_build::supply`) every line also gets
//! distributor, SKU, ordered quantity, prices and alternates; without one the format is unchanged.

use std::collections::BTreeMap;
use std::fmt;

use zap_base::units::DisplayOptions;
use zap_geom::board::footprint::HEIGHT_PARAM;
use zap_geom::board::{DENSITY_PARAM, Footprints, PACKAGE_PARAM, names_part, resolve};
use zap_model::{Design, Path};

use crate::gerber::StageParts;
use crate::gerber::fmt::{csv, json_str};
use crate::gerber::value::{param_text, resolved, value_text};

#[cfg(test)]
mod tests;

/// The parameter that holds a part's value.
pub const VALUE_PARAM: &str = "value";
/// The parameter that holds a curated part's identity (`zap_solvers::parts::PART_PARAM`, a `PartId` struct).
pub const PART_PARAM: &str = "part";

/// A part's value: its text and, for a quantity, the bounds of the range and the nominal.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BomValue {
    pub text: String,
    pub min: Option<String>,
    pub max: Option<String>,
    pub nominal: Option<String>,
}

/// One line: every instance with the same part, value, package, footprint and parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BomLine {
    pub part: String,
    /// What the line is bought as ([`bought_as`]); `None` for a generic part that nobody has chosen.
    pub manufacturer: Option<String>,
    pub mpn: Option<String>,
    /// `None`: the part has no `value` parameter.
    pub value: Option<BomValue>,
    pub package: String,
    pub footprint: String,
    /// The other declared parameters as text, by name.
    pub params: BTreeMap<String, String>,
    /// Instance paths in path order.
    pub references: Vec<String>,
    /// How the line is bought, when a [`BomSupplier`] was given and knows.
    pub supply: Option<BomSupply>,
    /// What is known of the life of the part at its manufacturer ([`mark_market`]).
    pub market: Option<String>,
}

/// The purchase columns of a line: the part the lock chose and the offer it is bought from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BomSupply {
    pub manufacturer: String,
    pub mpn: String,
    /// Empty when the part has no offer.
    pub distributor: String,
    pub sku: String,
    /// Pieces ordered for the whole build (at least the minimum order quantity).
    pub ordered: u64,
    pub currency: String,
    /// Decimal text, as the distributor lists it.
    pub unit_price: Option<String>,
    /// `unit_price` times `ordered`.
    pub extended_price: Option<String>,
    /// What may be bought instead (`Manufacturer MPN`): the verified drop-in alternates of the lock, best first, and
    /// the part the design names where another one was chosen.
    pub alternates: Vec<String>,
}

/// A part by its manufacturer and the manufacturer's number.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartName {
    pub manufacturer: String,
    pub mpn: String,
}

impl fmt::Display for PartName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(format!("{} {}", self.manufacturer, self.mpn).trim())
    }
}

/// The part chosen for one instance.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chosen {
    pub part: PartName,
    /// The part the source names, where the design given has the chosen one in its place already.
    pub named: Option<PartName>,
    /// Where it is bought, in the supplier's words. Equal parts from two sources are two lines.
    pub source: String,
}

/// What is known of the life of the parts at their manufacturers (`active`, `obsolete`), by instance path.
pub type Markets = BTreeMap<String, String>;

/// Writes what is known of each part's market into its line; the lines are by instance path still.
pub fn mark_market(lines: &mut [BomLine], markets: &Markets) {
    for line in lines {
        let said: std::collections::BTreeSet<&str> = line
            .references
            .iter()
            .filter_map(|r| markets.get(r))
            .map(String::as_str)
            .collect();
        line.market = (!said.is_empty()).then(|| said.into_iter().collect::<Vec<_>>().join("; "));
    }
}
/// The port through which the outputs learn what is bought (the lock and supply snapshot).
pub trait BomSupplier: std::fmt::Debug {
    /// How the instances at the paths `references` are bought together: plain data for one line, `None` if they are
    /// not bought as one part.
    fn supply(&self, references: &[String]) -> Option<BomSupply>;

    /// The part chosen for the instance at the path `reference`; `None` where nobody has chosen one.
    fn chosen(&self, reference: &str) -> Option<Chosen>;
}

/// What the instance at `path` is bought as: the part that was chosen for it, else the one the design names. Every
/// output that names a part asks here, so that no two of them name different ones.
pub fn bought_as(design: &Design, path: &Path, supplier: Option<&dyn BomSupplier>) -> Option<PartName> {
    let chosen = supplier.and_then(|s| s.chosen(&path.to_string()));
    chosen.map(|c| c.part).or_else(|| named_part(design, path))
}

/// The extra CSV columns when any line has supply.
pub const SUPPLY_CSV_HEADER: &str = ",Distributor,SKU,Ordered,Currency,Unit price,Extended price,Alternates";

/// Names every line's references by their designators (a path without one keeps its text), in
/// designator order (`R2` before `R10`).
pub fn designate(lines: &mut [BomLine], designators: &zap_model::Designators) {
    for line in lines {
        for reference in &mut line.references {
            if let Some(d) = Path::parse(reference).and_then(|p| designators.get(&p)) {
                *reference = d.to_owned();
            }
        }
        line.references.sort_by(|a, b| zap_model::refdes::compare(a, b));
    }
}

impl BomLine {
    pub fn quantity(&self) -> usize {
        self.references.len()
    }

    /// The column for the life of the part: `unknown` is said, and nothing of a part that nobody has chosen.
    pub fn market_text(&self) -> &str {
        match (&self.market, &self.mpn) {
            (Some(known), _) => known,
            (None, Some(_)) => "unknown",
            (None, None) => "",
        }
    }
}

/// What the instances of one line have in common; the lines come in this order.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    part: String,
    named: Option<PartName>,
    value: Option<BomValue>,
    package: String,
    footprint: String,
    params: BTreeMap<String, String>,
    stage: usize,
    chosen: Option<Chosen>,
}

/// The lines of `design` as it is written: every part instance (a component marked `part`), grouped, in the order of
/// part, value, package, footprint and parameters.
pub fn lines(design: &Design, footprints: &Footprints, options: &DisplayOptions) -> Vec<BomLine> {
    purchased(design, footprints, options, &[], None)
}

/// [`lines`] as they are bought: parts of different stages, and equal parts that were chosen differently, have lines of
/// their own.
pub fn purchased(
    design: &Design,
    footprints: &Footprints,
    options: &DisplayOptions,
    stages: &[StageParts],
    supplier: Option<&dyn BomSupplier>,
) -> Vec<BomLine> {
    let mut groups: BTreeMap<Key, Vec<String>> = BTreeMap::new();
    for (path, instance) in design.instances() {
        let Some(def) = design.component(&instance.def) else {
            continue;
        };
        if !def.part || !design.is_fitted(path) {
            continue;
        }
        let value = bom_value(design, path, options);
        let package = instance
            .params
            .get(PACKAGE_PARAM)
            .map(value_text)
            .unwrap_or_default();
        let resolved = resolve(design, path, footprints);
        if resolved.is_made_with_board(names_part(design, path)) {
            continue;
        }
        let footprint = resolved.footprint.name.clone();
        let params = def
            .params
            .keys()
            // Layout and placement inputs (body height, the assembler's rotation) say nothing to purchasing.
            .filter(|name| {
                ![
                    VALUE_PARAM,
                    PACKAGE_PARAM,
                    DENSITY_PARAM,
                    HEIGHT_PARAM,
                    crate::gerber::jlcpcb::CPL_ROTATION_PARAM,
                ]
                .contains(&name.as_str())
            })
            .filter_map(|name| Some((name.clone(), param_text(design, path, name, options)?)))
            .collect();
        let mut of_stages = stages.iter();
        let reference = path.to_string();
        let chosen = supplier.and_then(|s| s.chosen(&reference));
        let named = chosen.as_ref().and_then(|c| c.named.clone());
        let key = Key {
            part: instance.type_name().to_owned(),
            named: named.or_else(|| named_part(design, path)),
            value,
            package,
            footprint,
            params,
            stage: of_stages
                .position(|s| s.parts.contains(path))
                .unwrap_or(usize::MAX),
            chosen,
        };
        groups.entry(key).or_default().push(reference);
    }
    let text = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    let line = |(key, references): (Key, Vec<String>)| {
        let first = references.first().and_then(|r| Path::parse(r));
        let bought = first.and_then(|path| bought_as(design, &path, supplier));
        let mut supply = supplier.and_then(|s| s.supply(&references));
        if let (Some(supply), Some(bought)) = (&mut supply, &bought) {
            let own = bought.to_string();
            supply.alternates.retain(|a| *a != own);
            let named = key.named.as_ref().map(ToString::to_string);
            let other = named.filter(|n| *n != own && !supply.alternates.contains(n));
            supply.alternates.extend(other);
        }
        BomLine {
            part: key.part,
            manufacturer: bought.as_ref().and_then(|b| text(&b.manufacturer)),
            mpn: bought.as_ref().and_then(|b| text(&b.mpn)),
            value: key.value,
            package: key.package,
            footprint: key.footprint,
            params: key.params,
            references,
            supply,
            market: None,
        }
    };
    groups.into_iter().map(line).collect()
}

/// The part the design names for the instance (its `part` parameter), when it names one.
pub fn named_part(design: &Design, path: &Path) -> Option<PartName> {
    let Some(zap_model::Value::Struct { fields, .. }) =
        design.instance(path).and_then(|i| i.params.get(PART_PARAM))
    else {
        return None;
    };
    let text = |name: &str| match fields.get(name) {
        Some(zap_model::Value::Str(s)) => s.clone(),
        _ => String::new(),
    };
    let name = PartName {
        manufacturer: text("manufacturer"),
        mpn: text("mpn"),
    };
    (name != PartName::default()).then_some(name)
}
fn bom_value(design: &Design, path: &Path, options: &DisplayOptions) -> Option<BomValue> {
    if let Some(r) = resolved(design, path, VALUE_PARAM) {
        let (min, max, nominal) = r.bounds(options);
        return Some(BomValue {
            text: r.text(options),
            min,
            max,
            nominal,
        });
    }
    param_text(design, path, VALUE_PARAM, options).map(|text| BomValue {
        text,
        min: None,
        max: None,
        nominal: None,
    })
}

pub const CSV_HEADER: &str =
    "Item,Qty,References,Part,Manufacturer,MPN,Value,Nominal,Min,Max,Package,Footprint,Market,Parameters";

/// The BOM as CSV; references are separated by spaces, parameters by `; ` as `name=value`.
pub fn write_csv(lines: &[BomLine]) -> String {
    let supplied = lines.iter().any(|l| l.supply.is_some());
    let mut out = String::from(CSV_HEADER);
    if supplied {
        out.push_str(SUPPLY_CSV_HEADER);
    }
    out.push('\n');
    for (i, line) in lines.iter().enumerate() {
        let v = line.value.as_ref();
        let field = |f: fn(&BomValue) -> Option<&String>| csv(v.and_then(f).map_or("", |s| s.as_str()));
        let params: Vec<String> = line.params.iter().map(|(k, v)| format!("{k}={v}")).collect();
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            i + 1,
            line.quantity(),
            csv(&line.references.join(" ")),
            csv(&line.part),
            csv(line.manufacturer.as_deref().unwrap_or("")),
            csv(line.mpn.as_deref().unwrap_or("")),
            csv(v.map_or("", |v| v.text.as_str())),
            field(|v| v.nominal.as_ref()),
            field(|v| v.min.as_ref()),
            field(|v| v.max.as_ref()),
            csv(&line.package),
            csv(&line.footprint),
            csv(line.market_text()),
            csv(&params.join("; "))
        ));
        if supplied {
            let s = line.supply.as_ref();
            let text = |f: fn(&BomSupply) -> String| s.map(f).unwrap_or_default();
            out.push_str(&format!(
                ",{},{},{},{},{},{},{}",
                csv(&text(|s| s.distributor.clone())),
                csv(&text(|s| s.sku.clone())),
                s.map_or(String::new(), |s| s.ordered.to_string()),
                csv(&text(|s| s.currency.clone())),
                csv(&text(|s| s.unit_price.clone().unwrap_or_default())),
                csv(&text(|s| s.extended_price.clone().unwrap_or_default())),
                csv(&text(|s| s.alternates.join("; "))),
            ));
        }
        out.push('\n');
    }
    out
}

/// The `"supply"` member of a JSON line, with its leading comma.
fn supply_json(supply: Option<&BomSupply>) -> String {
    let Some(s) = supply else {
        return ",\n      \"supply\": null".to_owned();
    };
    let opt = |v: &Option<String>| v.as_ref().map_or_else(|| "null".to_owned(), |s| json_str(s));
    format!(
        ",\n      \"supply\": {{ \"distributor\": {}, \"sku\": {}, \"ordered\": {}, \"currency\": {}, \"unit_price\": {}, \"extended_price\": {}, \"alternates\": [{}] }}",
        json_str(&s.distributor),
        json_str(&s.sku),
        s.ordered,
        json_str(&s.currency),
        opt(&s.unit_price),
        opt(&s.extended_price),
        s.alternates
            .iter()
            .map(|a| json_str(a))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// The BOM as JSON: `{"name": .., "lines": [{"item", "quantity", "references", "part", "value",
/// "manufacturer", "mpn", "package", "footprint", "market", "parameters"}]}`; `value` is `null` or `{"text",
/// "nominal", "min", "max"}`, `manufacturer` and `mpn` are `null` for a generic part without a lock. With
/// supply, each line also has `"supply"`: `null` or `{"distributor", "sku", "ordered", "currency",
/// "unit_price", "extended_price", "alternates"}`.
pub fn write_json(name: &str, lines: &[BomLine]) -> String {
    let opt = |v: &Option<String>| v.as_ref().map_or_else(|| "null".to_owned(), |s| json_str(s));
    let supplied = lines.iter().any(|l| l.supply.is_some());
    let mut out = format!("{{\n  \"name\": {},\n  \"lines\": [", json_str(name));
    for (i, line) in lines.iter().enumerate() {
        out.push_str(if i == 0 { "\n" } else { ",\n" });
        let refs: Vec<String> = line.references.iter().map(|r| json_str(r)).collect();
        let value = match &line.value {
            None => "null".to_owned(),
            Some(v) => format!(
                "{{ \"text\": {}, \"nominal\": {}, \"min\": {}, \"max\": {} }}",
                json_str(&v.text),
                opt(&v.nominal),
                opt(&v.min),
                opt(&v.max)
            ),
        };
        let params: Vec<String> = line
            .params
            .iter()
            .map(|(k, v)| format!("{}: {}", json_str(k), json_str(v)))
            .collect();
        out.push_str(&format!(
            "    {{\n      \"item\": {},\n      \"quantity\": {},\n      \"references\": [{}],\n      \"part\": {},\n      \"manufacturer\": {},\n      \"mpn\": {},\n      \"value\": {},\n      \"package\": {},\n      \"footprint\": {},\n      \"market\": {},\n      \"parameters\": {{{}}}{}\n    }}",
            i + 1,
            line.quantity(),
            refs.join(", "),
            json_str(&line.part),
            opt(&line.manufacturer),
            opt(&line.mpn),
            value,
            json_str(&line.package),
            json_str(&line.footprint),
            opt(&Some(line.market_text().to_owned()).filter(|m| !m.is_empty())),
            params.join(", "),
            if supplied { supply_json(line.supply.as_ref()) } else { String::new() }
        ));
    }
    out.push_str("\n  ]\n}\n");
    out
}
