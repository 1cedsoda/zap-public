//! The board file of IDF 3.0 as a message from the other side. Its library (`.emp`) says nothing a design would take.
//!
//! IDF has no names for holes and areas, and calls a part by its designator. So the file is read against the board both
//! sides last had: what is the same there, or can only be one thing there, has its name.

use core::f64::consts::PI;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Angle, Nm, Point2, math};
use zap_geom::layers::Side;
use zap_geom::mech::exchange::{
    Contour, Exchange, Hole, Limit, Message, Part, Ring, SLACK, Station, Subject, Tag,
};
use zap_geom::poly::{self, Arc};

use super::IdfError;

/// Whether the file is of this format, by its first word.
pub fn is_idf(bytes: &[u8]) -> bool {
    let head = bytes.get(..bytes.len().min(4096)).unwrap_or(bytes);
    let text = String::from_utf8_lossy(head);
    let mut lines = text.lines().map(str::trim);
    let first = lines.find(|l| !l.is_empty() && !l.starts_with('#'));
    first.is_some_and(|l| l.trim_start_matches('\u{feff}').eq_ignore_ascii_case(".HEADER"))
}

/// The whole board in the file, with the names of `known`.
pub fn read(bytes: &[u8], known: &Exchange) -> Result<Message, IdfError> {
    let text = String::from_utf8_lossy(bytes);
    let mut board = File::default();
    let mut section: Option<Section<'_>> = None;
    let mut is_headed = false;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words = words(line);
        let first = words.first().map_or("", |w| *w);
        if !first.starts_with('.') {
            if let Some(section) = &mut section {
                section.records.push((index + 1, words));
            }
            continue;
        }
        let name = first.to_ascii_uppercase();
        if !name.starts_with(".END_") {
            if section.is_some() {
                return Err(at(index + 1, "a section begins inside another"));
            }
            section = Some(Section {
                name,
                line: index + 1,
                records: Vec::new(),
            });
            continue;
        }
        let Some(done) = section.take().filter(|s| name.get(5..) == s.name.get(1..)) else {
            return Err(at(index + 1, "a section ends that did not begin"));
        };
        if done.name == ".HEADER" {
            board.header(&done)?;
            is_headed = true;
        } else if is_headed {
            board.section(&done)?;
        }
    }
    if let Some(open) = section {
        return Err(at(open.line, "the section has no end"));
    }
    if !is_headed {
        return Err(IdfError::unreadable(
            "this is no IDF file; it has no header".to_owned(),
        ));
    }
    Ok(board.named(known))
}

fn at(line: usize, what: &str) -> IdfError {
    IdfError::unreadable(format!("line {line}: {what}"))
}

struct Section<'a> {
    /// `.PLACEMENT`
    name: String,
    line: usize,
    /// The words of each line with its number.
    records: Vec<(usize, Vec<&'a str>)>,
}

/// The words of a line; quotes keep spaces together.
fn words(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line.trim_start();
    while !rest.is_empty() {
        let (word, after) = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
        };
        out.push(word);
        rest = after.trim_start();
    }
    out
}

/// A hole that the board has or that a part brings along.
struct Drilled {
    center: Point2,
    diameter: Nm,
    plated: bool,
}

struct Placed {
    designator: String,
    package: String,
    number: String,
    station: Station,
}

/// What the file says, without names.
#[derive(Default)]
struct File {
    /// Nanometres.
    unit: f64,
    thickness: Nm,
    outline: Option<Contour>,
    holes: Vec<Drilled>,
    limits: Vec<Limit>,
    parts: Vec<Placed>,
    notes: Vec<String>,
}

impl File {
    fn header(&mut self, section: &Section<'_>) -> Result<(), IdfError> {
        let whole = || at(section.line, "the header is not whole");
        let mut records = section.records.iter();
        let (line, kind) = records.next().ok_or_else(whole)?;
        let word = |i: usize| kind.get(i).map_or("", |w| *w);
        if !word(0).eq_ignore_ascii_case("BOARD_FILE") {
            let what = format!("this is a `{}`; the board is in the `.emn` file", word(0));
            return Err(at(*line, &what));
        }
        if word(1).parse::<f64>().ok() != Some(3.0) {
            let what = format!("version {} of IDF is not read, only 3.0", word(1));
            return Err(at(*line, &what));
        }
        let (unit_line, unit) = records.next().ok_or_else(whole)?;
        self.unit = match unit.last().map(|u| u.to_ascii_uppercase()).as_deref() {
            Some("MM") => 1e6,
            Some("THOU") => 25_400.0,
            _ => return Err(at(*unit_line, "the unit is neither MM nor THOU")),
        };
        Ok(())
    }

    fn section(&mut self, section: &Section<'_>) -> Result<(), IdfError> {
        let limit = |of| {
            (
                of,
                Limit {
                    tag: Tag::default(),
                    inside: false,
                    of,
                    side: None,
                    area: Contour {
                        outer: Ring::new(Vec::new()),
                        holes: Vec::new(),
                    },
                    height: None,
                },
            )
        };
        let (of, mut limit) = match section.name.as_str() {
            ".BOARD_OUTLINE" => {
                let (first, loops) = self.first(section)?;
                self.thickness = self.length(first, 0)?;
                self.outline = Some(self.area(section, loops)?);
                return Ok(());
            }
            ".DRILLED_HOLES" => return self.drilled(section),
            ".PLACEMENT" => return self.placement(section),
            ".NOTES" => return Ok(()),
            ".ROUTE_KEEPOUT" => limit(Subject::Copper),
            ".VIA_KEEPOUT" => limit(Subject::Vias),
            ".PLACE_KEEPOUT" => limit(Subject::Parts),
            other => {
                let name = other
                    .trim_start_matches('.')
                    .to_ascii_lowercase()
                    .replace('_', " ");
                self.notes
                    .push(format!("the file has a section `{name}`, which is not read"));
                return Ok(());
            }
        };
        let mut loops = section.records.as_slice();
        if of != Subject::Vias {
            let (first, rest) = self.first(section)?;
            loops = rest;
            limit.side = match first.1.first().map(|w| w.to_ascii_uppercase()).as_deref() {
                Some("TOP") => Some(Side::Top),
                Some("BOTTOM") => Some(Side::Bottom),
                Some("BOTH" | "ALL") => None,
                other => {
                    let what = format!("a keep-out on `{}` layers has no statement", other.unwrap_or(""));
                    self.notes.push(what.to_lowercase());
                    return Ok(());
                }
            };
            if of == Subject::Parts && first.1.len() > 1 {
                limit.height = Some(self.length(first, 1)?).filter(|h| h.0 > 0);
            }
        }
        limit.area = self.area(section, loops)?;
        self.limits.push(limit);
        Ok(())
    }

    fn first<'s, 'a>(
        &self,
        section: &'s Section<'a>,
    ) -> Result<(&'s Record<'a>, &'s [Record<'a>]), IdfError> {
        let split = section.records.split_first();
        split.ok_or_else(|| at(section.line, "the section is empty"))
    }

    fn number(&self, (line, words): &Record<'_>, index: usize) -> Result<f64, IdfError> {
        let word = words.get(index).map_or("", |w| *w);
        let number = word.parse::<f64>().ok().filter(|n| n.is_finite());
        number.ok_or_else(|| at(*line, &format!("`{word}` is no number")))
    }

    fn length(&self, record: &Record<'_>, index: usize) -> Result<Nm, IdfError> {
        let length = round_f64_to_i64(self.number(record, index)? * self.unit);
        // Further out than any board; sums of such lengths cannot overflow.
        let length = length.filter(|l| l.unsigned_abs() < 1 << 50);
        length
            .map(Nm)
            .ok_or_else(|| at(record.0, "the length is too large"))
    }

    fn point(&self, record: &Record<'_>, index: usize) -> Result<Point2, IdfError> {
        Ok(Point2::new(
            self.length(record, index)?,
            self.length(record, index + 1)?,
        ))
    }

    /// The loops of a section: the first is the outline, those of other labels are cut out.
    fn area(&self, section: &Section<'_>, records: &[Record<'_>]) -> Result<Contour, IdfError> {
        let label = |r: &Record<'_>| r.1.first().map(|w| (*w).to_owned());
        let mut rings = Vec::new();
        for of in records.chunk_by(|a, b| label(a) == label(b)) {
            rings.push(self.ring(of)?);
        }
        if rings.is_empty() {
            return Err(at(section.line, "the area has no points"));
        }
        let outer = rings.remove(0);
        Ok(Contour { outer, holes: rings })
    }

    /// Each point has the angle of the arc that leads to it; a whole turn is a circle around the point before.
    fn ring(&self, records: &[Record<'_>]) -> Result<Ring, IdfError> {
        let mut sides: Vec<poly::Side> = Vec::new();
        let mut before: Option<Point2> = None;
        let mut first = None;
        for record in records {
            let to = self.point(record, 1)?;
            let degrees = self.number(record, 3)?;
            let Some(from) = before.replace(to) else {
                first = Some(to);
                continue;
            };
            if degrees.abs() >= 360.0 {
                let (dx, dy) = (to.x.0 - from.x.0, to.y.0 - from.y.0);
                let radius = round_f64_to_i64(math::hypot(dx as f64, dy as f64)).unwrap_or(0);
                return Ok(Ring::circle(from, Nm(radius * 2)));
            }
            sides.extend(arc(from, to, degrees * PI / 180.0));
        }
        // The first point comes again at the end; where it does not, a straight side closes the loop.
        if let (Some(first), Some(last)) = (first, before)
            && first != last
        {
            sides.push(poly::Side {
                from: last,
                arc: None,
            });
        }
        if sides.len() < 2 {
            let line = records.first().map_or(0, |r| r.0);
            return Err(at(line, "the loop encloses nothing"));
        }
        Ok(Ring::new(sides))
    }

    fn drilled(&mut self, section: &Section<'_>) -> Result<(), IdfError> {
        for record in &section.records {
            let word = |i: usize| record.1.get(i).map_or(String::new(), |w| w.to_ascii_uppercase());
            // A hole of a part is where the part is.
            let is_of_board = matches!(word(4).as_str(), "BOARD" | "PANEL" | "NOREFDES" | "");
            if is_of_board && word(5) != "VIA" {
                self.holes.push(Drilled {
                    diameter: self.length(record, 0)?,
                    center: self.point(record, 1)?,
                    plated: word(3) == "PTH",
                });
            }
        }
        Ok(())
    }

    fn placement(&mut self, section: &Section<'_>) -> Result<(), IdfError> {
        for pair in section.records.chunks(2) {
            let [name, place] = pair else {
                return Err(at(section.line, "a part has no place"));
            };
            let word = |i: usize| name.1.get(i).map_or(String::new(), |w| (*w).to_owned());
            let is_bottom = place.1.get(4).is_some_and(|w| w.eq_ignore_ascii_case("BOTTOM"));
            let is_unplaced = place.1.get(5).is_some_and(|w| w.eq_ignore_ascii_case("UNPLACED"));
            if is_unplaced {
                self.notes
                    .push(format!("the part `{}` has no place in the file", word(2)));
            }
            let rot = round_f64_to_i64(self.number(place, 3)? * 1e6).unwrap_or(0);
            self.parts.push(Placed {
                package: word(0),
                number: word(1),
                designator: word(2),
                station: Station {
                    at: self.point(place, 0)?,
                    rot: Angle(rot).normalized(),
                    side: if is_bottom { Side::Bottom } else { Side::Top },
                },
            });
        }
        Ok(())
    }

    fn named(self, known: &Exchange) -> Message {
        let parts = self.parts.into_iter().map(|new| {
            let is = |p: &&Part| p.designator == new.designator || p.tag.is(&new.designator);
            match known.parts.iter().find(is) {
                Some(part) => Part {
                    station: new.station,
                    ..part.clone()
                },
                None => Part {
                    tag: Tag::new(new.designator.clone()),
                    designator: new.designator,
                    package: new.package,
                    number: new.number,
                    station: new.station,
                    outline: None,
                    height: Nm::ZERO,
                },
            }
        });
        Message {
            board: Exchange {
                thickness: self.thickness,
                outline: self.outline,
                outline_sequence: known.outline_sequence.max(1),
                holes: holes(self.holes, &known.holes),
                limits: limits(self.limits, &known.limits),
                parts: parts.collect(),
            },
            notes: self.notes,
            ..Message::default()
        }
    }
}

type Record<'a> = (usize, Vec<&'a str>);

/// The arc from `from` to `to` that turns by `sweep`, in parts of at most a quarter turn.
fn arc(from: Point2, to: Point2, sweep: f64) -> Vec<poly::Side> {
    let straight = vec![poly::Side { from, arc: None }];
    if sweep == 0.0 || from == to {
        return straight;
    }
    let xy = |p: Point2| (p.x.0 as f64, p.y.0 as f64);
    let ((x0, y0), (x1, y1)) = (xy(from), xy(to));
    let (dx, dy) = (x1 - x0, y1 - y0);
    // Left of the chord for an arc that turns to the left by less than half a turn.
    let away = 0.5 / math::tan(sweep / 2.0);
    let (cx, cy) = ((x0 + x1) / 2.0 - dy * away, (y0 + y1) / 2.0 + dx * away);
    let radius = math::hypot(x0 - cx, y0 - cy);
    let start = math::atan2(y0 - cy, x0 - cx);
    let point = |x: f64, y: f64| Some(Point2::new(Nm(round_f64_to_i64(x)?), Nm(round_f64_to_i64(y)?)));
    let (Some(center), Some(r)) = (point(cx, cy), round_f64_to_i64(radius)) else {
        return straight;
    };
    let arc = Some(Arc {
        center,
        radius: Nm(r),
        counterclockwise: sweep > 0.0,
    });
    let count = (1..=4).find(|n| sweep.abs() <= f64::from(*n) * (PI / 2.0) + 1e-9);
    let count = count.unwrap_or(4);
    let corner = |i: i32| {
        let (sin, cos) = math::sin_cos(start + sweep * f64::from(i) / f64::from(count));
        point(cx + radius * cos, cy + radius * sin)
    };
    let corners = std::iter::once(Some(from)).chain((1..count).map(corner));
    corners.flatten().map(|from| poly::Side { from, arc }).collect()
}

fn near(a: Nm, b: Nm) -> bool {
    (a.0 - b.0).abs() <= SLACK.0
}

/// Takes the one of `left` that `is` it; none if it could be several.
fn only<T>(left: &mut Vec<T>, is: impl Fn(&T) -> bool) -> Option<T> {
    let mut found = left.iter().enumerate().filter(|(_, t)| is(t)).map(|(i, _)| i);
    let (index, more) = (found.next()?, found.next());
    more.is_none().then(|| left.remove(index))
}

fn holes(given: Vec<Drilled>, known: &[Hole]) -> Vec<Hole> {
    // What the file does not say of the board: the holes of parts, and slots.
    let is_said = |h: &&Hole| h.is_mounting && h.ring.as_circle().is_some();
    let mut out: Vec<Hole> = known.iter().filter(|h| !is_said(h)).cloned().collect();
    let mut left: Vec<Hole> = known.iter().filter(is_said).cloned().collect();
    let is_at = |hole: &Hole, new: &Drilled| {
        let circle = hole.ring.as_circle();
        circle.is_some_and(|(c, _)| near(c.x, new.center.x) && near(c.y, new.center.y))
    };
    let is_wide = |hole: &Hole, new: &Drilled| {
        let circle = hole.ring.as_circle();
        circle.is_some_and(|(_, d)| near(d, new.diameter)) && hole.plated == new.plated
    };
    let given = given.into_iter().filter(|new| !out.iter().any(|h| is_at(h, new)));
    let given: Vec<Drilled> = given.collect();
    let mut found: Vec<Option<Hole>> = given
        .iter()
        .map(|new| only(&mut left, |h| is_at(h, new)))
        .collect();
    // One hole of its size that is somewhere else has moved. Of several nobody can say which.
    for (index, new) in given.iter().enumerate() {
        let same = |other: &Drilled| near(other.diameter, new.diameter) && other.plated == new.plated;
        let alike = given
            .iter()
            .zip(&found)
            .filter(|(g, f)| f.is_none() && same(g))
            .count();
        if let Some(slot) = found.get_mut(index).filter(|f| f.is_none() && alike == 1) {
            *slot = only(&mut left, |h| is_wide(h, new));
        }
    }
    let ring = |new: &Drilled| Ring::circle(new.center, new.diameter);
    out.extend(given.iter().zip(found).map(|(new, old)| match old {
        Some(old) => Hole {
            ring: ring(new),
            ..old
        },
        None => Hole {
            tag: Tag::new(format!("hole@{},{}", new.center.x.0, new.center.y.0)),
            ring: ring(new),
            plated: new.plated,
            part: None,
            is_mounting: true,
        },
    }));
    out
}

fn limits(given: Vec<Limit>, known: &[Limit]) -> Vec<Limit> {
    let is_said = |l: &&Limit| !l.inside && !matches!(l.of, Subject::TestPoints | Subject::Other);
    let mut out: Vec<Limit> = known.iter().filter(|l| !is_said(l)).cloned().collect();
    let mut left: Vec<Limit> = known.iter().filter(is_said).cloned().collect();
    let mut found: Vec<Option<Limit>> = given
        .iter()
        .map(|new| {
            let index = left.iter().position(|old| old.is_close(new))?;
            Some(left.remove(index))
        })
        .collect();
    let is_like =
        |a: &Limit, b: &Limit| (a.of, a.side, a.height.is_some()) == (b.of, b.side, b.height.is_some());
    for (index, new) in given.iter().enumerate() {
        let alike = given
            .iter()
            .zip(&found)
            .filter(|(g, f)| f.is_none() && is_like(g, new))
            .count();
        if let Some(slot) = found.get_mut(index).filter(|f| f.is_none() && alike == 1) {
            *slot = only(&mut left, |old| is_like(old, new));
        }
    }
    let mut count = 0;
    out.extend(given.into_iter().zip(found).map(|(new, old)| {
        let tag = old.map(|old| old.tag).unwrap_or_else(|| {
            let is_taken = |name: &str| known.iter().any(|l| l.tag.is(name));
            count += 1;
            while is_taken(&format!("KEEPOUT_{count}")) {
                count += 1;
            }
            Tag::new(format!("KEEPOUT_{count}"))
        });
        Limit { tag, ..new }
    }));
    out
}
