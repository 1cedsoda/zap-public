//! The RS-274X reader: a graphics state, a list of drawing operations, and the image they leave.

use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm, Point2, Vec2};
use zap_geom::poly::{Rect, Shape, arc_points};

use super::macros::{Macro, angle, mapped, regular, turned};
use super::{
    Geometry, Image, ImageObject, MAX_OBJECTS, ReadAttrs, ReadError, TOLERANCE, Unit, decimal, hull, vec,
};

/// Reads a Gerber file. Commands that draw nothing this reader knows are listed in [`Image::skipped`].
pub fn read_gerber(text: &str) -> Result<Image, ReadError> {
    let mut reader = Reader::default();
    for command in commands(text) {
        reader.line = command.line;
        if command.extended {
            reader.extended(&command.blocks)?;
        } else if let Some(word) = command.blocks.first() {
            reader.word(word)?;
        }
        if reader.done {
            break;
        }
    }
    if reader.format.is_none() {
        return Err(ReadError::not_gerber());
    }
    // A repeat or block the file did not close still draws what it holds.
    while reader.frames.len() > 1 {
        reader.close_frame()?;
    }
    let ops = reader.frames.pop().map(|f| f.ops).unwrap_or_default();
    Ok(Image {
        function: reader.function,
        objects: compose(ops),
        skipped: reader.skipped,
    })
}

struct Command<'t> {
    line: usize,
    extended: bool,
    /// Without `*`; one for a word command.
    blocks: Vec<&'t str>,
}

fn commands(text: &str) -> Vec<Command<'_>> {
    let mut out = Vec::new();
    let mut line = 1;
    let mut extended: Option<Command<'_>> = None;
    let mut start = 0;
    for (i, c) in text.char_indices() {
        match c {
            '\n' => line += 1,
            '%' => {
                match extended.take() {
                    Some(command) => out.push(command),
                    None => {
                        extended = Some(Command {
                            line,
                            extended: true,
                            blocks: Vec::new(),
                        });
                    }
                }
                start = i + 1;
            }
            '*' => {
                let block = text[start..i].trim();
                start = i + 1;
                match &mut extended {
                    Some(command) => command.blocks.push(block),
                    None => out.push(Command {
                        line,
                        extended: false,
                        blocks: vec![block],
                    }),
                }
            }
            _ => {}
        }
    }
    out
}

#[derive(Clone, Debug)]
struct Op {
    dark: bool,
    object: ImageObject,
}

#[derive(Clone, Debug)]
struct Aperture {
    kind: Kind,
    function: Option<String>,
}

#[derive(Clone, Debug)]
enum Kind {
    Round(Nm),
    /// Around the origin.
    Shape(Shape),
    Block(Vec<Op>),
}

/// Where operations go: the image, a step and repeat or a block aperture being defined.
#[derive(Debug, Default)]
struct Frame {
    ops: Vec<Op>,
    kind: FrameKind,
}

#[derive(Debug, Default)]
enum FrameKind {
    #[default]
    Image,
    Repeat {
        x: i64,
        y: i64,
        dx: Nm,
        dy: Nm,
    },
    Block(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Plot {
    #[default]
    Line,
    Clockwise,
    Counterclockwise,
}

/// Digits after the point, and whether trailing instead of leading zeros are left out.
#[derive(Clone, Copy, Debug)]
struct Format {
    int: u32,
    dec: u32,
    trailing_omitted: bool,
}

#[derive(Debug)]
struct Reader {
    line: usize,
    done: bool,
    unit: Unit,
    format: Option<Format>,
    macros: BTreeMap<String, Macro>,
    apertures: BTreeMap<u32, Aperture>,
    current: Option<u32>,
    at: Point2,
    plot: Plot,
    single_quadrant: bool,
    /// The last operation code, for files that leave it out.
    last_op: u32,
    dark: bool,
    mirror: (bool, bool),
    rotation: Angle,
    scale: f64,
    /// The contours of the region being drawn.
    region: Option<Vec<Vec<Point2>>>,
    /// The line being drawn with a round aperture: its points and width.
    stroke: Option<(Vec<Point2>, Nm, ReadAttrs)>,
    frames: Vec<Frame>,
    count: usize,
    function: Option<String>,
    aperture_function: Option<String>,
    attrs: ReadAttrs,
    skipped: Vec<(usize, String)>,
}

impl Default for Reader {
    fn default() -> Reader {
        Reader {
            line: 1,
            done: false,
            unit: Unit::Mm,
            format: None,
            macros: BTreeMap::new(),
            apertures: BTreeMap::new(),
            current: None,
            at: Point2::new(Nm(0), Nm(0)),
            plot: Plot::Line,
            single_quadrant: false,
            last_op: 2,
            dark: true,
            mirror: (false, false),
            rotation: Angle(0),
            scale: 1.0,
            region: None,
            stroke: None,
            frames: vec![Frame::default()],
            count: 0,
            function: None,
            aperture_function: None,
            attrs: ReadAttrs::default(),
            skipped: Vec::new(),
        }
    }
}

impl Reader {
    fn syntax(&self, command: &str) -> ReadError {
        syntax(self.line, command)
    }

    fn range(&self) -> ReadError {
        ReadError::out_of_range(self.line)
    }

    fn skip(&mut self, command: &str) {
        self.skipped.push((self.line, command.chars().take(60).collect()));
    }

    fn extended(&mut self, blocks: &[&str]) -> Result<(), ReadError> {
        let Some(first) = blocks.first() else {
            return Ok(());
        };
        if let Some(name) = first.strip_prefix("AM") {
            self.macros
                .insert(name.trim().to_owned(), Macro::new(blocks.get(1..).unwrap_or(&[])));
            return Ok(());
        }
        // Older files put several commands between one pair of percent signs.
        for block in blocks {
            self.parameter(block)?;
        }
        Ok(())
    }

    fn parameter(&mut self, block: &str) -> Result<(), ReadError> {
        // Not through `self`: the commands below change it while this is at hand.
        let line = self.line;
        let bad = || syntax(line, block);
        let (code, rest) = block.split_at_checked(2).ok_or_else(bad)?;
        // A stroke ends where what it is drawn with changes.
        if code != "TF" {
            self.end_stroke()?;
        }
        match code {
            "FS" => {
                let trailing_omitted = rest.starts_with('T');
                if rest.contains('I') {
                    return Err(ReadError::incremental(self.line));
                }
                let digits = rest.split_once('X').map(|(_, d)| d.as_bytes()).ok_or_else(bad)?;
                let digit = |i: usize| {
                    digits
                        .get(i)
                        .filter(|b| b.is_ascii_digit())
                        .map(|b| u32::from(b - b'0'))
                };
                self.format = Some(Format {
                    int: digit(0).ok_or_else(bad)?,
                    dec: digit(1).ok_or_else(bad)?,
                    trailing_omitted,
                });
            }
            "MO" => match rest {
                "MM" => self.unit = Unit::Mm,
                "IN" => self.unit = Unit::Inch,
                _ => return Err(bad()),
            },
            "AD" => self.define(block, rest)?,
            "AB" => {
                if rest.is_empty() {
                    self.close_frame()?;
                } else {
                    let code = rest
                        .strip_prefix('D')
                        .and_then(|d| d.parse().ok())
                        .ok_or_else(bad)?;
                    self.open_frame(FrameKind::Block(code))?;
                }
            }
            "SR" => {
                if matches!(
                    self.frames.last().map(|f| &f.kind),
                    Some(FrameKind::Repeat { .. })
                ) {
                    self.close_frame()?;
                }
                if !rest.is_empty() && rest != "X1Y1I0J0" {
                    let kind = self.repeat(rest).ok_or_else(|| self.syntax(block))?;
                    self.open_frame(kind)?;
                }
            }
            "LP" => self.dark = rest != "C",
            "LM" => self.mirror = (rest.contains('X'), rest.contains('Y')),
            "LR" => {
                let degrees = rest.parse().map_err(|_| self.syntax(block))?;
                self.rotation = angle(degrees).ok_or_else(|| self.range())?;
            }
            "LS" => {
                let scale: f64 = rest.parse().map_err(|_| self.syntax(block))?;
                if !(scale > 0.0 && scale < 1e6) {
                    return Err(self.range());
                }
                self.scale = scale;
            }
            "TF" => {
                if let Some(value) = rest.strip_prefix(".FileFunction,") {
                    self.function = Some(value.to_owned());
                }
            }
            "TA" => {
                if let Some(value) = rest.strip_prefix(".AperFunction,") {
                    self.aperture_function = Some(unescape(value));
                }
            }
            "TO" => self.object_attribute(rest),
            "TD" => self.delete_attribute(rest),
            // Names and the obsolete whole-image settings in their only common, neutral form.
            "IN" | "LN" => {}
            "IP" if rest == "POS" => {}
            "OF" | "SF" | "IR" | "MI" | "AS"
                if rest.trim_matches(|c: char| "ABXY0.1".contains(c)).is_empty() => {}
            _ => self.skip(block),
        }
        Ok(())
    }

    fn object_attribute(&mut self, text: &str) {
        let mut fields = text.split(',').map(unescape);
        match fields.next().as_deref() {
            Some(".N") => {
                let net = fields.next().unwrap_or_default();
                self.attrs.net = Some(if net == "N/C" { String::new() } else { net });
            }
            Some(".C") => self.attrs.component = fields.next(),
            Some(".P") => {
                self.attrs.component = fields.next();
                self.attrs.pad = fields.next();
            }
            _ => {}
        }
    }

    fn delete_attribute(&mut self, name: &str) {
        match name {
            "" => {
                self.attrs = ReadAttrs::default();
                self.aperture_function = None;
            }
            ".N" => self.attrs.net = None,
            ".C" => self.attrs.component = None,
            ".P" => self.attrs.pad = None,
            ".AperFunction" => self.aperture_function = None,
            _ => {}
        }
    }

    fn define(&mut self, block: &str, rest: &str) -> Result<(), ReadError> {
        let bad = || self.syntax(block);
        let rest = rest.strip_prefix('D').ok_or_else(bad)?;
        let end = rest.find(|c: char| !c.is_ascii_digit()).ok_or_else(bad)?;
        let code: u32 = rest[..end].parse().map_err(|_| bad())?;
        let (name, parameters) = rest[end..].split_once(',').unwrap_or((&rest[end..], ""));
        let texts: Vec<&str> = parameters.split('X').filter(|p| !p.is_empty()).collect();
        let kind = match self.macros.get(name) {
            Some(definition) => {
                let values: Vec<f64> = texts
                    .iter()
                    .map(|t| t.trim().parse().ok())
                    .collect::<Option<_>>()
                    .ok_or_else(bad)?;
                Kind::Shape(definition.shape(&values, self.unit).ok_or_else(bad)?)
            }
            None => standard(name, &texts, self.unit).ok_or_else(bad)?,
        };
        self.apertures.insert(
            code,
            Aperture {
                kind,
                function: self.aperture_function.clone(),
            },
        );
        Ok(())
    }

    fn repeat(&self, text: &str) -> Option<FrameKind> {
        let mut values: BTreeMap<char, &str> = BTreeMap::new();
        let mut rest = text;
        while let Some(letter) = rest.chars().next() {
            let end = rest[1..]
                .find(|c: char| c.is_ascii_alphabetic())
                .map_or(rest.len(), |i| i + 1);
            values.insert(letter, &rest[1..end]);
            rest = &rest[end..];
        }
        let count = |c: char| {
            values
                .get(&c)
                .map_or(Some(1), |t| t.parse().ok())
                .filter(|n| *n >= 1)
        };
        let step = |c: char| values.get(&c).map_or(Some(Nm(0)), |t| self.unit.decimal(t));
        Some(FrameKind::Repeat {
            x: count('X')?,
            y: count('Y')?,
            dx: step('I')?,
            dy: step('J')?,
        })
    }

    fn open_frame(&mut self, kind: FrameKind) -> Result<(), ReadError> {
        if self.frames.len() > 16 {
            return Err(self.syntax("nested too deeply"));
        }
        self.frames.push(Frame {
            ops: Vec::new(),
            kind,
        });
        Ok(())
    }

    fn close_frame(&mut self) -> Result<(), ReadError> {
        self.end_stroke()?;
        if self.frames.len() < 2 {
            return Ok(());
        }
        let Some(frame) = self.frames.pop() else {
            return Ok(());
        };
        match frame.kind {
            FrameKind::Image => {}
            FrameKind::Block(code) => {
                self.apertures.insert(
                    code,
                    Aperture {
                        kind: Kind::Block(frame.ops),
                        function: None,
                    },
                );
            }
            FrameKind::Repeat { x, y, dx, dy } => {
                for i in 0..x {
                    for j in 0..y {
                        let by = dx
                            .checked_mul_i64(i)
                            .zip(dy.checked_mul_i64(j))
                            .map(|(x, y)| Vec2::new(x, y))
                            .ok_or_else(|| self.range())?;
                        for op in &frame.ops {
                            let object =
                                moved(&op.object, &|p| p.checked_add(by), 1.0).ok_or_else(|| self.range())?;
                            self.push(Op {
                                dark: op.dark,
                                object,
                            })?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn push(&mut self, op: Op) -> Result<(), ReadError> {
        self.count += 1;
        if self.count > MAX_OBJECTS {
            return Err(ReadError::too_large(MAX_OBJECTS));
        }
        if let Some(frame) = self.frames.last_mut() {
            frame.ops.push(op);
        }
        Ok(())
    }

    fn draw(&mut self, geometry: Geometry, attrs: ReadAttrs) -> Result<(), ReadError> {
        self.push(Op {
            dark: self.dark,
            object: ImageObject { geometry, attrs },
        })
    }

    fn word(&mut self, word: &str) -> Result<(), ReadError> {
        let mut rest = word;
        if rest.starts_with("G04") || rest.starts_with("G4 ") {
            return Ok(());
        }
        let (mut x, mut y, mut i, mut j) = (None, None, None, None);
        let mut op = None;
        while let Some(letter) = rest.chars().next() {
            if letter.is_whitespace() {
                rest = &rest[letter.len_utf8()..];
                continue;
            }
            let tail = &rest[letter.len_utf8()..];
            let end = tail
                .find(|c: char| !(c.is_ascii_digit() || matches!(c, '+' | '-')))
                .unwrap_or(tail.len());
            let number = &tail[..end];
            rest = &tail[end..];
            let code = || number.parse::<u32>().map_err(|_| self.syntax(word));
            match letter {
                'G' => self.mode(code()?, word)?,
                'D' => op = Some(code()?),
                'M' => {
                    if matches!(code()?, 0 | 2) {
                        self.end_stroke()?;
                        self.done = true;
                    }
                }
                'X' => x = Some(self.coordinate(number, word)?),
                'Y' => y = Some(self.coordinate(number, word)?),
                'I' => i = Some(self.coordinate(number, word)?),
                'J' => j = Some(self.coordinate(number, word)?),
                'N' => {}
                _ => return Err(self.syntax(word)),
            }
        }
        let has_place = x.is_some() || y.is_some() || i.is_some() || j.is_some();
        match op {
            Some(code) if code >= 10 => {
                self.end_stroke()?;
                self.current = Some(code);
                Ok(())
            }
            None if !has_place => Ok(()),
            op => {
                let to = Point2::new(x.unwrap_or(self.at.x), y.unwrap_or(self.at.y));
                let center = Vec2::new(i.unwrap_or(Nm(0)), j.unwrap_or(Nm(0)));
                let code = op.unwrap_or(self.last_op);
                self.last_op = code;
                self.operate(code, to, center, word)
            }
        }
    }

    fn mode(&mut self, code: u32, word: &str) -> Result<(), ReadError> {
        match code {
            1 => self.plot = Plot::Line,
            2 => self.plot = Plot::Clockwise,
            3 => self.plot = Plot::Counterclockwise,
            36 => {
                self.end_stroke()?;
                self.region = Some(Vec::new());
            }
            37 => {
                let contours = self.region.take().unwrap_or_default();
                let shapes: Vec<Shape> = contours
                    .iter()
                    .filter(|c| c.len() > 2)
                    .map(|c| Shape::polygon(c))
                    .collect::<Result<_, _>>()
                    .map_err(|_| self.range())?;
                let shape = Shape::union_all(&shapes);
                if !shape.is_empty() {
                    let attrs = self.object_attrs(self.aperture_function.clone());
                    self.draw(Geometry::Area(shape), attrs)?;
                }
            }
            70 => self.unit = Unit::Inch,
            71 => self.unit = Unit::Mm,
            74 => self.single_quadrant = true,
            75 => self.single_quadrant = false,
            91 => return Err(ReadError::incremental(self.line)),
            54 | 55 | 90 => {}
            _ => self.skip(word),
        }
        Ok(())
    }

    fn coordinate(&self, digits: &str, word: &str) -> Result<Nm, ReadError> {
        let format = self.format.ok_or_else(ReadError::not_gerber)?;
        let mut value: i64 = digits.parse().map_err(|_| self.syntax(word))?;
        if format.trailing_omitted {
            let written = digits.bytes().filter(u8::is_ascii_digit).count();
            let all = (format.int + format.dec) as usize;
            let missing = u32::try_from(all.saturating_sub(written)).unwrap_or(0);
            value = 10_i64
                .checked_pow(missing)
                .and_then(|f| value.checked_mul(f))
                .ok_or_else(|| self.range())?;
        }
        self.unit
            .fixed(value, format.dec)
            .filter(|v| v.0.abs() < 1 << 50)
            .ok_or_else(|| self.range())
    }

    fn object_attrs(&self, function: Option<String>) -> ReadAttrs {
        ReadAttrs {
            function,
            ..self.attrs.clone()
        }
    }

    fn operate(&mut self, code: u32, to: Point2, center: Vec2, word: &str) -> Result<(), ReadError> {
        let from = std::mem::replace(&mut self.at, to);
        match code {
            1 => {
                let path = self.path(from, to, center)?;
                if let Some(region) = &mut self.region {
                    match region.last_mut() {
                        Some(contour) => contour.extend(path.into_iter().skip(1)),
                        None => region.push(path),
                    }
                    return Ok(());
                }
                let Some(aperture) = self.current.and_then(|c| self.apertures.get(&c)) else {
                    return Err(self.syntax(word));
                };
                let function = aperture.function.clone();
                match &aperture.kind {
                    Kind::Round(diameter) => {
                        let width = Nm(self.scaled(diameter.0).ok_or_else(|| self.range())?);
                        match &mut self.stroke {
                            Some((points, _, _)) => points.extend(path.into_iter().skip(1)),
                            None => self.stroke = Some((path, width, self.object_attrs(function))),
                        }
                    }
                    Kind::Shape(shape) => {
                        let shape = self.placed(shape).ok_or_else(|| self.range())?;
                        let swept = swept(&shape, &path).ok_or_else(|| self.range())?;
                        let attrs = self.object_attrs(function);
                        self.draw(Geometry::Area(swept), attrs)?;
                    }
                    Kind::Block(_) => self.skip(word),
                }
            }
            2 => {
                self.end_stroke()?;
                if let Some(region) = &mut self.region {
                    region.push(vec![to]);
                }
            }
            3 => {
                self.end_stroke()?;
                let Some(aperture) = self.current.and_then(|c| self.apertures.get(&c)).cloned() else {
                    return Err(self.syntax(word));
                };
                self.flash(&aperture, to)?;
            }
            _ => self.skip(word),
        }
        Ok(())
    }

    /// Ends the line being drawn.
    fn end_stroke(&mut self) -> Result<(), ReadError> {
        let Some((mut points, width, attrs)) = self.stroke.take() else {
            return Ok(());
        };
        points.dedup();
        let geometry = match points.as_slice() {
            // A line that goes nowhere leaves the aperture's image.
            [center] => Geometry::Disk {
                center: *center,
                diameter: width,
            },
            _ => Geometry::Line { points, width },
        };
        if width.0 > 0 {
            self.draw(geometry, attrs)?;
        }
        Ok(())
    }

    fn scaled(&self, v: i64) -> Option<i64> {
        zap_base::num::round::round_f64_to_i64(v as f64 * self.scale)
    }

    /// A point of an aperture under the current mirroring, rotation and scaling, in that order.
    fn transform(&self, p: Point2) -> Option<Point2> {
        let x = self.scaled(if self.mirror.0 { -p.x.0 } else { p.x.0 })?;
        let y = self.scaled(if self.mirror.1 { -p.y.0 } else { p.y.0 })?;
        turned(Point2::new(Nm(x), Nm(y)), self.rotation)
    }

    fn plain(&self) -> bool {
        self.mirror == (false, false)
            && self.rotation.0 == 0
            && self.scale.total_cmp(&1.0) == core::cmp::Ordering::Equal
    }

    fn placed(&self, shape: &Shape) -> Option<Shape> {
        if self.plain() {
            Some(shape.clone())
        } else {
            mapped(shape, &|p| self.transform(p))
        }
    }

    fn flash(&mut self, aperture: &Aperture, at: Point2) -> Result<(), ReadError> {
        let attrs = self.object_attrs(aperture.function.clone());
        match &aperture.kind {
            Kind::Round(diameter) => {
                let diameter = Nm(self.scaled(diameter.0).ok_or_else(|| self.range())?);
                if diameter.0 > 0 {
                    self.draw(Geometry::Disk { center: at, diameter }, attrs)?;
                }
            }
            Kind::Shape(shape) => {
                let shape = self
                    .placed(shape)
                    .and_then(|s| s.translate(vec(at)).ok())
                    .ok_or_else(|| self.range())?;
                if !shape.is_empty() {
                    self.draw(Geometry::Area(shape), attrs)?;
                }
            }
            Kind::Block(ops) => {
                for op in ops {
                    let object = moved(
                        &op.object,
                        &|p| self.transform(p)?.checked_add(vec(at)),
                        self.scale,
                    )
                    .ok_or_else(|| self.range())?;
                    // Clear polarity turns a block's own polarity around.
                    let dark = op.dark == self.dark;
                    self.push(Op { dark, object })?;
                }
            }
        }
        Ok(())
    }

    /// The points from `from` to `to`, both included, on the current plot mode's way.
    fn path(&self, from: Point2, to: Point2, offset: Vec2) -> Result<Vec<Point2>, ReadError> {
        let clockwise = match self.plot {
            Plot::Line => return Ok(vec![from, to]),
            Plot::Clockwise => true,
            Plot::Counterclockwise => false,
        };
        let candidates: Vec<Vec2> = if self.single_quadrant {
            let (i, j) = (offset.x.0.abs(), offset.y.0.abs());
            [(i, j), (-i, j), (i, -j), (-i, -j)]
                .map(|(x, y)| Vec2::new(Nm(x), Nm(y)))
                .to_vec()
        } else {
            vec![offset]
        };
        let mut best: Option<(i128, Point2, Angle, Angle, i64)> = None;
        for offset in candidates {
            let center = from.checked_add(offset).ok_or_else(|| self.range())?;
            let (Some(a), Some(b)) = (from.checked_sub(center), to.checked_sub(center)) else {
                return Err(self.range());
            };
            let direction =
                |v: Vec2| Angle::from_radians_f64(zap_base::num::math::atan2(v.y.0 as f64, v.x.0 as f64));
            let (Some(start), Some(end)) = (direction(a), direction(b)) else {
                return Err(self.range());
            };
            let turn = Angle::FULL_TURN.0;
            let mut sweep = (end.0 - start.0).rem_euclid(turn);
            if clockwise {
                sweep -= turn;
            }
            // From a point to itself: a full circle, or nothing in single quadrant mode.
            if from == to {
                sweep = match (self.single_quadrant, clockwise) {
                    (true, _) => 0,
                    (false, true) => -turn,
                    (false, false) => turn,
                };
            }
            if self.single_quadrant && sweep.abs() > turn / 4 + 1_000 {
                continue;
            }
            let error = (a.length_sq() - b.length_sq()).abs();
            let radius =
                zap_base::num::round::round_f64_to_i64(a.length_f64()).ok_or_else(|| self.range())?;
            if best.as_ref().is_none_or(|(e, ..)| error < *e) {
                best = Some((error, center, start, Angle(sweep), radius));
            }
        }
        let Some((_, center, start, sweep, radius)) = best else {
            return Ok(vec![from, to]);
        };
        if sweep.0 == 0 || radius == 0 {
            return Ok(vec![from, to]);
        }
        let mut points = arc_points(center, Nm(radius), start, sweep, TOLERANCE).map_err(|_| self.range())?;
        // The ends are the stated ones, not their projection on the circle.
        if let Some(first) = points.first_mut() {
            *first = from;
        }
        if let Some(last) = points.last_mut() {
            *last = to;
        }
        Ok(points)
    }
}

fn syntax(line: usize, command: &str) -> ReadError {
    ReadError::syntax(line, command.chars().take(60).collect::<String>())
}

/// The standard apertures `C`, `R`, `O` and `P`, with the optional round hole.
fn standard(name: &str, texts: &[&str], unit: Unit) -> Option<Kind> {
    let size = |i: usize| unit.decimal(texts.get(i)?).filter(|v| v.0 >= 0);
    let origin = Point2::new(Nm(0), Nm(0));
    let corner = |w: i64, h: i64| Point2::new(Nm(w / 2), Nm(h / 2));
    let (shape, hole) = match name {
        "C" => {
            let diameter = size(0)?;
            if texts.len() == 1 {
                return Some(Kind::Round(diameter));
            }
            (Shape::circle(origin, Nm(diameter.0 / 2), TOLERANCE).ok()?, 1)
        }
        "R" => {
            let (w, h) = (size(0)?, size(1)?);
            (Shape::rect(corner(-w.0, -h.0), corner(w.0, h.0)).ok()?, 2)
        }
        "O" => {
            let (w, h) = (size(0)?, size(1)?);
            let width = w.min(h);
            let half = ((w.0 - width.0) / 2, (h.0 - width.0) / 2);
            if half == (0, 0) {
                (Shape::circle(origin, Nm(width.0 / 2), TOLERANCE).ok()?, 2)
            } else {
                let ends = [
                    Point2::new(Nm(-half.0), Nm(-half.1)),
                    Point2::new(Nm(half.0), Nm(half.1)),
                ];
                (zap_geom::poly::stroke_track(&ends, width, TOLERANCE).ok()?, 2)
            }
        }
        "P" => {
            let n: usize = decimal(texts.get(1)?)?.to_scaled_i128(0)?.try_into().ok()?;
            let rotation = texts.get(2).map_or(Some(0.0), |t| t.parse().ok())?;
            (Shape::polygon(&regular(n, origin, size(0)?, rotation)?).ok()?, 3)
        }
        _ => return None,
    };
    let shape = match texts.get(hole) {
        Some(_) => {
            let d = size(hole)?;
            if d.0 > 1 {
                shape.difference(&Shape::circle(origin, Nm(d.0 / 2), TOLERANCE).ok()?)
            } else {
                shape
            }
        }
        None => shape,
    };
    Some(Kind::Shape(shape))
}

/// What a convex aperture covers when it is drawn along `path`.
fn swept(shape: &Shape, path: &[Point2]) -> Option<Shape> {
    let points: Vec<Point2> = shape
        .polygons()
        .iter()
        .flat_map(|p| p.outer().points().iter().copied())
        .collect();
    let mut parts = Vec::new();
    for pair in path.windows(2) {
        let mut both = Vec::with_capacity(points.len() * 2);
        for end in pair {
            for p in &points {
                both.push(p.checked_add(vec(*end))?);
            }
        }
        parts.push(Shape::polygon(&hull(both)).ok()?);
    }
    Some(Shape::union_all(&parts))
}

fn moved(object: &ImageObject, f: &dyn Fn(Point2) -> Option<Point2>, scale: f64) -> Option<ImageObject> {
    let size = |v: Nm| zap_base::num::round::round_f64_to_i64(v.0 as f64 * scale).map(Nm);
    Some(ImageObject {
        geometry: match &object.geometry {
            Geometry::Area(shape) => Geometry::Area(mapped(shape, f)?),
            Geometry::Line { points, width } => Geometry::Line {
                points: points.iter().map(|p| f(*p)).collect::<Option<_>>()?,
                width: size(*width)?,
            },
            Geometry::Disk { center, diameter } => Geometry::Disk {
                center: f(*center)?,
                diameter: size(*diameter)?,
            },
        },
        attrs: object.attrs.clone(),
    })
}

/// The objects the operations leave. Clears are gathered until the next dark object and cut out of what lies
/// below them in one go: a plane is cleared around thousands of pads one after the other.
fn compose(ops: Vec<Op>) -> Vec<ImageObject> {
    let mut out: Vec<Option<(ImageObject, Option<Rect>)>> = Vec::with_capacity(ops.len());
    let mut clears: Vec<Shape> = Vec::new();
    for op in ops {
        if !op.dark {
            clears.extend(op.object.geometry.shape());
            continue;
        }
        cut(&mut out, &mut clears);
        let bounds = op.object.geometry.bounds().map(|(min, max)| Rect { min, max });
        out.push(Some((op.object, bounds)));
    }
    cut(&mut out, &mut clears);
    out.into_iter().flatten().map(|(o, _)| o).collect()
}

fn cut(out: &mut [Option<(ImageObject, Option<Rect>)>], clears: &mut Vec<Shape>) {
    if clears.is_empty() {
        return;
    }
    let clears: Vec<(Shape, Rect)> = std::mem::take(clears)
        .into_iter()
        .filter_map(|s| s.bbox().map(|b| (s, b)))
        .collect();
    for slot in out {
        let Some((object, Some(bounds))) = slot else {
            continue;
        };
        let over: Vec<&Shape> = clears
            .iter()
            .filter(|(_, b)| overlap(b, bounds))
            .map(|(s, _)| s)
            .collect();
        if over.is_empty() {
            continue;
        }
        let Some(shape) = object.geometry.shape() else {
            continue;
        };
        let left = shape.difference(&Shape::union_all(over));
        if left == shape {
            continue;
        }
        *slot = left.bbox().map(|b| {
            (
                ImageObject {
                    geometry: Geometry::Area(left),
                    attrs: object.attrs.clone(),
                },
                Some(b),
            )
        });
    }
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.min.x <= b.max.x && b.min.x <= a.max.x && a.min.y <= b.max.y && b.min.y <= a.max.y
}

/// `\u0025` escapes of attribute fields.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("\\u") {
        let code = rest
            .get(i + 2..i + 6)
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .and_then(char::from_u32);
        out.push_str(&rest[..i]);
        match code {
            Some(c) => {
                out.push(c);
                rest = &rest[i + 6..];
            }
            None => {
                out.push_str("\\u");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}
