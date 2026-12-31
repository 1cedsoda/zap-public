//! The parts that are alike ([`Query::Similar`]).

use std::collections::BTreeMap;

use zap_base::num::Bound;
use zap_base::units::UnitTable;
use zap_build::Build;
use zap_geom::board::footprint::resolve;
use zap_lang::query::origin::{Places, Written};
use zap_model::Path;
use zap_protocol::query::{Query, SimilarPart, WrittenAt, WrittenBy};

use super::provenance;
use super::query::{Texts, Values, params, table, within};

/// What parts are compared in unless something else is asked for.
const SAME: [&str; 3] = ["component", "value", "footprint"];

pub(super) fn similar(build: &Build, texts: &Texts, query: &Query) -> Result<Vec<SimilarPart>, String> {
    let Query::Similar {
        like,
        same,
        component,
        params: values,
        meaning,
        footprint,
        prefix,
        param,
    } = query
    else {
        return Ok(Vec::new());
    };
    let all = parts(build);
    let mut wanted = Vec::new();
    for value in values.iter().flatten() {
        let (name, value) = value
            .split_once('=')
            .ok_or_else(|| format!("`{value}` is not `parameter=value`"))?;
        wanted.push((name.trim(), value.trim()));
    }
    let model = match like {
        Some(path) => {
            let found = all.iter().find(|p| p.path == *path);
            Some(found.ok_or_else(|| format!("`{path}` is not a part of the design"))?)
        }
        None => None,
    };
    let default = SAME.map(str::to_owned);
    let same = same.as_deref().unwrap_or(&default);
    let has = |text: &str, part: &str| text.to_lowercase().contains(&part.to_lowercase());
    let holds = |part: &&SimilarPart| {
        let alike = model.is_none_or(|m| same.iter().all(|what| is_alike(m, part, what)));
        let package = part.params.get("package").map_or("", String::as_str);
        alike
            && component.as_ref().is_none_or(|c| part.component == *c)
            && wanted.iter().all(|(name, value)| {
                let text = part.params.get(*name);
                text.is_some_and(|text| is_value(text, value))
            })
            && meaning.as_ref().is_none_or(|m| part.meanings.contains(m))
            && footprint
                .as_ref()
                .is_none_or(|f| has(&part.footprint, f) || has(package, f))
            && Path::parse(&part.path).is_some_and(|p| within(&p, prefix.as_deref()))
    };
    let mut found: Vec<SimilarPart> = all.iter().filter(holds).cloned().collect();
    if let Some(param) = param {
        state(build, texts, &mut found, param);
    }
    Ok(found)
}

/// Every part of the design, those that are not fitted included.
fn parts(build: &Build) -> Vec<SimilarPart> {
    let elaborated = build.elaborated();
    let design = &elaborated.design;
    let footprints = &build.setup().footprints;
    let designators = &build.designators().assembly;
    let mut meanings: BTreeMap<&Path, Vec<String>> = BTreeMap::new();
    for purpose in &elaborated.purposes {
        let of = meanings.entry(&purpose.part).or_default();
        if !of.contains(&purpose.meaning) {
            of.push(purpose.meaning.clone());
        }
    }
    let mut values = Values::default();
    let instances = design.instances().iter();
    instances
        .filter(|(_, i)| design.component(&i.def).is_some_and(|def| def.part))
        .map(|(path, i)| SimilarPart {
            path: path.to_string(),
            reference: designators.reference(path),
            component: i.type_name().to_owned(),
            footprint: resolve(design, path, footprints).footprint.name.clone(),
            meanings: meanings.get(path).cloned().unwrap_or_default(),
            params: params(design, path, &mut values),
            written: None,
        })
        .collect()
}

fn is_alike(model: &SimilarPart, part: &SimilarPart, what: &str) -> bool {
    let around = |path: &str| path.rsplit_once('.').map(|(around, _)| around.to_owned());
    match what {
        "component" => part.component == model.component,
        "footprint" => part.footprint == model.footprint,
        "meaning" => part.meanings.iter().any(|m| model.meanings.contains(m)) || part.path == model.path,
        "module" => around(&part.path) == around(&model.path),
        // Neither has it, or both have the same.
        name => part.params.get(name) == model.params.get(name),
    }
}

/// Whether a value as the design has it is the one that was asked for: the whole text, or the nominal of a quantity.
fn is_value(text: &str, wanted: &str) -> bool {
    let plain = |s: &str| s.split_whitespace().collect::<String>();
    if plain(text) == plain(wanted) {
        return true;
    }
    if wanted.contains('±') {
        return false;
    }
    let nominal = text.split('±').next().unwrap_or(text);
    match (quantity(nominal), quantity(wanted)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// `100nF` in SI units.
fn quantity(text: &str) -> Option<(zap_base::units::Dim, Bound)> {
    let text = text.trim();
    let end = text.find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | '-' | '_'))?;
    let (number, unit) = text.split_at(end);
    let units: &UnitTable = table();
    let resolved = units.resolve(unit.trim()).ok()?;
    let value = zap_base::num::Decimal::parse(&number.replace('_', "")).ok()?;
    Some((resolved.unit.dim, resolved.to_si(value)))
}

/// Notes at each part where it has its value from.
fn state(build: &Build, texts: &Texts, parts: &mut [SimilarPart], param: &str) {
    let checked = &build.checked().checked;
    let Some(design) = build.design() else { return };
    let places = Places::new(checked, design);
    let instances: BTreeMap<String, usize> = {
        let all = design.instances.iter().enumerate();
        all.map(|(at, i)| (i.path.to_string(), at)).collect()
    };
    let mut locations = provenance::Places::new(texts);
    for part in parts {
        let written = instances
            .get(&part.path)
            .and_then(|at| places.written(*at, param));
        part.written = written.map(|written| {
            let (by, at) = match written {
                Written::Argument(at) => (WrittenBy::Argument, at),
                Written::Open { call, .. } => (WrittenBy::Open, call),
                Written::Patch(by) => (WrittenBy::Patch, by.value.unwrap_or(by.statement)),
                Written::Default(by) => (WrittenBy::Default, by.value.unwrap_or(by.statement)),
                Written::Computed(at) => (WrittenBy::Computed, at),
            };
            WrittenAt {
                by,
                location: locations.location(at),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::is_value;

    #[test]
    fn a_quantity_is_asked_for_by_its_nominal_in_any_prefix() {
        for (text, wanted, is) in [
            ("100nF ± 10%", "100nF", true),
            ("100nF ± 10%", "0.1µF", true),
            ("100nF ± 10%", "100nF±10%", true),
            ("100nF ± 10%", "100nF ± 5%", false),
            ("100nF ± 10%", "100pF", false),
            ("100nF ± 10%", "10nF", false),
            ("100nF ± 10%", "100nH", false),
            ("X7R", "X7R", true),
            ("X7R", "X5R", false),
        ] {
            assert_eq!(is_value(text, wanted), is, "{text} for {wanted}");
        }
    }
}
