//! Purposes and affinities (`docs/04-fields.typ`, "Purpose and affinity"): what a part is for
//! (`for PullUp(sda)`) and where it belongs on the board
//! (`near(c.a, u1.vdd, max: 3mm)`), as plain data. Elaboration produces them; the electrical
//! rule checks read the purposes, layout (placement, routing, DRC, the board view) reads the affinities.

use crate::field::Prefer;
use zap_base::diag::Span;
use zap_base::num::Interval;

use crate::Path;

/// `for P(args)` on an instance: the instance is there to do `P` for its arguments.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Purpose {
    /// The instance (a part, or a block that does it with its insides).
    pub part: Path,
    /// The meaning by name (`PullUp`, `Decoupling`).
    pub meaning: String,
    /// One leaf net point per parameter of the meaning, in parameter order (`sda`, `u1.vdd`).
    pub args: Vec<Path>,
    /// The reference `P(args)` that states it.
    pub span: Span,
    /// The instance whose body states it.
    pub scope: Path,
}

impl Purpose {
    /// `PullUp(sda)` with argument paths relative to the root.
    pub fn text(&self) -> String {
        let args: Vec<String> = self.args.iter().map(ToString::to_string).collect();
        format!("{}({})", self.meaning, args.join(", "))
    }
}

/// One end of a distance: the pads that count, the nearest pair of the two ends is measured.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AffinityEnd {
    /// Every pad of every part at or below the instance.
    Part(Path),
    /// The pads of these pins.
    Pins(Vec<Path>),
}

impl AffinityEnd {
    /// Whether the end lies on the instance at `part` (or below it).
    pub fn touches(&self, part: &Path) -> bool {
        match self {
            AffinityEnd::Part(p) => p.starts_with(part) || part.starts_with(p),
            AffinityEnd::Pins(pins) => pins.iter().any(|p| p.starts_with(part)),
        }
    }
}

/// What an affinity measures.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AffinityKind {
    /// The distance between the nearest pads of the two ends (meters).
    Distance { a: AffinityEnd, b: AffinityEnd },
    /// The area of the closed polygon through the pads of the pins, in order (square meters).
    Loop { pins: Vec<Path> },
    /// The area of the convex hull of the courtyards at or below the instances (square meters).
    Hull { of: Vec<Path> },
}

/// A layout quantity with a hard bound and a preference, stated or implied by a purpose. Values are in SI units: meters
/// between the edges of the pads for a distance, square meters for a loop.
#[derive(Clone, Debug)]
pub struct Affinity {
    pub kind: AffinityKind,
    /// The hard bound; violated, it is an error of the design rule check. `None`: no bound.
    pub bound: Option<Interval>,
    /// How good a value inside the bound is; `None` is `prefer lower`.
    pub prefer: Option<Prefer>,
    /// The statement, or for an implied one that of the purpose.
    pub span: Span,
    /// The instance whose body states it (for an implied one: the purpose's scope).
    pub scope: Path,
    /// The purpose that implies it, an index into the elaboration's purposes.
    pub purpose: Option<usize>,
}

impl Affinity {
    /// Whether the affinity measures an area (`loop(..)`, `compact(..)`) rather than a distance.
    pub fn is_area(&self) -> bool {
        !matches!(self.kind, AffinityKind::Distance { .. })
    }

    /// Whether it keeps its ends apart (`apart(..)`): it prefers more, or only a lower bound limits it.
    pub fn keeps_apart(&self) -> bool {
        let least = self
            .bound
            .as_ref()
            .is_some_and(|b| b.lo() > 0.0 && !b.hi().is_finite());
        !self.is_area() && (least || matches!(self.prefer, Some(Prefer::Higher(_))))
    }

    /// What a violated bound says about `value`: `too far`, `too close`, or `too large` of an area.
    pub fn trouble(&self, value: f64) -> &'static str {
        if self.is_area() {
            "too large"
        } else if self.bound.as_ref().is_some_and(|b| value < b.lo()) {
            "too close"
        } else {
            "too far"
        }
    }

    /// Whether smaller values are better: `prefer lower` stated, or no preference (its default).
    pub fn prefers_lower(&self) -> bool {
        matches!(self.prefer, None | Some(Prefer::Lower(_)))
    }

    /// The paths it relates, for messages: the parts and pins of the ends, or the pins of the loop.
    pub fn subjects(&self) -> Vec<&Path> {
        match &self.kind {
            AffinityKind::Distance { a, b } => [a, b]
                .into_iter()
                .flat_map(|end| match end {
                    AffinityEnd::Part(p) => vec![p],
                    AffinityEnd::Pins(pins) => pins.iter().take(1).collect(),
                })
                .collect(),
            AffinityKind::Loop { pins } => pins.iter().collect(),
            AffinityKind::Hull { of } => of.iter().collect(),
        }
    }

    /// The affinity as written: `near(c1, u1.vdd)` or `loop(c1.a, u1.vdd, u1.gnd, c1.b)`.
    pub fn text(&self) -> String {
        match &self.kind {
            AffinityKind::Distance { .. } => {
                let s: Vec<String> = self.subjects().iter().map(ToString::to_string).collect();
                let name = if self.keeps_apart() { "apart" } else { "near" };
                format!("{name}({})", s.join(", "))
            }
            AffinityKind::Loop { pins } => {
                let s: Vec<String> = pins.iter().map(ToString::to_string).collect();
                format!("loop({})", s.join(", "))
            }
            AffinityKind::Hull { of } => {
                let s: Vec<String> = of.iter().map(ToString::to_string).collect();
                format!("compact({})", s.join(", "))
            }
        }
    }
}

impl Affinity {
    /// The hard bound does not admit `value` (SI units).
    pub fn violates(&self, value: f64) -> bool {
        self.bound.as_ref().is_some_and(|b| !b.contains(value))
    }

    /// How good `value` is, from 0 to 1: the preference (`prefer lower` when none is stated) scored within
    /// the hard bound (a distance or area is never negative); 0 when the bound is violated.
    pub fn score(&self, value: f64) -> f64 {
        if self.violates(value) || value.is_nan() {
            return 0.0;
        }
        let dim = if self.is_area() {
            zap_base::units::Dim::LENGTH.powi(2)
        } else {
            zap_base::units::Dim::LENGTH
        };
        let positive = Interval::at_least(0.0);
        let hard = self.bound.as_ref().map_or(positive, |b| b.intersect(&positive));
        let lower = Prefer::Lower(crate::field::Shape::Linear);
        let prefer = self.prefer.as_ref().unwrap_or(&lower);
        prefer
            .score(
                &crate::field::ValueSet::quantity(dim, Interval::point(value.max(0.0))),
                &crate::field::ValueSet::quantity(dim, hard),
            )
            .map_or(0.0, crate::field::Score::value)
    }
}

/// A score in words: `good` from 0.5, `fair` from 0.2, else `poor`.
pub fn quality(score: f64) -> &'static str {
    if score >= 0.5 {
        "good"
    } else if score >= 0.2 {
        "fair"
    } else {
        "poor"
    }
}

/// `PullUp` as words: `pull-up`; `Decoupling`: `decoupling`.
fn purpose_words(meaning: &str) -> String {
    match meaning {
        "PullUp" => "pull-up".to_owned(),
        "PullDown" => "pull-down".to_owned(),
        other => {
            let mut out = String::new();
            for (i, c) in other.chars().enumerate() {
                if c.is_uppercase() && i > 0 {
                    out.push(' ');
                }
                out.extend(c.to_lowercase());
            }
            out
        }
    }
}

/// What a purpose-marked part is for and how well it sits, for hover and the inspector:
/// `c3: decoupling of u1.vdd, 1.2 mm (good)`. `measured` is the value of the purpose's first affinity (SI)
/// with its score, when the part is placed; a violated bound reads `(too far)`.
pub fn purpose_label(purpose: &Purpose, affinity: Option<&Affinity>, measured: Option<(f64, f64)>) -> String {
    let args: Vec<String> = purpose.args.iter().map(ToString::to_string).collect();
    let mut text = format!(
        "{}: {} of {}",
        purpose.part,
        purpose_words(&purpose.meaning),
        args.join(", ")
    );
    if let (Some(a), Some((value, score))) = (affinity, measured) {
        let shown = if a.is_area() {
            format!("{} mm2", round3(value * 1e6))
        } else {
            format!("{} mm", round3(value * 1e3))
        };
        let word = if a.violates(value) {
            a.trouble(value)
        } else {
            quality(score)
        };
        text.push_str(&format!(", {shown} ({word})"));
    }
    text
}

/// `x` with at most three decimals, trailing zeros dropped.
fn round3(x: f64) -> String {
    let text = format!("{x:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}
