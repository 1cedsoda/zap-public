//! How an element is painted, and lengths.

use roxmltree::Node;
use zap_base::num::math;
use zap_geom::drawing::{Cap, FillRule, Join, MAX_COORDINATE, Pen};

use super::super::Notes;
use super::css::{Sheet, declarations};
use super::{INCH, PIXEL};

/// What percentages refer to, in user units.
#[derive(Clone, Copy, Debug)]
pub(super) struct Viewport {
    pub width: f64,
    pub height: f64,
}

impl Viewport {
    fn diagonal(&self) -> f64 {
        math::hypot(self.width, self.height) / core::f64::consts::SQRT_2
    }

    pub fn across(&self, node: &Node<'_, '_>, name: &str) -> Option<f64> {
        Some(Length::parse(node.attribute(name)?)?.pixels(self.width))
    }

    pub fn down(&self, node: &Node<'_, '_>, name: &str) -> Option<f64> {
        Some(Length::parse(node.attribute(name)?)?.pixels(self.height))
    }

    pub fn radius(&self, node: &Node<'_, '_>, name: &str) -> Option<f64> {
        Some(Length::parse(node.attribute(name)?)?.pixels(self.diagonal()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Length {
    /// A number and the nanometres of its unit.
    Absolute(f64, f64),
    Percent(f64),
}

impl Length {
    pub fn parse(text: &str) -> Option<Length> {
        let text = text.trim();
        // `e` is an exponent only before a digit or a sign: `1em`.
        let bytes = text.as_bytes();
        let is_number = |(i, b): (usize, &u8)| match b {
            b'0'..=b'9' | b'.' | b'+' | b'-' => true,
            b'e' | b'E' => bytes
                .get(i + 1)
                .is_some_and(|n| n.is_ascii_digit() || matches!(n, b'+' | b'-')),
            _ => false,
        };
        let end = bytes.iter().enumerate().take_while(|b| is_number(*b)).count();
        let number: f64 = text[..end].parse().ok()?;
        if !number.is_finite() || number.abs() > MAX_COORDINATE {
            return None;
        }
        let unit = match text[end..].trim().to_ascii_lowercase().as_str() {
            "" | "px" => PIXEL,
            "%" => return Some(Length::Percent(number)),
            "mm" => 1e6,
            "cm" => 1e7,
            "q" => 250_000.0,
            "in" => INCH,
            "pt" => INCH / 72.0,
            "pc" => INCH / 6.0,
            // The size of a font nobody states.
            "em" | "rem" => 16.0 * PIXEL,
            "ex" => 8.0 * PIXEL,
            _ => return None,
        };
        Some(Length::Absolute(number, unit))
    }

    /// Of a percentage nothing.
    pub fn nanometres(self) -> f64 {
        match self {
            Length::Absolute(number, unit) => number * unit,
            Length::Percent(_) => 0.0,
        }
    }

    pub fn pixels(self, whole: f64) -> f64 {
        match self {
            // Not through nanometres: a number without a unit stays what it is.
            Length::Absolute(number, unit) if unit.total_cmp(&PIXEL).is_eq() => number,
            Length::Absolute(number, unit) => number * (unit / PIXEL),
            Length::Percent(part) => part / 100.0 * whole,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Style {
    filled: bool,
    rule: FillRule,
    /// Filled or drawn with an opacity above 0.
    fill_seen: bool,
    stroked: bool,
    stroke_seen: bool,
    width: f64,
    cap: Cap,
    join: Join,
    miter: f64,
    pub dashed: bool,
    pub visible: bool,
    /// Not `display: none`; of the element itself, not inherited.
    pub displayed: bool,
    /// `clip-path` and `mask` of the element itself.
    refers: Vec<String>,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            filled: true,
            rule: FillRule::NonZero,
            fill_seen: true,
            stroked: false,
            stroke_seen: true,
            width: 1.0,
            cap: Cap::Butt,
            join: Join::Miter(4.0),
            miter: 4.0,
            dashed: false,
            visible: true,
            displayed: true,
            refers: Vec::new(),
        }
    }
}

/// The properties that are attributes as well.
const ATTRIBUTES: [&str; 16] = [
    "fill",
    "fill-rule",
    "fill-opacity",
    "stroke",
    "stroke-opacity",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-dasharray",
    "visibility",
    "display",
    "opacity",
    "clip-path",
    "mask",
    "color",
];

impl Style {
    /// The style of an element inside of one with this style.
    pub fn under(&self, node: &Node<'_, '_>, sheet: &Sheet, notes: &mut Notes) -> Style {
        let mut style = Style {
            displayed: true,
            refers: Vec::new(),
            ..self.clone()
        };
        for name in ATTRIBUTES {
            if let Some(value) = node.attribute(name) {
                style.set(self, name, value);
            }
        }
        for (name, value) in sheet.declarations(node) {
            style.set(self, name, value);
        }
        if let Some(own) = node.attribute("style") {
            for (name, value) in declarations(own) {
                style.set(self, &name, &value);
                if name == "transform" {
                    notes.add("transforms in a style are not applied");
                }
            }
        }
        style
    }

    fn set(&mut self, around: &Style, name: &str, value: &str) {
        let value = value.trim();
        let paints = !matches!(value, "none" | "transparent");
        let inherits = value == "inherit";
        let seen = || {
            let number = value.trim_end_matches('%').trim().parse::<f64>();
            number.map_or(true, |n| n > 0.0)
        };
        match name {
            "fill" => self.filled = if inherits { around.filled } else { paints },
            "stroke" => self.stroked = if inherits { around.stroked } else { paints },
            "fill-opacity" => self.fill_seen = seen(),
            "stroke-opacity" => self.stroke_seen = seen(),
            "opacity" => {
                if !seen() {
                    self.visible = false;
                }
            }
            "fill-rule" => match value {
                "evenodd" => self.rule = FillRule::EvenOdd,
                "nonzero" => self.rule = FillRule::NonZero,
                _ => {}
            },
            "stroke-width" => {
                // A percentage of a width is rare enough to be taken for nothing.
                if let Some(width) = Length::parse(value) {
                    self.width = width.pixels(0.0);
                }
            }
            "stroke-linecap" => match value {
                "butt" => self.cap = Cap::Butt,
                "round" => self.cap = Cap::Round,
                "square" => self.cap = Cap::Square,
                _ => {}
            },
            "stroke-linejoin" => match value {
                "round" => self.join = Join::Round,
                "bevel" => self.join = Join::Bevel,
                "miter" | "miter-clip" | "arcs" => self.join = Join::Miter(self.miter),
                _ => {}
            },
            "stroke-miterlimit" => {
                if let Some(limit) = value.parse::<f64>().ok().filter(|l| *l >= 1.0) {
                    self.miter = limit;
                }
            }
            "stroke-dasharray" => self.dashed = paints && value != "0",
            "visibility" => match value {
                "visible" => self.visible = true,
                "hidden" | "collapse" => self.visible = false,
                _ => {}
            },
            "display" => self.displayed = value != "none",
            "clip-path" | "mask" if paints => self.refers.push(name.to_owned()),
            _ => {}
        }
    }

    pub fn uses(&self, property: &str) -> bool {
        self.refers.iter().any(|r| r == property)
    }

    pub fn fill(&self) -> Option<FillRule> {
        (self.filled && self.fill_seen).then_some(self.rule)
    }

    pub fn pen(&self, factor: f64) -> Option<Pen> {
        let width = self.width * factor;
        let join = match self.join {
            Join::Miter(_) => Join::Miter(self.miter),
            join => join,
        };
        (self.stroked && self.stroke_seen && width > 0.0).then_some(Pen {
            width,
            cap: self.cap,
            join,
        })
    }
}
