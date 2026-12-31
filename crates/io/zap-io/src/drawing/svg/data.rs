//! The small languages inside of attributes: lists of numbers, transforms and path data.

use core::f64::consts::{PI, TAU};

use zap_base::num::math;
use zap_geom::drawing::{Affine, DrawingError, Ellipse, MAX_COORDINATE, Path, Step, Xy};

use super::super::Budget;

struct Scan<'a> {
    text: &'a [u8],
    at: usize,
}

impl<'a> Scan<'a> {
    fn new(text: &'a str) -> Scan<'a> {
        Scan {
            text: text.as_bytes(),
            at: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn blank(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
            self.at += 1;
        }
    }

    /// White space with at most one comma.
    fn gap(&mut self) {
        self.blank();
        if self.peek() == Some(b',') {
            self.at += 1;
            self.blank();
        }
    }

    fn digits(&mut self) -> usize {
        let from = self.at;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.at += 1;
        }
        self.at - from
    }

    /// The next number; `1.5.5` and `1-2` are two each. Nothing is read where there is none.
    fn number(&mut self) -> Option<f64> {
        let before = self.at;
        self.gap();
        let from = self.at;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.at += 1;
        }
        let mut digits = self.digits();
        if self.peek() == Some(b'.') {
            self.at += 1;
            digits += self.digits();
        }
        if digits > 0 && matches!(self.peek(), Some(b'e' | b'E')) {
            let mantissa = self.at;
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                self.at = mantissa;
            }
        }
        let text = core::str::from_utf8(&self.text[from..self.at]).ok();
        let value = text.filter(|_| digits > 0).and_then(|t| t.parse::<f64>().ok());
        let value = value.filter(|v| v.is_finite() && v.abs() <= MAX_COORDINATE);
        if value.is_none() {
            self.at = before;
        }
        value
    }

    /// A flag of an arc: one digit, which the next number may follow without a gap.
    fn flag(&mut self) -> Option<bool> {
        let before = self.at;
        self.gap();
        let found = match self.peek() {
            Some(b'0') => Some(false),
            Some(b'1') => Some(true),
            _ => None,
        };
        self.at = if found.is_some() { self.at + 1 } else { before };
        found
    }

    fn pair(&mut self) -> Option<Xy> {
        Some((self.number()?, self.number()?))
    }
}

/// The numbers up to the first thing that is none.
pub(super) fn numbers(text: &str) -> Vec<f64> {
    let mut scan = Scan::new(text);
    core::iter::from_fn(|| scan.number()).collect()
}

/// A list of transforms as one map; the last of the list comes first.
pub(super) fn transform(text: &str) -> Option<Affine> {
    let mut all = Affine::IDENTITY;
    let mut rest = text.trim_matches(|c: char| c.is_whitespace() || c == ',');
    while !rest.is_empty() {
        let (name, after) = rest.split_once('(')?;
        let (inside, after) = after.split_once(')')?;
        rest = after.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        let n = numbers(inside);
        let own = match (name.trim(), n.as_slice()) {
            ("matrix", [a, b, c, d, e, f]) => Affine::new(*a, *b, *c, *d, *e, *f),
            ("translate", [x]) => Affine::translate(*x, 0.0),
            ("translate", [x, y]) => Affine::translate(*x, *y),
            ("scale", [s]) => Affine::scale(*s),
            ("scale", [x, y]) => Affine::new(*x, 0.0, 0.0, *y, 0.0, 0.0),
            ("rotate", [a]) => Affine::rotate_degrees(*a),
            ("rotate", [a, x, y]) => Affine::translate(-x, -y)
                .then(&Affine::rotate_degrees(*a))
                .then(&Affine::translate(*x, *y)),
            ("skewX", [a]) => Affine::new(1.0, 0.0, math::tan(a * PI / 180.0), 1.0, 0.0, 0.0),
            ("skewY", [a]) => Affine::new(1.0, math::tan(a * PI / 180.0), 0.0, 1.0, 0.0, 0.0),
            _ => return None,
        };
        all = own.then(&all);
    }
    Some(all)
}

/// Reads path data. `false` where it is wrong; then the paths are those before the mistake, as browsers draw them.
pub(super) fn path(text: &str, budget: &mut Budget) -> Result<(Vec<Path>, bool), DrawingError> {
    let mut pen = Pencil::default();
    let mut scan = Scan::new(text);
    let sound = loop {
        scan.blank();
        let Some(command) = scan.peek() else {
            break true;
        };
        scan.at += 1;
        // Before the first `M` nothing is drawn.
        if !pen.begun && !matches!(command, b'M' | b'm') {
            break false;
        }
        if matches!(command, b'Z' | b'z') {
            pen.close();
            continue;
        }
        let mut first = true;
        let sound = loop {
            budget.take(1)?;
            if pen.command(command, &mut scan, first).is_none() {
                break false;
            }
            first = false;
            // The same command again if another number follows.
            let ahead = scan.at;
            let more = scan.number().is_some();
            scan.at = ahead;
            if !more {
                break true;
            }
        };
        if !sound {
            break false;
        }
    };
    pen.finish();
    Ok((pen.paths, sound))
}

#[derive(Default)]
struct Pencil {
    paths: Vec<Path>,
    begun: bool,
    /// Where the subpath starts, where the pencil is, and the steps between.
    start: Xy,
    at: Xy,
    steps: Vec<Step>,
    /// The last control point of a cubic or a quadratic curve, for the smooth commands.
    cubic: Option<Xy>,
    quadratic: Option<Xy>,
}

impl Pencil {
    fn finish(&mut self) {
        if !self.steps.is_empty() {
            self.paths.push(Path {
                start: self.start,
                steps: core::mem::take(&mut self.steps),
                closed: false,
            });
        }
    }

    fn close(&mut self) {
        self.finish();
        if let Some(path) = self.paths.last_mut() {
            path.closed |= path.start == self.start && path.end() == self.at;
        }
        self.at = self.start;
        (self.cubic, self.quadratic) = (None, None);
    }

    fn step(&mut self, step: Step) {
        self.at = step.end();
        self.steps.push(step);
    }

    fn command(&mut self, command: u8, scan: &mut Scan<'_>, first: bool) -> Option<()> {
        let from = self.at;
        let base = if command.is_ascii_lowercase() {
            from
        } else {
            (0.0, 0.0)
        };
        let point = |scan: &mut Scan<'_>| scan.pair().map(|p| (p.0 + base.0, p.1 + base.1));
        // A control point mirrored at where the pencil is.
        let mirrored = |c: Option<Xy>| c.map_or(from, |c| (2.0 * from.0 - c.0, 2.0 * from.1 - c.1));
        let (mut cubic, mut quadratic) = (None, None);
        match command.to_ascii_uppercase() {
            b'M' if first => {
                let to = point(scan)?;
                self.finish();
                (self.start, self.at, self.begun) = (to, to, true);
            }
            b'M' | b'L' => {
                let to = point(scan)?;
                self.step(Step::Line(to));
            }
            b'H' => {
                let x = scan.number()? + base.0;
                self.step(Step::Line((x, from.1)));
            }
            b'V' => {
                let y = scan.number()? + base.1;
                self.step(Step::Line((from.0, y)));
            }
            c @ (b'C' | b'S') => {
                let a = if c == b'C' {
                    point(scan)?
                } else {
                    mirrored(self.cubic)
                };
                let (b, to) = (point(scan)?, point(scan)?);
                cubic = Some(b);
                self.step(Step::Cubic(a, b, to));
            }
            c @ (b'Q' | b'T') => {
                let q = if c == b'Q' {
                    point(scan)?
                } else {
                    mirrored(self.quadratic)
                };
                let to = point(scan)?;
                quadratic = Some(q);
                let part = |p: Xy| (p.0 + (q.0 - p.0) * 2.0 / 3.0, p.1 + (q.1 - p.1) * 2.0 / 3.0);
                self.step(Step::Cubic(part(from), part(to), to));
            }
            b'A' => {
                let (rx, ry) = scan.pair()?;
                let turn = scan.number()?;
                let (large, sweep) = (scan.flag()?, scan.flag()?);
                let to = point(scan)?;
                self.step(arc(from, to, (rx.abs(), ry.abs()), turn, large, sweep));
            }
            _ => return None,
        }
        (self.cubic, self.quadratic) = (cubic, quadratic);
        Some(())
    }
}

/// An arc by its ends, as SVG 2 describes it (appendix B.2.4).
fn arc(from: Xy, to: Xy, (rx, ry): Xy, turn: f64, large: bool, sweep: bool) -> Step {
    if rx == 0.0 || ry == 0.0 || from == to {
        return Step::Line(to);
    }
    let axes = Affine::rotate_degrees(turn);
    let (cos, sin) = (axes.a, axes.b);
    let half = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    // Half of the chord in the unit circle of the ellipse.
    let (x, y) = (
        (cos * half.0 + sin * half.1) / rx,
        (-sin * half.0 + cos * half.1) / ry,
    );
    let square = x * x + y * y;
    let grow = math::sqrt(square.max(1.0));
    let (rx, ry, x, y) = (rx * grow, ry * grow, x / grow, y / grow);
    let away = math::sqrt((1.0 / (x * x + y * y) - 1.0).max(0.0));
    let away = if large == sweep { -away } else { away };
    let (cx, cy) = (away * y, -away * x);
    let center = (
        cos * cx * rx - sin * cy * ry + (from.0 + to.0) / 2.0,
        sin * cx * rx + cos * cy * ry + (from.1 + to.1) / 2.0,
    );
    let start = math::atan2(y - cy, x - cx);
    let end = math::atan2(-y - cy, -x - cx);
    let mut span = end - start;
    if sweep && span < 0.0 {
        span += TAU;
    } else if !sweep && span > 0.0 {
        span -= TAU;
    }
    let ellipse = Ellipse {
        center,
        u: (rx * cos, rx * sin),
        v: (-ry * sin, ry * cos),
        from: start,
        sweep: span,
    };
    Step::Arc(ellipse, to)
}
