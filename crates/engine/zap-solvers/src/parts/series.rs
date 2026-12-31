//! A manufacturer series as a file (`series/*.toml`): what [`crate::parts::family`] generates its candidates from. The series
//! that ship with ZapDesigner are such files too, so a new one needs no release.

use std::collections::BTreeMap;

use serde::Deserialize;
use zap_base::num::Decimal;

use crate::parts::eseries::Series;
use crate::parts::family::{CHIP_SIZES, Dielectric, MlccRating, ResistorGrade, ResistorSize, size_index};
use crate::parts::part::Source;

#[cfg(test)]
mod tests;

/// The form of the files that this reads.
const FORMAT: u32 = 1;

/// The series that ship with ZapDesigner, in the order that decides between equal parts.
pub const SHIPPED: [(&str, &str); 6] = [
    ("yageo-rc.toml", include_str!("../../series/yageo-rc.toml")),
    ("uniroyal.toml", include_str!("../../series/uniroyal.toml")),
    ("fojan-frl.toml", include_str!("../../series/fojan-frl.toml")),
    ("murata-grm.toml", include_str!("../../series/murata-grm.toml")),
    ("samsung-cl.toml", include_str!("../../series/samsung-cl.toml")),
    ("fenghua.toml", include_str!("../../series/fenghua.toml")),
];

/// Why a file is no series.
#[inception::error]
pub enum SeriesError {
    #[code("series.unreadable")]
    #[description("The file does not have the form of a series.")]
    Unreadable { reason: String },
    #[code("series.value")]
    #[description("A value of the series is not one that a part can have.")]
    Value { what: String, given: String },
}

impl SeriesError {
    /// The error for a person: which value or line it is, which the description leaves out.
    pub fn told(&self) -> String {
        match self.kind() {
            SeriesErrorKind::Unreadable { reason } => reason.trim().to_owned(),
            SeriesErrorKind::Value { what, given } => format!("`{given}` is no {what}"),
        }
    }
}

/// How a part number writes a resistance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueCode {
    /// The unit letter as decimal point: `4K7`.
    Letter,
    /// Significant figures and the power of ten: `4701`.
    Figures,
    /// Thousandths of an ohm: `270`.
    Thousandths,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SizeText {
    size: String,
    code: Option<String>,
    power: String,
    v_max: Option<String>,
    min: Option<String>,
    min_tcr_ppm: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GradeText {
    code: String,
    figures: Option<u32>,
    tolerance: String,
    series: Vec<String>,
    tcr_ppm: String,
    min: String,
    max: String,
    #[serde(default)]
    jumper: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RatingText {
    size: String,
    dielectric: String,
    v_rated: String,
    min: String,
    max: String,
}

/// What every series states, whatever it makes.
#[derive(Clone, Debug, Deserialize)]
pub struct Head {
    format: u32,
    pub manufacturer: String,
    pub series: String,
    pub datasheet: String,
    source: String,
    /// The part number with `{size}`, `{grade}`, `{value}`, `{dielectric}`, `{voltage}` and `{tolerance}`.
    pub number: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Text {
    Resistor {
        #[serde(flatten)]
        head: Head,
        value_code: ValueCode,
        size: Vec<SizeText>,
        grade: Vec<GradeText>,
    },
    Mlcc {
        #[serde(flatten)]
        head: Head,
        rating: Vec<RatingText>,
        #[serde(default)]
        size_codes: BTreeMap<String, String>,
        dielectric_codes: BTreeMap<String, String>,
        voltage_codes: BTreeMap<String, String>,
    },
}

/// What a resistor series makes. The codes of the part number stand beside the ratings, in the same order: the ratings
/// alone are what pinned parts were chosen from ([`crate::parts::Family::fingerprint`]).
#[derive(Clone, Debug)]
pub struct Resistors {
    pub value_code: ValueCode,
    pub sizes: Vec<ResistorSize>,
    pub size_codes: Vec<String>,
    pub grades: Vec<ResistorGrade>,
    /// Significant figures of [`ValueCode::Figures`], by grade.
    pub figures: Vec<u32>,
}

/// What the part number has for a rating.
#[derive(Clone, Debug)]
pub struct RatingCodes {
    pub size: String,
    pub dielectric: String,
    pub voltage: String,
}

/// What a capacitor series makes.
#[derive(Clone, Debug)]
pub struct Capacitors {
    pub ratings: Vec<MlccRating>,
    pub codes: Vec<RatingCodes>,
}

/// A series as its file has it.
#[derive(Clone, Debug)]
pub enum Made {
    Resistors(Resistors),
    Capacitors(Capacitors),
}

#[derive(Clone, Debug)]
pub struct SeriesData {
    pub head: Head,
    pub source: Source,
    pub made: Made,
}

/// A part number: `scheme` with what stands for each name in braces.
pub(crate) fn numbered(scheme: &str, codes: &[(&str, &str)]) -> String {
    let put = |text: String, (name, code): &(&str, &str)| text.replace(&format!("{{{name}}}"), code);
    codes.iter().fold(scheme.to_owned(), put)
}

fn wrong(what: &str, given: &str) -> SeriesError {
    SeriesError::value(what.to_owned(), given.to_owned())
}

/// A number with at most one SI prefix behind it, in the base unit: `62.5m`, `10M`, `4.7µ`.
fn number(what: &str, text: &str) -> Result<Decimal, SeriesError> {
    let prefixes = [
        ('p', -12),
        ('n', -9),
        ('µ', -6),
        ('u', -6),
        ('m', -3),
        ('k', 3),
        ('M', 6),
    ];
    let found = prefixes
        .iter()
        .find_map(|(letter, shift)| Some((text.strip_suffix(*letter)?, *shift)));
    let (digits, shift) = found.unwrap_or((text, 0));
    let value = Decimal::parse(digits).ok().and_then(|v| v.checked_shift(shift));
    value.ok_or_else(|| wrong(what, text))
}

fn optional(what: &str, text: Option<&String>) -> Result<Option<Decimal>, SeriesError> {
    text.map(|text| number(what, text)).transpose()
}

/// The code of a size where the series has none of its own.
fn known_size(size: &str) -> Result<&'static str, SeriesError> {
    let known = size_index(size).and_then(|i| CHIP_SIZES.get(i));
    known.map(|(_, code)| *code).ok_or_else(|| wrong("size", size))
}

fn range(min: &str, max: &str) -> Result<(Decimal, Decimal), SeriesError> {
    let (least, most) = (number("min", min)?, number("max", max)?);
    if least.cmp_value(&most).is_gt() {
        return Err(wrong("max", max));
    }
    Ok((least, most))
}

fn size(text: &SizeText) -> Result<ResistorSize, SeriesError> {
    known_size(&text.size)?;
    Ok(ResistorSize {
        size: text.size.clone(),
        power: number("power", &text.power)?,
        v_max: optional("v_max", text.v_max.as_ref())?,
        min: optional("min", text.min.as_ref())?,
        min_tcr_ppm: optional("min_tcr_ppm", text.min_tcr_ppm.as_ref())?.unwrap_or(Decimal::ZERO),
    })
}

fn grade(text: &GradeText) -> Result<ResistorGrade, SeriesError> {
    let (min, max) = range(&text.min, &text.max)?;
    let series = text.series.iter().map(|name| {
        let known = Series::ALL.into_iter().find(|s| format!("{s:?}") == *name);
        known.ok_or_else(|| wrong("series", name))
    });
    Ok(ResistorGrade {
        code: text.code.clone(),
        tolerance: number("tolerance", &text.tolerance)?,
        series: series.collect::<Result<_, _>>()?,
        tcr_ppm: number("tcr_ppm", &text.tcr_ppm)?,
        min,
        max,
        jumper: text.jumper,
    })
}

/// A series from the text of its file.
///
/// # Errors
/// The text has another form, or a value in it is none.
pub fn read(text: &str) -> Result<SeriesData, SeriesError> {
    let text: Text = toml::from_str(text).map_err(|e| SeriesError::unreadable(e.to_string()))?;
    let (head, made) = match text {
        Text::Resistor {
            head,
            value_code,
            size: sizes,
            grade: grades,
        } => {
            let codes = sizes.iter().map(|s| {
                let own = known_size(&s.size)?;
                Ok(s.code.clone().unwrap_or_else(|| own.to_owned()))
            });
            let made = Made::Resistors(Resistors {
                value_code,
                size_codes: codes.collect::<Result<_, SeriesError>>()?,
                sizes: sizes.iter().map(size).collect::<Result<_, _>>()?,
                figures: grades.iter().map(|g| g.figures.unwrap_or(3)).collect(),
                grades: grades.iter().map(grade).collect::<Result<_, _>>()?,
            });
            (head, made)
        }
        Text::Mlcc {
            head,
            rating,
            size_codes,
            dielectric_codes,
            voltage_codes,
        } => {
            // A code that is missing would show as a part number that nobody sells.
            let code = |of: &BTreeMap<String, String>, what: &str, key: &str| {
                of.get(key).cloned().ok_or_else(|| wrong(what, key))
            };
            let codes = rating.iter().map(|r| {
                let own = known_size(&r.size)?;
                Ok(RatingCodes {
                    size: size_codes.get(&r.size).map_or(own, String::as_str).to_owned(),
                    dielectric: code(&dielectric_codes, "dielectric_codes", &r.dielectric)?,
                    voltage: code(&voltage_codes, "voltage_codes", &r.v_rated)?,
                })
            });
            let codes = codes.collect::<Result<_, SeriesError>>()?;
            let ratings = rating.iter().map(|r| {
                let known = [Dielectric::C0G, Dielectric::X7R, Dielectric::X5R];
                let dielectric = known.into_iter().find(|d| d.name() == r.dielectric);
                let (min, max) = range(&r.min, &r.max)?;
                Ok(MlccRating {
                    size: r.size.clone(),
                    dielectric: dielectric.ok_or_else(|| wrong("dielectric", &r.dielectric))?,
                    v_rated: number("v_rated", &r.v_rated)?,
                    min,
                    max,
                })
            });
            let ratings = ratings.collect::<Result<_, SeriesError>>()?;
            (head, Made::Capacitors(Capacitors { ratings, codes }))
        }
    };
    if !head.number.contains("{value}") {
        return Err(wrong("number", &head.number));
    }
    if head.format != FORMAT {
        return Err(wrong("format", &head.format.to_string()));
    }
    let source = match head.source.as_str() {
        "datasheet" => Source::Datasheet,
        "unverified" => Source::Unverified,
        other => return Err(wrong("source", other)),
    };
    Ok(SeriesData { head, source, made })
}
