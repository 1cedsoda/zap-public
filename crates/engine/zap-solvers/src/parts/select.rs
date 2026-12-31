//! From requirement to manufacturer parts: a [`Requirement`] is an instance's narrowed fields (level 1 of
//! `docs/05-parts.typ`), a candidate *satisfies* it when each of its fields lies within the requirement's
//! field (the same subset check as every other in the system). [`select`] runs the catalog's families and
//! keeps the candidates that satisfy, cheapest first.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use zap_base::num::Limits;
use zap_base::units::Dim;
use zap_model::field::ValueSet;
use zap_model::{Design, Path, Value};

use crate::parts::family::{CHIP_SIZES, Candidate, Family};

#[cfg(test)]
mod tests;

/// The kinds of parts families exist for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Resistor,
    Capacitor,
}

impl Kind {
    /// The kind of an instance of the `std::passive` component `def` (`Resistor`, `std::passive::Capacitor`).
    pub fn of_def(def: &str) -> Option<Kind> {
        match def.rsplit("::").next()? {
            "Resistor" => Some(Kind::Resistor),
            "Capacitor" => Some(Kind::Capacitor),
            _ => None,
        }
    }

    /// The fields that every part of the kind has a value for: what a part decides about its instance.
    pub fn decides(self) -> &'static [&'static str] {
        match self {
            Kind::Resistor => &["value", "power_rated", "v_rated", "tcr"],
            Kind::Capacitor => &["value", "v_rated", "bias_loss"],
        }
    }
}

/// Fields that are conditions of the circuit, not properties of a part: they select nothing themselves
/// but feed derived fields (`v_bias` feeds `c_eff`).
pub const CONDITIONS: [&str; 2] = ["v_bias", "bias_loss"];

/// One thing asked of a part that no part has together with the rest, and what there is when only that is given up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    /// `package`, or the name of the parameter.
    pub what: String,
    /// What is asked for now.
    pub asked: String,
    /// What there is instead, the nearest first.
    pub instead: Vec<String>,
    /// How many parts fit then.
    pub parts: usize,
    /// The package that has to be another one with it, where this alone does not help.
    pub also: Option<OtherPackage>,
}

/// A package to ask for in the place of another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherPackage {
    pub asked: String,
    pub instead: String,
}

/// As advice: `value 100nF ± 10% instead of 100nF`.
impl std::fmt::Display for Way {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {} instead of {}",
            self.what,
            self.instead.join(" or "),
            self.asked
        )?;
        match &self.also {
            Some(also) => write!(f, ", and package {} instead of {}", also.instead, also.asked),
            None => Ok(()),
        }
    }
}
/// How many values [`Way::instead`] names.
const NAMED: usize = 3;

/// What a part must satisfy.
#[derive(Clone, Debug)]
pub struct Requirement {
    pub kind: Kind,
    /// Narrowed quantity fields by name (`value`, `power_rated`, `c_eff`, `v_bias`); fields still open
    /// over their whole dimension are left out.
    pub fields: BTreeMap<String, ValueSet>,
    /// The package as written (`Chip(I0402)`), when one is stated.
    pub package: Option<String>,
    /// Stated discrete parameters (`dielectric`: `X7R`); `Unspecified` is left out.
    pub choices: BTreeMap<String, String>,
}

impl Requirement {
    pub fn new(kind: Kind) -> Requirement {
        Requirement {
            kind,
            fields: BTreeMap::new(),
            package: None,
            choices: BTreeMap::new(),
        }
    }

    pub fn field(mut self, name: &str, set: ValueSet) -> Requirement {
        self.fields.insert(name.to_owned(), set);
        self
    }

    pub fn package(mut self, package: &str) -> Requirement {
        self.package = Some(package.to_owned());
        self
    }

    pub fn choice(mut self, name: &str, value: &str) -> Requirement {
        self.choices.insert(name.to_owned(), value.to_owned());
        self
    }

    /// The requirement of the instance at `path`: its fields as narrowed, its package and discrete
    /// parameters as written. `None` if it is not an instance of a kind families exist for.
    pub fn of(design: &Design, path: &Path) -> Option<Requirement> {
        let instance = design.instance(path)?;
        let mut req = Requirement::new(Kind::of_def(instance.type_name())?);
        for (field_path, field) in design.fields().range(path.clone()..) {
            if !field_path.starts_with(path) {
                break;
            }
            if field_path.parent().as_ref() != Some(path) {
                continue;
            }
            let Some(name) = field_path.last().map(ToString::to_string) else {
                continue;
            };
            if stated(field.value()) {
                req.fields.insert(name, field.value().clone());
            }
        }
        for (name, value) in &instance.params {
            match value {
                Value::Variant { variant, .. } if variant.as_str() == "Unspecified" => {}
                Value::Variant { .. } if name == "package" => req.package = package_key(value),
                Value::Variant { variant, fields, .. } if fields.is_empty() => {
                    req.choices.insert(name.clone(), variant.as_str().to_owned());
                }
                _ => {}
            }
        }
        Some(req)
    }
}

impl Requirement {
    /// Everything it asks for, as `name value`, without what is not about the part that is bought: `bias_loss` is the circuit
    /// model's spread, `symbol` how it is drawn.
    pub fn wants(&self) -> Vec<String> {
        let fields = self
            .fields
            .iter()
            .filter(|(name, _)| name.as_str() != "bias_loss");
        let mut out: Vec<String> = fields.map(|(name, set)| format!("{name} {set}")).collect();
        out.extend(self.package.iter().map(|package| format!("package {package}")));
        let choices = self.choices.iter().filter(|(name, _)| name.as_str() != "symbol");
        out.extend(choices.map(|(name, value)| format!("{name} {value}")));
        out
    }

    /// Where nothing fits: what has to be given up, so that parts of `catalog` do. One thing alone where that helps, else
    /// one together with the package: a capacitor in the package of a resistor has none of its values either.
    pub fn ways_out(&self, catalog: &Catalog) -> Vec<Way> {
        let alone = self.ways_alone(catalog, None);
        let Some(asked) = self.package.as_ref().filter(|_| alone.is_empty()) else {
            return alone;
        };
        let open = Requirement {
            package: None,
            ..self.clone()
        };
        let size = chip_size(asked);
        let steps = |of: usize| size.map_or(0, |at| at.abs_diff(of));
        let mut out = open.ways_alone(catalog, size);
        for way in &mut out {
            let mut rest = open.clone();
            rest.fields.remove(&way.what);
            rest.choices.remove(&way.what);
            let first = way.instead.first();
            let matches = select(catalog, &rest).matches;
            let such = matches
                .iter()
                .filter(|c| open.own(&way.what, c).as_ref() == first);
            // Stable: the cheapest of the nearest size.
            let nearest = such.min_by_key(|c| steps(c.size));
            way.also = nearest.map(|c| OtherPackage {
                asked: asked.clone(),
                instead: c.package.clone(),
            });
        }
        out.retain(|way| way.also.is_some());
        out
    }

    /// What `candidate` has for the field or choice `name`, as text.
    fn own(&self, name: &str, candidate: &Candidate) -> Option<String> {
        if self.choices.contains_key(name) {
            return candidate.choices.get(name).cloned();
        }
        let own = match name {
            "c_eff" => candidate.c_eff(self),
            _ => candidate.fields.get(name).cloned(),
        };
        own.map(|own| own.to_string())
    }

    /// What alone has to be given up. Among those as near, the ones of the size `near` go first, before a closer tolerance.
    fn ways_alone(&self, catalog: &Catalog, near: Option<usize>) -> Vec<Way> {
        let mut out = Vec::new();
        let mut give_up =
            |what: &str, asked: String, rest: Requirement, own: &dyn Fn(&Candidate) -> ([f64; 2], String)| {
                let matches = select(catalog, &rest).matches;
                let steps = |c: &Candidate| near.map_or(0, |at| at.abs_diff(c.size));
                let mut found: Vec<_> = matches.iter().map(|c| (own(c), steps(c))).collect();
                let mut made: BTreeMap<String, usize> = BTreeMap::new();
                for ((_, value), _) in &found {
                    *made.entry(value.clone()).or_default() += 1;
                }
                // Of the tolerances of one value the usual one goes first, which most parts have.
                let usual = |ends: f64, value: &String| match ends {
                    0.0 => usize::MAX,
                    _ => made.get(value).copied().unwrap_or(0),
                };
                // Stable: the cheapest first among those as near.
                found.sort_by(|((a, a_value), a_steps), ((b, b_value), b_steps)| {
                    let nearer = a[0].total_cmp(&b[0]).then(a_steps.cmp(b_steps));
                    let more = usual(b[1], b_value).cmp(&usual(a[1], a_value));
                    nearer.then(more).then(a[1].total_cmp(&b[1]))
                });
                let mut instead: Vec<String> = Vec::new();
                for ((_, value), _) in found {
                    if instead.len() < NAMED && !instead.contains(&value) {
                        instead.push(value);
                    }
                }
                if !instead.is_empty() {
                    out.push(Way {
                        what: what.to_owned(),
                        asked,
                        instead,
                        parts: matches.len(),
                        also: None,
                    });
                }
            };
        if let Some(package) = &self.package {
            let at = chip_size(package);
            let rest = Requirement {
                package: None,
                ..self.clone()
            };
            give_up("package", package.clone(), rest, &|c| {
                let steps = at.map_or(0.0, |at| at.abs_diff(c.size) as f64);
                ([steps, 0.0], c.package.clone())
            });
        }
        for (name, value) in &self.choices {
            let mut rest = self.clone();
            rest.choices.remove(name);
            give_up(name, value.clone(), rest, &|c| {
                ([0.0; 2], c.choices.get(name).cloned().unwrap_or_default())
            });
        }
        for (name, set) in &self.fields {
            if CONDITIONS.contains(&name.as_str()) {
                continue;
            }
            let mut rest = self.clone();
            rest.fields.remove(name);
            give_up(name, set.to_string(), rest, &|c| {
                let own = match name.as_str() {
                    "c_eff" => c.c_eff(self),
                    _ => c.fields.get(name).cloned(),
                };
                own.map_or(([f64::MAX; 2], "unknown".to_owned()), |own| {
                    (distance(&own, set), own.to_string())
                })
            });
        }
        out
    }
}

/// The place of the chip size that `package` names among the sizes.
fn chip_size(package: &str) -> Option<usize> {
    CHIP_SIZES.iter().position(|(size, _)| package.contains(size))
}
/// How far the middle of `own` lies outside of `asked`, and how far its ends do.
fn distance(own: &ValueSet, asked: &ValueSet) -> [f64; 2] {
    let ends = |set: &ValueSet| {
        let hull = set.hull()?;
        let lower = hull.lower().map_or(f64::NEG_INFINITY, |v| v.to_f64());
        Some((lower, hull.upper().map_or(f64::INFINITY, |v| v.to_f64())))
    };
    match (ends(own), ends(asked)) {
        (Some((lo, hi)), Some((min, max))) => {
            let middle = lo + (hi - lo) / 2.0;
            [
                (min - middle).max(middle - max).max(0.0),
                (min - lo).max(hi - max).max(0.0),
            ]
        }
        _ => [f64::MAX; 2],
    }
}
/// What of a part with the fields `own` is not within what the instance needs, in words. A field it has no data for
/// is not checked.
pub(crate) fn unmet(req: &Requirement, own: &BTreeMap<String, ValueSet>) -> Vec<String> {
    let mut out = Vec::new();
    for (name, required) in &req.fields {
        if CONDITIONS.contains(&name.as_str()) {
            continue;
        }
        let own = match name.as_str() {
            "c_eff" => own
                .get("bias_loss")
                .and_then(ValueSet::hull)
                .and_then(|loss| c_eff(own, &loss, req)),
            _ => own.get(name).cloned(),
        };
        if let Some(own) = own.filter(|own| !matches!(own.is_subset(required), Ok(true))) {
            out.push(format!("its {name} of {own} is not within {required}"));
        }
    }
    out
}

fn c_eff(own: &BTreeMap<String, ValueSet>, loss: &Limits, req: &Requirement) -> Option<ValueSet> {
    let value = own.get("value")?.hull()?;
    let v_rated = own.get("v_rated")?.hull()?;
    let v_bias = req.fields.get("v_bias")?.hull()?;
    let one = Limits::point(1i64);
    let factor = one.sub(&loss.mul(&v_bias.abs()).div(&v_rated));
    let c = value.mul(&factor.max(&Limits::point(0i64)));
    Some(ValueSet::quantity(Dim::CAPACITANCE, c))
}
/// Whether a field says anything: not `Any` and not the whole dimension.
fn stated(set: &ValueSet) -> bool {
    match set {
        ValueSet::Any => false,
        ValueSet::Quantity(q) => !q.hull().is_entire(),
        _ => true,
    }
}

/// A package value as the families write it: `Chip(I0402)`, `Sot23(5)`, `UsbC16`; a variant with named
/// fields by its name only (`Qfn`), since its lengths print as intervals.
pub fn package_key(value: &Value) -> Option<String> {
    let Value::Variant { variant, fields, .. } = value else {
        return None;
    };
    if variant.as_str() == "Unspecified" {
        return None;
    }
    if fields.is_empty() || !fields.keys().all(|k| k.bytes().all(|b| b.is_ascii_digit())) {
        return Some(variant.as_str().to_owned());
    }
    let args: Vec<String> = fields
        .values()
        .map(|v| match v {
            Value::Variant { variant, .. } => variant.as_str().to_owned(),
            other => other.to_string(),
        })
        .collect();
    Some(format!("{}({})", variant.as_str(), args.join(", ")))
}

/// How a candidate fares against a requirement.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Check {
    /// Required fields the candidate's value does not lie within.
    pub failed: Vec<String>,
    /// Required fields the candidate has no data for; they are not checked.
    pub unchecked: Vec<String>,
}

impl Check {
    pub fn satisfies(&self) -> bool {
        self.failed.is_empty()
    }
}

impl Candidate {
    /// Checks every required field: the candidate's set must lie within it. `c_eff` is derived from the
    /// candidate's value and DC bias loss at the requirement's `v_bias` (`value * (1 - bias_loss * v_bias
    /// / v_rated)`, the relation of `std::passive::Capacitor`).
    pub fn check(&self, req: &Requirement) -> Check {
        let mut check = Check::default();
        if req.package.as_ref().is_some_and(|p| *p != self.package) {
            check.failed.push("package".to_owned());
        }
        for (name, value) in &req.choices {
            if name == "package" {
                continue;
            }
            match self.choices.get(name) {
                Some(own) if own != value => check.failed.push(name.clone()),
                Some(_) => {}
                None => check.unchecked.push(name.clone()),
            }
        }
        for (name, required) in &req.fields {
            if CONDITIONS.contains(&name.as_str()) {
                continue;
            }
            let own = if name == "c_eff" {
                self.c_eff(req)
            } else {
                self.fields.get(name).cloned()
            };
            match own.map(|own| own.is_subset(required)) {
                Some(Ok(true)) => {}
                Some(_) => check.failed.push(name.clone()),
                None => check.unchecked.push(name.clone()),
            }
        }
        check
    }

    /// The effective capacitance at the requirement's DC bias, or `None` without the data for it.
    pub fn c_eff(&self, req: &Requirement) -> Option<ValueSet> {
        c_eff(&self.fields, &self.bias_loss?, req)
    }
}

/// The families a catalog searches.
#[derive(Clone, Debug)]
pub struct Catalog {
    pub families: Vec<Family>,
}

impl Catalog {
    /// The families that ship with ZapDesigner: Yageo RC and Uniroyal resistors, FOJAN FRL sense resistors, Murata GRM
    /// capacitors, and the Samsung CL and Fenghua capacitors JLCPCB keeps loaded.
    pub fn standard() -> Catalog {
        static SHIPPED: LazyLock<Vec<Family>> = LazyLock::new(Family::shipped);
        Catalog {
            families: SHIPPED.clone(),
        }
    }

    /// Adds a family, in the place of the one that has its name.
    pub fn put(&mut self, family: Family) {
        match self.families.iter_mut().find(|f| f.name() == family.name()) {
            Some(held) => *held = family,
            None => self.families.push(family),
        }
    }
}

/// The outcome of [`select`].
#[derive(Clone, Debug)]
pub struct Selection {
    /// Candidates that satisfy the requirement, cheapest first: widest tolerance, then smallest size, then
    /// value, the family's place in the catalog and part number.
    pub matches: Vec<Candidate>,
    /// How many candidates of the right kind, value and package were checked.
    pub considered: usize,
    /// Required fields no family has data for, so no candidate was checked against them.
    pub unchecked: BTreeSet<String>,
    /// For each failed field, how many candidates it ruled out: what makes the requirement narrow.
    pub ruled_out: BTreeMap<String, usize>,
}

/// The candidates of `catalog` that satisfy `req`.
pub fn select(catalog: &Catalog, req: &Requirement) -> Selection {
    let mut matches = Vec::new();
    let mut considered = 0;
    let mut unchecked = BTreeSet::new();
    let mut ruled_out: BTreeMap<String, usize> = BTreeMap::new();
    for (rank, family) in catalog.families.iter().enumerate() {
        for candidate in family.candidates(req) {
            considered += 1;
            let check = candidate.check(req);
            unchecked.extend(check.unchecked.iter().cloned());
            if check.satisfies() {
                matches.push((rank, candidate));
            } else {
                for name in check.failed {
                    *ruled_out.entry(name).or_default() += 1;
                }
            }
        }
    }
    // Between equal parts of two families the catalog's order decides: a new family does not displace the
    // part an older one was chosen for.
    matches.sort_by(|(ra, a), (rb, b)| {
        b.tolerance
            .cmp_value(&a.tolerance)
            .then(a.size.cmp(&b.size))
            .then(a.nominal.cmp_value(&b.nominal))
            .then(ra.cmp(rb))
            .then_with(|| a.part.mpn.cmp(&b.part.mpn))
    });
    Selection {
        matches: matches.into_iter().map(|(_, c)| c).collect(),
        considered,
        unchecked,
        ruled_out,
    }
}
