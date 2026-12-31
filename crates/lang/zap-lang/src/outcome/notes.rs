//! What elaboration records besides the design: notes, tasks, waivers and purposes.

use zap_base::diag::{Diagnostic, Span, Value};
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2};
use zap_base::world::Date;
use zap_geom::board::Placements;
use zap_geom::board::zones::placed_shape;
use zap_geom::poly::{Location, Shape};
use zap_model::{Path, ZoneShape};

/// `note("text", at: x)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub path: Path,
    pub text: String,
    pub span: Span,
}

/// `todo("text", at: x, who: .., due: ..)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    pub path: Path,
    pub assignee: String,
    pub due: Option<Date>,
    pub text: String,
    pub span: Span,
}

/// `waive("code", at: x, because: "reason", until: ..)`, with what it suppressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiver {
    pub code: String,
    /// The path the waiver covers: findings at or below it, or naming it.
    pub path: Path,
    pub reason: String,
    pub until: Option<Date>,
    pub span: Span,
    /// Past `until` relative to the world's date: it suppresses nothing and is reported `waive.expired`.
    pub expired: bool,
    /// The narrower ground it covers, if any.
    pub limit: Option<WaiverLimit>,
    /// The findings it suppressed.
    pub suppressed: Vec<Diagnostic>,
}

/// `within:` and `min:` of a waiver: it covers only findings that measured something on the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaiverLimit {
    /// The instance whose frame the area is in.
    pub instance: Path,
    /// The place of the finding lies in this area.
    pub within: Option<ZoneShape>,
    /// What was measured is at least this.
    pub min: Option<Nm>,
}

impl WaiverLimit {
    /// Whether a finding is on this ground, by its arguments: `x`, `y`, `width` and `height` of its place on the board
    /// and the measured `gap`, in millimetres.
    fn covers(&self, found: &Diagnostic, placements: &Placements) -> bool {
        let arg = |name: &str| match found.arg(name)? {
            Value::Number(text) => text.parse::<f64>().ok(),
            Value::Int(n) => Some(*n as f64),
            _ => None,
        };
        let nm = |mm: f64| round_f64_to_i64(mm * 1e6).map(Nm);
        let measured = |min: Nm| arg("gap").and_then(nm).is_some_and(|gap| gap >= min);
        let inside = |shape: &ZoneShape| -> Option<bool> {
            let (x, y) = (arg("x")?, arg("y")?);
            let (w, h) = (arg("width")?, arg("height")?);
            let area = placed_shape(shape, &self.instance, placements);
            let corner = |x: f64, y: f64| Some(Point2::new(nm(x)?, nm(y)?));
            let (a, b) = (corner(x, y)?, corner(x + w, y + h)?);
            // The place of a finding may be a point or a line.
            let corners = [a, b, Point2::new(a.x, b.y), Point2::new(b.x, a.y)];
            let place = Shape::rect(a, b).unwrap_or_else(|_| Shape::empty());
            let rest = place.difference(&area);
            Some(rest.area() == 0 && corners.iter().all(|c| area.locate(*c) != Location::Outside))
        };
        self.min.is_none_or(measured) && self.within.as_ref().is_none_or(|s| inside(s).unwrap_or(false))
    }
}

impl Waiver {
    /// Whether the waiver is in force for a finding of a check of the design: its code, and a path at or below its own
    /// or named in the message. What is on the board and at no part belongs to the module of the board, and to whoever
    /// names its place.
    pub fn covers(&self, found: &Diagnostic, placements: &Placements) -> bool {
        if self.expired || self.code != found.code.as_str() {
            return false;
        }
        let at = found.path.as_deref().and_then(Path::parse);
        let placed = self.limit.as_ref().is_some_and(|l| l.within.is_some());
        let named = match &at {
            Some(at) => at.starts_with(&self.path),
            None => placed || self.path.is_root(),
        };
        (named || (!self.path.is_root() && found.message.contains(&format!("`{}`", self.path))))
            && self.limit.as_ref().is_none_or(|l| l.covers(found, placements))
    }
}

/// A length (`m`) or an area (`m²`) in millimeters, trailing zeros dropped.
fn mm(value: f64, area: bool) -> String {
    let scaled = if area { value * 1e6 } else { value * 1e3 };
    let text = format!("{scaled:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text}{}", if area { "mm2" } else { "mm" })
}

/// The bound and preference of an affinity as written: `<= 3mm prefer lower`.
pub fn affinity_terms(affinity: &zap_model::Affinity) -> String {
    let area = affinity.is_area();
    let mut parts = Vec::new();
    if let Some(bound) = &affinity.bound {
        let (lo, hi) = (bound.lo(), bound.hi());
        let low = lo.is_finite() && lo > 0.0;
        parts.push(match (low, hi.is_finite()) {
            (true, true) => format!("{} .. {}", mm(lo, area), mm(hi, area)),
            (true, false) => format!(">= {}", mm(lo, area)),
            (false, true) => format!("<= {}", mm(hi, area)),
            (false, false) => "any".to_owned(),
        });
    }
    let prefer = match &affinity.prefer {
        None => None,
        Some(zap_model::field::Prefer::Lower(_)) => Some("lower".to_owned()),
        Some(zap_model::field::Prefer::Higher(_)) => Some("higher".to_owned()),
        Some(zap_model::field::Prefer::Any) => Some("any".to_owned()),
        Some(zap_model::field::Prefer::Toward { target, .. }) => Some(mm(target.to_f64(), area)),
        Some(zap_model::field::Prefer::Band { ideal, .. }) => Some(format!(
            "{} .. {}",
            mm(ideal.lo_f64(), area),
            mm(ideal.hi_f64(), area)
        )),
        Some(_) => Some("custom".to_owned()),
    };
    if let Some(p) = prefer {
        parts.push(format!("prefer {p}"));
    }
    parts.join(" ")
}

/// Purposes and affinities as reference text (the corpus stage `purposes`): one line per purpose,
/// `part for P(args)`, then one per affinity, `affinity <what>: <bound and preference>`, with
/// `(from P)` for one a purpose implies. Paths relative to the root, lengths in mm.
pub fn purposes_text(purposes: &[zap_model::Purpose], affinities: &[zap_model::Affinity]) -> String {
    let mut out = String::new();
    for p in purposes {
        out.push_str(&format!("{} for {}\n", p.part, p.text()));
    }
    for a in affinities {
        out.push_str(&format!("affinity {}: {}", a.text(), affinity_terms(a)));
        if let Some(p) = a.purpose.and_then(|i| purposes.get(i)) {
            out.push_str(&format!(" (from {} of {})", p.meaning, p.part));
        }
        out.push('\n');
    }
    out
}
