//! The grid and snap settings of a 2D view as data: what `zap.toml` states for a project, what one person
//! chose in their window, and what applies in the end. The manifest reader, the protocol, the editor client
//! and its UI share these types.

use crate::num::Nm;

/// The unit a view shows lengths in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum LengthUnit {
    #[default]
    Mm,
    /// A thousandth of an inch.
    Mil,
    Inch,
}

impl LengthUnit {
    pub const ALL: [LengthUnit; 3] = [LengthUnit::Mm, LengthUnit::Mil, LengthUnit::Inch];

    /// As written in `zap.toml` and shown on the rulers.
    pub fn name(self) -> &'static str {
        match self {
            LengthUnit::Mm => "mm",
            LengthUnit::Mil => "mil",
            LengthUnit::Inch => "inch",
        }
    }

    pub fn from_name(name: &str) -> Option<LengthUnit> {
        LengthUnit::ALL.into_iter().find(|u| u.name() == name)
    }

    pub fn nm(self) -> i64 {
        match self {
            LengthUnit::Mm => 1_000_000,
            LengthUnit::Mil => 25_400,
            LengthUnit::Inch => 25_400_000,
        }
    }

    /// The next one, back to the first after the last.
    pub fn next(self) -> LengthUnit {
        match self {
            LengthUnit::Mm => LengthUnit::Mil,
            LengthUnit::Mil => LengthUnit::Inch,
            LengthUnit::Inch => LengthUnit::Mm,
        }
    }

    /// `length` in this unit without the unit's name, with at most four decimals (`2.54`, `-0.05`).
    pub fn format(self, length: Nm) -> String {
        const SCALE: u128 = 10_000;
        let unit = u128::from(self.nm().unsigned_abs());
        let scaled = (u128::from(length.0.unsigned_abs()) * SCALE + unit / 2) / unit;
        let (whole, part) = (scaled / SCALE, scaled % SCALE);
        let sign = if length.0 < 0 && scaled > 0 { "-" } else { "" };
        if part == 0 {
            return format!("{sign}{whole}");
        }
        let digits = format!("{part:04}");
        format!("{sign}{whole}.{}", digits.trim_end_matches('0'))
    }
}

/// How the grid is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum GridStyle {
    #[default]
    Dots,
    Lines,
}

impl GridStyle {
    pub fn name(self) -> &'static str {
        match self {
            GridStyle::Dots => "dots",
            GridStyle::Lines => "lines",
        }
    }

    pub fn from_name(name: &str) -> Option<GridStyle> {
        [GridStyle::Dots, GridStyle::Lines]
            .into_iter()
            .find(|s| s.name() == name)
    }
}

/// What someone stated about the grid of a view; the rest comes from further down (window, project, built in).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GridChoice {
    /// The grid's finest step.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub step: Option<Nm>,
    /// What pointer positions are rounded to.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub snap: Option<Nm>,
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub style: Option<GridStyle>,
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub visible: Option<bool>,
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub unit: Option<LengthUnit>,
}

impl GridChoice {
    /// This choice, with `below` where it states nothing.
    pub fn over(self, below: GridChoice) -> GridChoice {
        GridChoice {
            step: self.step.or(below.step),
            snap: self.snap.or(below.snap),
            style: self.style.or(below.style),
            visible: self.visible.or(below.visible),
            unit: self.unit.or(below.unit),
        }
    }
}

/// A choice per kind of view; every schematic sheet has the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ViewGrids {
    #[cfg_attr(feature = "serde", serde(default))]
    pub schematic: GridChoice,
    #[cfg_attr(feature = "serde", serde(default))]
    pub board: GridChoice,
}

impl ViewGrids {
    pub fn is_empty(&self) -> bool {
        *self == ViewGrids::default()
    }
}

/// The raster symbols and wire corners lie on, 1.27 mm (half a square of a sheet): the schematic's snap step
/// is a multiple of it.
pub const SHEET_RASTER: Nm = Nm(1_270_000);

/// The largest step a grid or a snap may have.
pub const MAX_STEP: Nm = Nm(1_000_000_000);

/// Reads a positive length with its unit: `2.54mm`, `50 mil`, `0.1in`, `25um`; rounded to a nanometer. `None`
/// for anything else, and beyond [`MAX_STEP`].
pub fn parse_step(text: &str) -> Option<Nm> {
    let text = text.trim();
    let split = text.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let (number, unit) = text.split_at(split);
    let unit = match unit.trim() {
        "mm" => 1_000_000,
        "um" | "µm" | "μm" => 1_000,
        "mil" => 25_400,
        "in" | "inch" => 25_400_000,
        _ => return None,
    };
    let (whole, part) = number.split_once('.').unwrap_or((number, ""));
    if whole.is_empty() && part.is_empty() || part.contains('.') || whole.len() > 12 || part.len() > 12 {
        return None;
    }
    let digits: i128 = format!("{whole}{part}").parse().ok()?;
    let scale = 10_i128.checked_pow(u32::try_from(part.len()).ok()?)?;
    let nm = i64::try_from((digits * unit + scale / 2) / scale).ok()?;
    (0 < nm && nm <= MAX_STEP.0).then_some(Nm(nm))
}

/// `value` on the nearest multiple of `step`; halfway goes up. `step` not positive: as it is.
pub fn snap(value: Nm, step: Nm) -> Nm {
    if step.0 <= 0 {
        return value;
    }
    let below = value.0.div_euclid(step.0).saturating_mul(step.0);
    // `rem * 2 >= step`, without the overflow.
    if value.0.rem_euclid(step.0) >= step.0 - step.0 / 2 {
        Nm(below.saturating_add(step.0))
    } else {
        Nm(below)
    }
}

#[cfg(test)]
mod tests;
