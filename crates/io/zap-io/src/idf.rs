//! IDF 3.0, for mechanical design tools without IDX: the board (`.emn`) and the library of its parts (`.emp`); only the
//! board is read back. Text lines, millimetres, the flat board seen from above. A part on the lower face is mirrored
//! across its own `y` axis and then turned, counter-clockwise as seen from above.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use core::f64::consts::PI;

use zap_base::num::{Nm, Point2};
use zap_geom::layers::Side;
use zap_geom::mech::exchange::{Contour, Exchange, Limit, Part, Ring, Subject, turn};

mod read;
#[cfg(test)]
mod tests;

pub use read::{is_idf, read};

/// Why a file is no board. [`IdfError::message`] is what a user reads.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum IdfError {
    #[code("idf.unreadable")]
    #[description("the file is no IDF file that can be read")]
    Unreadable { what: String },
}

impl IdfError {
    pub fn message(&self) -> String {
        let IdfErrorKind::Unreadable { what } = self.kind();
        what.clone()
    }
}
/// The two files of a board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idf {
    pub board: String,
    pub library: String,
}

/// The board `name`, dated `timestamp` (ISO 8601).
pub fn write(board: &Exchange, name: &str, timestamp: &str) -> Idf {
    let date = date(timestamp);
    let version = env!("CARGO_PKG_VERSION");
    let header = |kind: &str| format!(".HEADER\n{kind} 3.0 \"ZapDesigner {version}\" {date} 1\n");
    let mut names = Names::default();
    let parts: Vec<(&Part, (String, String))> = board
        .parts
        .iter()
        .filter_map(|p| Some((p, names.of(p, p.outline.as_ref()?))))
        .collect();

    let mut out = header("BOARD_FILE");
    let _ = writeln!(out, "{} MM\n.END_HEADER", quoted(name));
    if let Some(outline) = &board.outline {
        let _ = writeln!(out, ".BOARD_OUTLINE ECAD\n{}", mm(board.thickness));
        loops(&mut out, outline);
        out += ".END_BOARD_OUTLINE\n";
    }
    let holes: Vec<_> = board
        .holes
        .iter()
        .filter_map(|h| Some((h, h.ring.as_circle()?)))
        .collect();
    if !holes.is_empty() {
        out += ".DRILLED_HOLES\n";
        for (hole, (at, d)) in holes {
            let plating = if hole.plated { "PTH" } else { "NPTH" };
            let kind = if hole.is_mounting { "MTG" } else { "PIN" };
            let owner = hole.part.as_ref().filter(|_| !hole.is_mounting);
            let owner = owner.and_then(|o| parts.iter().find(|(p, _)| p.tag.is(o)));
            let owner = owner.map_or("BOARD".to_owned(), |(p, _)| quoted(&p.designator));
            let _ = writeln!(
                out,
                "{} {} {} {plating} {owner} {kind} ECAD",
                mm(d),
                mm(at.x),
                mm(at.y)
            );
        }
        out += ".END_DRILLED_HOLES\n";
    }
    for limit in &board.limits {
        keepout(&mut out, limit);
    }
    if !parts.is_empty() {
        out += ".PLACEMENT\n";
        for (part, (package, number)) in &parts {
            let station = part.station;
            let side = match station.side {
                Side::Top => "TOP",
                Side::Bottom => "BOTTOM",
            };
            let _ = writeln!(
                out,
                "{} {} {}\n{} {} 0 {} {side} PLACED",
                quoted(package),
                quoted(number),
                quoted(&part.designator),
                mm(station.at.x),
                mm(station.at.y),
                micro(station.rot.normalized().0),
            );
        }
        out += ".END_PLACEMENT\n";
    }

    let mut library = header("LIBRARY_FILE");
    library += ".END_HEADER\n";
    for ((package, number), (outline, height)) in names.shapes {
        let _ = writeln!(
            library,
            ".ELECTRICAL\n{} {} MM {}",
            quoted(&package),
            quoted(&number),
            mm(height)
        );
        ring(&mut library, 0, &outline);
        library += ".END_ELECTRICAL\n";
    }
    Idf { board: out, library }
}

/// The parts of the library by package and number, which name one shape each.
#[derive(Default)]
struct Names {
    shapes: BTreeMap<(String, String), (Ring, Nm)>,
}

impl Names {
    fn of(&mut self, part: &Part, outline: &Ring) -> (String, String) {
        let or = |text: &str, or: &str| if text.is_empty() { or } else { text }.to_owned();
        let package = or(&part.package, "PART");
        let number = or(&part.number, &package);
        let shape = (outline.clone(), part.height);
        let mut key = (package.clone(), number.clone());
        let mut n = 1;
        // The same number with another shape, such as a header with another number of pins.
        while self.shapes.get(&key).is_some_and(|known| *known != shape) {
            n += 1;
            key = (format!("{package}_{n}"), number.clone());
        }
        self.shapes.entry(key.clone()).or_insert(shape);
        key
    }
}

fn keepout(out: &mut String, limit: &Limit) {
    let side = match limit.side {
        None => "BOTH",
        Some(Side::Top) => "TOP",
        Some(Side::Bottom) => "BOTTOM",
    };
    // An area to stay inside of has no counterpart but for routing and parts, where it means the only such area.
    let (section, first) = match limit.of {
        Subject::Copper if !limit.inside => {
            let side = if limit.side.is_none() { "ALL" } else { side };
            ("ROUTE_KEEPOUT", format!("{side}\n"))
        }
        Subject::Vias if !limit.inside => ("VIA_KEEPOUT", String::new()),
        Subject::Parts if !limit.inside || limit.height.is_some() => {
            let height = limit.height.unwrap_or(Nm::ZERO);
            ("PLACE_KEEPOUT", format!("{side} {}\n", mm(height)))
        }
        _ => return,
    };
    let _ = write!(out, ".{section} ECAD\n{first}");
    loops(out, &limit.area);
    let _ = writeln!(out, ".END_{section}");
}

fn loops(out: &mut String, contour: &Contour) {
    ring(out, 0, &contour.outer);
    for (i, hole) in contour.holes.iter().enumerate() {
        ring(out, i + 1, hole);
    }
}

/// A loop, whose first point comes again at its end: counter-clockwise for the outline (0), clockwise for a cutout. The
/// angle of a line is that of the arc that leads to it.
fn ring(out: &mut String, label: usize, ring: &Ring) {
    let mut line = |p: Point2, angle: &str| {
        let _ = writeln!(out, "{label} {} {} {angle}", mm(p.x), mm(p.y));
    };
    if let Some((center, d)) = ring.as_circle() {
        line(center, "0");
        line(Point2::new(Nm(center.x.0 + d.0 / 2), center.y), "360");
        return;
    }
    let mut spans: Vec<(Point2, Point2, f64)> = ring
        .spans()
        .map(|(a, b, arc)| (a, b, arc.map_or(0.0, |arc| turn(a, b, &arc).1)))
        .collect();
    if is_counterclockwise(&spans) != (label == 0) {
        spans = spans.into_iter().rev().map(|(a, b, t)| (b, a, -t)).collect();
    }
    if let Some((first, ..)) = spans.first() {
        line(*first, "0");
    }
    for (_, to, turned) in spans {
        line(to, &micro((turned * 180e6 / PI).round() as i64));
    }
}

fn is_counterclockwise(spans: &[(Point2, Point2, f64)]) -> bool {
    let cross = |a: &Point2, b: &Point2| {
        i128::from(a.x.0) * i128::from(b.y.0) - i128::from(a.y.0) * i128::from(b.x.0)
    };
    let chords: i128 = spans.iter().map(|(a, b, _)| cross(a, b)).sum();
    // The segments between chords and arcs, for a ring of few corners such as a slot.
    let bulges: f64 = spans
        .iter()
        .map(|(a, b, turned)| {
            let (dx, dy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
            let half = zap_base::num::math::sin(turned / 2.0);
            if half == 0.0 {
                return 0.0;
            }
            let rr = (dx * dx + dy * dy) / (4.0 * half * half);
            rr * (turned - zap_base::num::math::sin(*turned))
        })
        .sum();
    chords as f64 + bulges > 0.0
}

/// Millimetres of nanometres, or degrees of microdegrees, exact.
fn micro(value: i64) -> String {
    let n = value.unsigned_abs();
    let sign = if value < 0 { "-" } else { "" };
    let text = format!("{sign}{}.{:06}", n / 1_000_000, n % 1_000_000);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn mm(length: Nm) -> String {
    micro(length.0)
}

/// The format has no way to write a quote or a line break.
fn quoted(text: &str) -> String {
    let plain: String = text
        .chars()
        .map(|c| if c == '"' || c.is_control() { '_' } else { c })
        .collect();
    format!("\"{plain}\"")
}

/// `2026-12-25T10:30:00Z` as `2026/12/25.10:30:00`.
fn date(timestamp: &str) -> String {
    let (day, time) = timestamp.split_once('T').unwrap_or((timestamp, "00:00:00"));
    let time: String = time.chars().take(8).collect();
    format!("{}.{time}", day.replace('-', "/"))
}
