//! The Excellon reader: tools, holes, slots (`G85` and routed), with the X2 attributes KiCad and this crate
//! write as comments.

use std::collections::BTreeMap;

use zap_base::num::{Nm, Point2};

use super::{Geometry, Image, ImageObject, MAX_OBJECTS, ReadAttrs, ReadError, Unit};

/// Digits of a coordinate without a point.
#[derive(Clone, Copy, Debug)]
struct Format {
    int: usize,
    dec: u32,
    /// The header said `LZ`: leading zeros are there, trailing ones may be missing.
    leading: bool,
}

#[derive(Debug)]
struct Reader {
    line: usize,
    unit: Unit,
    format: Format,
    tools: BTreeMap<u32, (Nm, Option<String>)>,
    tool: Option<u32>,
    function: Option<String>,
    at: Point2,
    /// The points of the slot being routed, while the tool is down.
    route: Option<Vec<Point2>>,
    routing: bool,
    image: Image,
}

/// Reads a drill file.
pub fn read_drill(text: &str) -> Result<Image, ReadError> {
    let mut lines = text.lines().map(str::trim).enumerate();
    if lines
        .by_ref()
        .find(|(_, l)| !l.is_empty() && !l.starts_with(';'))
        .map(|(_, l)| l)
        != Some("M48")
    {
        return Err(ReadError::not_drill());
    }
    let mut reader = Reader {
        line: 1,
        unit: Unit::Inch,
        format: Format {
            int: 2,
            dec: 4,
            leading: false,
        },
        tools: BTreeMap::new(),
        tool: None,
        function: None,
        at: Point2::new(Nm(0), Nm(0)),
        route: None,
        routing: false,
        image: Image::default(),
    };
    let mut header = true;
    for (n, line) in lines {
        reader.line = n + 1;
        if let Some(comment) = line.strip_prefix(';') {
            reader.comment(comment);
        } else if line.is_empty() {
        } else if header {
            header = !matches!(line, "%" | "M95");
            reader.header(line)?;
        } else if matches!(line, "M30" | "M00" | "M02") {
            break;
        } else {
            reader.body(line)?;
        }
    }
    reader.lift();
    Ok(reader.image)
}

impl Reader {
    fn syntax(&self, line: &str) -> ReadError {
        ReadError::syntax(self.line, line.chars().take(60).collect::<String>())
    }

    fn comment(&mut self, comment: &str) {
        let Some(attribute) = comment.trim().strip_prefix("#@!").map(str::trim) else {
            return;
        };
        if let Some(value) = attribute.strip_prefix("TF.FileFunction,") {
            self.image.function = Some(value.to_owned());
        } else if let Some(value) = attribute.strip_prefix("TA.AperFunction,") {
            self.function = Some(value.to_owned());
        } else if attribute.starts_with("TD") {
            self.function = None;
        }
    }

    fn header(&mut self, line: &str) -> Result<(), ReadError> {
        let mut parts = line.split(',');
        match parts.next().unwrap_or("") {
            unit @ ("METRIC" | "INCH" | "M71" | "M72") => {
                let metric = matches!(unit, "METRIC" | "M71");
                self.unit = if metric { Unit::Mm } else { Unit::Inch };
                (self.format.int, self.format.dec) = if metric { (3, 3) } else { (2, 4) };
                for part in parts {
                    match part {
                        "LZ" => self.format.leading = true,
                        "TZ" => self.format.leading = false,
                        digits => {
                            if let Some((int, dec)) = digits.split_once('.')
                                && let Ok(dec) = u32::try_from(dec.len())
                            {
                                (self.format.int, self.format.dec) = (int.len(), dec);
                            }
                        }
                    }
                }
            }
            tool if tool.starts_with('T') => self.define(tool)?,
            "%" | "M95" | "FMAT" | "G90" | "G05" | "VER" | "ICI" | "ATC" | "DETECT" | "R" => {}
            "G91" => return Err(ReadError::incremental(self.line)),
            _ => self.image.skipped.push((self.line, line.to_owned())),
        }
        Ok(())
    }

    /// `T1C0.65`, also with feeds and speeds (`T01F200S100C0.65`).
    fn define(&mut self, text: &str) -> Result<(), ReadError> {
        let bad = || self.syntax(text);
        let digits = text[1..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(text.len(), |i| i + 1);
        let code: u32 = text[1..digits].parse().map_err(|_| bad())?;
        let Some(size) = text[digits..].split_once('C').map(|(_, s)| s) else {
            return Ok(());
        };
        let end = size
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(size.len());
        let diameter = self.unit.decimal(&size[..end]).ok_or_else(bad)?;
        self.tools.insert(code, (diameter, self.function.take()));
        Ok(())
    }

    fn body(&mut self, line: &str) -> Result<(), ReadError> {
        if let Some(tool) = line.strip_prefix('T') {
            self.lift();
            if line.contains('C') {
                self.define(line)?;
            }
            let end = tool.find(|c: char| !c.is_ascii_digit()).unwrap_or(tool.len());
            let code: u32 = tool[..end].parse().map_err(|_| self.syntax(line))?;
            self.tool = (code != 0).then_some(code);
            return Ok(());
        }
        let mut rest = line;
        if let Some(r) = rest.strip_prefix("G00") {
            self.lift();
            self.routing = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("G01") {
            self.routing = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("G05").or_else(|| rest.strip_prefix("G81")) {
            self.lift();
            self.routing = false;
            rest = r;
        }
        match rest {
            "" | "G90" => return Ok(()),
            "M15" => {
                self.route = Some(vec![self.at]);
                return Ok(());
            }
            "M16" | "M17" => {
                self.lift();
                return Ok(());
            }
            "M71" => {
                self.unit = Unit::Mm;
                return Ok(());
            }
            "M72" => {
                self.unit = Unit::Inch;
                return Ok(());
            }
            "G91" => return Err(ReadError::incremental(self.line)),
            _ => {}
        }
        if let Some(repeat) = rest.strip_prefix('R') {
            return self.repeat(repeat, line);
        }
        if !rest.starts_with(['X', 'Y']) {
            self.image.skipped.push((self.line, line.to_owned()));
            return Ok(());
        }
        let (first, second) = match rest.split_once("G85") {
            Some((a, b)) => (a, Some(b)),
            None => (rest, None),
        };
        self.at = self.point(first, self.at, line)?;
        if let Some(second) = second {
            let from = self.at;
            self.at = self.point(second, from, line)?;
            return self.push(vec![from, self.at], line);
        }
        if let Some(route) = &mut self.route {
            route.push(self.at);
            return Ok(());
        }
        if self.routing {
            return Ok(());
        }
        self.push(vec![self.at], line)
    }

    /// `R4X10`: four more holes, each 10 further.
    fn repeat(&mut self, text: &str, line: &str) -> Result<(), ReadError> {
        let end = text.find(['X', 'Y']).ok_or_else(|| self.syntax(line))?;
        let count: usize = text[..end].parse().map_err(|_| self.syntax(line))?;
        let step = self.point(&text[end..], Point2::new(Nm(0), Nm(0)), line)?;
        for _ in 0..count {
            self.at = self
                .at
                .checked_add(super::vec(step))
                .ok_or_else(|| ReadError::out_of_range(self.line))?;
            self.push(vec![self.at], line)?;
        }
        Ok(())
    }

    fn point(&self, text: &str, before: Point2, line: &str) -> Result<Point2, ReadError> {
        let mut out = before;
        let mut rest = text;
        while let Some(axis) = rest.chars().next() {
            let tail = &rest[axis.len_utf8()..];
            let end = tail
                .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
                .unwrap_or(tail.len());
            let value = self.number(&tail[..end]).ok_or_else(|| self.syntax(line))?;
            match axis {
                'X' => out.x = value,
                'Y' => out.y = value,
                _ => return Err(self.syntax(line)),
            }
            rest = &tail[end..];
        }
        Ok(out)
    }

    fn number(&self, text: &str) -> Option<Nm> {
        let nm = if text.contains('.') {
            self.unit.decimal(text)?
        } else {
            let mut value: i64 = text.parse().ok()?;
            if self.format.leading {
                let written = text.bytes().filter(u8::is_ascii_digit).count();
                let all = self.format.int + self.format.dec as usize;
                let missing = u32::try_from(all.saturating_sub(written)).ok()?;
                value = value.checked_mul(10_i64.checked_pow(missing)?)?;
            }
            self.unit.fixed(value, self.format.dec)?
        };
        (nm.0.abs() < 1 << 50).then_some(nm)
    }

    /// Ends the slot being routed.
    fn lift(&mut self) {
        if let Some(points) = self.route.take()
            && points.len() > 1
        {
            // Without a tool the header was wrong already; the slot has no width to draw.
            let _ = self.push(points, "M16");
        }
    }

    fn push(&mut self, points: Vec<Point2>, line: &str) -> Result<(), ReadError> {
        let (diameter, function) = self
            .tool
            .and_then(|t| self.tools.get(&t))
            .cloned()
            .ok_or_else(|| self.syntax(line))?;
        if self.image.objects.len() >= MAX_OBJECTS {
            return Err(ReadError::too_large(MAX_OBJECTS));
        }
        let geometry = match points.as_slice() {
            [center] => Geometry::Disk {
                center: *center,
                diameter,
            },
            _ => Geometry::Line {
                points,
                width: diameter,
            },
        };
        self.image.objects.push(ImageObject {
            geometry,
            attrs: ReadAttrs {
                function,
                ..ReadAttrs::default()
            },
        });
        Ok(())
    }
}
