//! Part families (level 2 of `docs/05-parts.typ`): a manufacturer series as data, which combinations of
//! size, value, tolerance and rating exist and how the manufacturer numbers them. A family generates its
//! candidates for a [`Requirement`]; [`crate::parts::select`] keeps those that satisfy it.
//!
//! The data is a file ([`crate::parts::series`]), those that ship with ZapDesigner in `series/`. Each says where its numbers
//! come from. The DC bias loss of a capacitor is the typical spread of its dielectric ([`Dielectric::bias_loss`]), not the
//! manufacturer's curves.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::{Decimal, Limits};
use zap_base::units::Dim;
use zap_geom::board::fingerprint::Fingerprint;
use zap_model::field::ValueSet;

use crate::parts::eseries::{Series, mantissa_of, normalize};
use crate::parts::part::PartId;
use crate::parts::select::{Kind, Requirement};
use crate::parts::series::{self, Capacitors, Made, Resistors, SeriesData, SeriesError, ValueCode};

#[cfg(test)]
mod tests;

/// The chip sizes of `std::package::ChipSize`, smallest first: variant name and imperial code.
pub const CHIP_SIZES: [(&str, &str); 10] = [
    ("I01005", "01005"),
    ("I0201", "0201"),
    ("I0402", "0402"),
    ("I0603", "0603"),
    ("I0805", "0805"),
    ("I1206", "1206"),
    ("I1210", "1210"),
    ("I1812", "1812"),
    ("I2010", "2010"),
    ("I2512", "2512"),
];

/// A family of parts the catalog can generate candidates from.
#[derive(Clone, Debug)]
pub struct Family {
    data: Arc<SeriesData>,
    /// Whether it ships with ZapDesigner.
    ships: bool,
}

impl Family {
    /// A family from the text of its file.
    ///
    /// # Errors
    /// The text is no series.
    pub fn read(text: &str) -> Result<Family, SeriesError> {
        let data = Arc::new(series::read(text)?);
        Ok(Family { data, ships: false })
    }

    /// The families that ship with ZapDesigner, in the order that decides between equal parts.
    pub(crate) fn shipped() -> Vec<Family> {
        // A test reads every one, so none is left out here without a word.
        let read = series::SHIPPED
            .iter()
            .filter_map(|(_, text)| Family::read(text).ok());
        read.map(|family| Family {
            ships: true,
            ..family
        })
        .collect()
    }

    /// Adds the family's data. How it numbers its parts counts only where that can change without a release: pins of a
    /// project would go stale otherwise.
    pub(crate) fn fingerprint(&self, into: &mut Fingerprint) {
        let head = &self.data.head;
        into.debug(&(&head.manufacturer, &head.series));
        match &self.data.made {
            Made::Resistors(of) => into.debug(&(&of.sizes, &of.grades)),
            Made::Capacitors(of) => into.debug(&of.ratings),
        };
        if !self.ships {
            into.debug(&self.data);
        }
    }

    pub fn name(&self) -> String {
        format!("{} {}", self.data.head.manufacturer, self.data.head.series)
    }

    pub fn kind(&self) -> Kind {
        match self.data.made {
            Made::Resistors(_) => Kind::Resistor,
            Made::Capacitors(_) => Kind::Capacitor,
        }
    }

    /// Every part of the family whose nominal value lies in the requirement's `value` (all of them when it
    /// states none) and whose package is the required one; the other fields are left to
    /// [`Candidate::check`].
    pub fn candidates(&self, req: &Requirement) -> Vec<Candidate> {
        if req.kind != self.kind() {
            return Vec::new();
        }
        match &self.data.made {
            Made::Resistors(of) => self.resistors(of, req),
            Made::Capacitors(of) => self.capacitors(of, req),
        }
    }

    fn part(&self, mpn: String) -> PartId {
        PartId {
            manufacturer: self.data.head.manufacturer.clone(),
            mpn,
            datasheet: self.data.head.datasheet.clone(),
            source: self.data.source,
        }
    }

    fn resistors(&self, of: &Resistors, req: &Requirement) -> Vec<Candidate> {
        let mut out = Vec::new();
        let is_jumper = asks_for_zero(req);
        for (size, size_code) in of.sizes.iter().zip(&of.size_codes) {
            let Some(index) = size_index(&size.size) else {
                continue;
            };
            let package = format!("Chip({})", size.size);
            if !admits_package(req, &package) {
                continue;
            }
            let too_small = |value: &Decimal| size.min.is_some_and(|min| value.cmp_value(&min).is_lt());
            for (grade, figures) in of.grades.iter().zip(&of.figures) {
                let mut add = |value: Decimal| {
                    let code = match of.value_code {
                        ValueCode::Letter => Some(resistance_code(value)),
                        ValueCode::Figures => resistance_figures(value, *figures),
                        ValueCode::Thousandths => value.to_scaled_i128(3).map(|m| format!("{m:03}")),
                    };
                    let number = series::numbered(
                        &self.data.head.number,
                        &[
                            ("size", size_code),
                            ("grade", &grade.code),
                            ("value", code.as_deref().unwrap_or("????")),
                        ],
                    );
                    out.extend(resistor(size, grade, value).map(|(tolerance, fields)| Candidate {
                        part: self.part(number),
                        family: self.name(),
                        package: package.clone(),
                        nominal: value,
                        tolerance,
                        fields,
                        choices: BTreeMap::new(),
                        bias_loss: None,
                        size: index,
                    }));
                };
                if is_jumper && grade.jumper {
                    add(Decimal::ZERO);
                }
                for value in grade_values(grade) {
                    if !too_small(&value) && admits_nominal(req, value) {
                        add(value);
                    }
                }
            }
        }
        out
    }

    fn capacitors(&self, of: &Capacitors, req: &Requirement) -> Vec<Candidate> {
        let mut out = Vec::new();
        for (rating, codes) in of.ratings.iter().zip(&of.codes) {
            let Some(index) = size_index(&rating.size) else {
                continue;
            };
            let package = format!("ChipCap({})", rating.size);
            let dielectric = rating.dielectric.name();
            let is_other = req.choices.get("dielectric").is_some_and(|d| d != dielectric);
            if is_other || !admits_package(req, &package) {
                continue;
            }
            let (series, tolerance) = rating.dielectric.grade();
            let letter = if tolerance.cmp_value(&Decimal::new(5, 2)).is_le() {
                "J"
            } else {
                "K"
            };
            for value in series.values(rating.min, rating.max) {
                if !admits_nominal(req, value) {
                    continue;
                }
                let Some(value_set) = toleranced(Dim::CAPACITANCE, value, tolerance) else {
                    continue;
                };
                let code = capacitance_code(value);
                let number = series::numbered(
                    &self.data.head.number,
                    &[
                        ("size", &codes.size),
                        ("dielectric", &codes.dielectric),
                        ("voltage", &codes.voltage),
                        ("value", code.as_deref().unwrap_or("???")),
                        ("tolerance", letter),
                    ],
                );
                out.push(Candidate {
                    part: self.part(number),
                    family: self.name(),
                    package: package.clone(),
                    nominal: value,
                    tolerance,
                    fields: BTreeMap::from([
                        ("value".to_owned(), value_set),
                        (
                            "v_rated".to_owned(),
                            ValueSet::exact(Dim::VOLTAGE, rating.v_rated),
                        ),
                    ]),
                    choices: BTreeMap::from([("dielectric".to_owned(), dielectric.to_owned())]),
                    bias_loss: Some(rating.dielectric.bias_loss(index)),
                    size: index,
                });
            }
        }
        out
    }
}

/// The place of a size in [`CHIP_SIZES`].
pub(crate) fn size_index(size: &str) -> Option<usize> {
    CHIP_SIZES.iter().position(|(name, _)| *name == size)
}

/// One part a family generates, with its fields as sets.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub part: PartId,
    /// The family's name (`Yageo RC`).
    pub family: String,
    /// The package as written in Zap (`Chip(I0402)`).
    pub package: String,
    /// The nominal value (`10000` for 10 kΩ) and the tolerance as a ratio, for ranking and printing.
    pub nominal: Decimal,
    pub tolerance: Decimal,
    /// Quantity fields by their name in `std::passive` (`value`, `power_rated`, `v_rated`, `tcr`).
    pub fields: BTreeMap<String, ValueSet>,
    /// Discrete parameters (`dielectric` is `X7R`).
    pub choices: BTreeMap<String, String>,
    /// The fraction of the capacitance an MLCC loses at its rated voltage (DC bias), for `c_eff`.
    pub bias_loss: Option<Limits>,
    /// Index into [`CHIP_SIZES`], for ranking.
    pub size: usize,
}

/// The value set of a nominal with a symmetric tolerance (`10k`, `0.01`: `9.9k .. 10.1k`).
pub fn toleranced(dim: Dim, nominal: Decimal, tolerance: Decimal) -> Option<ValueSet> {
    let lo = nominal.checked_mul(Decimal::ONE.checked_sub(tolerance)?)?;
    let hi = nominal.checked_mul(Decimal::ONE.checked_add(tolerance)?)?;
    Some(ValueSet::exact_between(dim, lo, hi))
}

/// The value set `-x ..= x`.
fn plus_minus(dim: Dim, x: Decimal) -> Option<ValueSet> {
    Some(ValueSet::exact_between(dim, x.checked_neg()?, x))
}

/// Whether the requirement admits `nominal` as the value (no `value` stated admits every value).
fn admits_nominal(req: &Requirement, nominal: Decimal) -> bool {
    req.fields
        .get("value")
        .and_then(ValueSet::hull)
        .is_none_or(|hull| hull.contains(nominal))
}

fn admits_package(req: &Requirement, package: &str) -> bool {
    req.package.as_deref().is_none_or(|p| p == package)
}

/// Whether the requirement states a value of nothing but zero.
fn asks_for_zero(req: &Requirement) -> bool {
    let stated = req.fields.get("value").and_then(ValueSet::hull);
    stated.is_some_and(|hull| hull.point_value() == Some(Decimal::ZERO.into()))
}

// ---- resistors ---------------------------------------------------------------------------------------------

/// The ratings of one size.
#[derive(Clone, Debug)]
pub struct ResistorSize {
    /// The `std::package::ChipSize` variant (`I0402`).
    pub size: String,
    /// Rated power at 70 °C, in watts.
    pub power: Decimal,
    /// Maximum working voltage, in volts; `None` where the datasheet gives none.
    pub v_max: Option<Decimal>,
    /// The least value in this size, where that is above the least of the grades.
    pub min: Option<Decimal>,
    /// The least TCR (`±` ppm/K) of any grade in this size: a size whose datasheet gives a wider TCR than
    /// the grade's states it here (Yageo RC0201 at 1 %: ±200 ppm/K instead of ±100). Zero for none.
    pub min_tcr_ppm: Decimal,
}

/// One tolerance class of a series: its letter, tolerance, value series, TCR and value range.
#[derive(Clone, Debug)]
pub struct ResistorGrade {
    pub code: String,
    pub tolerance: Decimal,
    pub series: Vec<Series>,
    /// Temperature coefficient, `±` this in ppm/K.
    pub tcr_ppm: Decimal,
    pub min: Decimal,
    pub max: Decimal,
    /// Whether the series has its jumper of 0 Ω under this letter. No range of values takes one: it is made only for a
    /// value of 0 Ω.
    pub jumper: bool,
}

/// The tolerance and the fields of one resistor.
fn resistor(
    size: &ResistorSize,
    grade: &ResistorGrade,
    value: Decimal,
) -> Option<(Decimal, BTreeMap<String, ValueSet>)> {
    let tcr_ppm = if size.min_tcr_ppm.cmp_value(&grade.tcr_ppm).is_gt() {
        size.min_tcr_ppm
    } else {
        grade.tcr_ppm
    };
    let tcr = tcr_ppm.checked_shift(-6)?;
    let mut fields = BTreeMap::from([
        (
            "value".to_owned(),
            toleranced(Dim::RESISTANCE, value, grade.tolerance)?,
        ),
        ("power_rated".to_owned(), ValueSet::exact(Dim::POWER, size.power)),
        (
            "tcr".to_owned(),
            plus_minus(Dim::NONE.div(Dim::TEMPERATURE), tcr)?,
        ),
    ]);
    if let Some(v_max) = size.v_max {
        fields.insert("v_rated".to_owned(), ValueSet::exact(Dim::VOLTAGE, v_max));
    }
    Some((grade.tolerance, fields))
}

/// The values of a grade: the union of its series over its range, ascending, without repeats.
fn grade_values(grade: &ResistorGrade) -> Vec<Decimal> {
    let mut values: Vec<Decimal> = grade
        .series
        .iter()
        .flat_map(|s| s.values(grade.min, grade.max))
        .collect();
    values.sort_by(Decimal::cmp_value);
    values.dedup_by(|a, b| a.cmp_value(b).is_eq());
    values
}

/// A resistance as resistor part numbers write it: the unit letter as decimal point (`4K7`, `49R9`,
/// `100R`, `1M`).
pub fn resistance_code(value: Decimal) -> String {
    let (letter, shift) = if value.cmp_value(&Decimal::new(1_000_000, 0)).is_ge() {
        ('M', -6)
    } else if value.cmp_value(&Decimal::new(1000, 0)).is_ge() {
        ('K', -3)
    } else {
        ('R', 0)
    };
    let scaled = value.checked_shift(shift).map_or(value, normalize);
    let text = scaled.to_string();
    match text.split_once('.') {
        Some((int, frac)) => format!("{int}{letter}{frac}"),
        None => format!("{text}{letter}"),
    }
}

/// A resistance as Uniroyal writes it: `digits` significant figures (3 at ≤ 1 %; 2 after a leading `0` at 5 %)
/// and the power of ten as a digit, or `J`, `K`, `L` for 10⁻¹ to 10⁻³ (`2200` is 220 Ω, `0472` is 4.7 kΩ,
/// `102J` is 10.2 Ω). `None` for a value with more significant figures.
pub fn resistance_figures(value: Decimal, digits: u32) -> Option<String> {
    let value = normalize(value);
    let (mut m, mut exp) = (value.mantissa(), -i64::from(value.scale()));
    if m == 0 {
        return Some("0000".to_owned());
    }
    if m < 0 {
        return None;
    }
    while m % 10 == 0 {
        m /= 10;
        exp += 1;
    }
    let len = u32::try_from(m.to_string().len()).ok()?;
    let pad = digits.checked_sub(len)?;
    m *= 10i128.pow(pad);
    exp -= i64::from(pad);
    let multiplier = match exp {
        0..=9 => char::from_digit(u32::try_from(exp).ok()?, 10)?,
        -1 => 'J',
        -2 => 'K',
        -3 => 'L',
        _ => return None,
    };
    let lead = if digits == 2 { "0" } else { "" };
    Some(format!("{lead}{m:0width$}{multiplier}", width = digits as usize))
}

// ---- multilayer ceramic capacitors -------------------------------------------------------------------------

/// A ceramic dielectric class as `std::passive::Dielectric` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dielectric {
    C0G,
    X7R,
    X5R,
}

impl Dielectric {
    pub fn name(self) -> &'static str {
        match self {
            Dielectric::C0G => "C0G",
            Dielectric::X7R => "X7R",
            Dielectric::X5R => "X5R",
        }
    }

    /// Values and tolerance the family makes in this dielectric: C0G in E24 at 5 %, class 2 in E12 at
    /// 10 %.
    fn grade(self) -> (Series, Decimal) {
        match self {
            Dielectric::C0G => (Series::E24, Decimal::new(5, 2)),
            Dielectric::X7R | Dielectric::X5R => (Series::E12, Decimal::new(10, 2)),
        }
    }

    /// The fraction of the capacitance lost at the rated DC voltage, by size (index into
    /// [`CHIP_SIZES`]). C0G does not lose capacitance with bias; class 2 loses more in smaller cases and
    /// X5R more than X7R. Typical spreads across a size's values; a part's own curve (from the
    /// manufacturer's simulator) is what selection with real data uses.
    pub fn bias_loss(self, size: usize) -> Limits {
        let (lo, hi) = match (self, size) {
            (Dielectric::C0G, _) => (0, 1),
            (Dielectric::X7R, 0..=2) => (50, 80),
            (Dielectric::X7R, 3) => (40, 70),
            (Dielectric::X7R, 4) => (30, 60),
            (Dielectric::X7R, _) => (20, 50),
            (Dielectric::X5R, 0..=2) => (60, 85),
            (Dielectric::X5R, 3) => (50, 80),
            (Dielectric::X5R, 4) => (40, 70),
            (Dielectric::X5R, _) => (30, 60),
        };
        Limits::new(Decimal::new(lo, 2), Decimal::new(hi, 2))
    }
}

/// The values a family makes at one size, dielectric and rated voltage.
#[derive(Clone, Debug)]
pub struct MlccRating {
    pub size: String,
    pub dielectric: Dielectric,
    /// Rated voltage in volts.
    pub v_rated: Decimal,
    /// Smallest and largest capacitance, in farads.
    pub min: Decimal,
    pub max: Decimal,
}

/// A capacitance in picofarads as three characters: two digits and the number of zeros (`104` is
/// 100 nF), or `R` as decimal point below 10 pF (`4R7`). `None` for values with more than two digits.
pub fn capacitance_code(farads: Decimal) -> Option<String> {
    let pf = normalize(farads.checked_shift(12)?);
    if pf.cmp_value(&Decimal::new(10, 0)).is_lt() {
        let text = format!("{pf}");
        return Some(match text.split_once('.') {
            Some((int, frac)) => format!("{int}R{frac}"),
            None => format!("{text}R0"),
        });
    }
    let m = mantissa_of(pf)?;
    if m % 10 != 0 {
        return None;
    }
    let digits = pf.to_scaled_i128(0)?.to_string();
    let zeros = digits.len().checked_sub(2)?;
    Some(format!("{}{zeros}", &digits[..2]))
}
