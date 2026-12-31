//! What Altium's documents are made of: records of text, `|NAME=VALUE|..`, and blocks of bytes, with the units of both.

use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm};

use crate::altium::error::AltiumError;

#[cfg(test)]
mod tests;

/// A length or place as Altium keeps it: in 1/10000 mil, which are 2.54 nm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Units(pub i64);

impl Units {
    /// The nearest nanometer.
    pub fn nm(self) -> Nm {
        let n = self.0.saturating_mul(254);
        Nm((n + n.signum() * 50) / 100)
    }
}

/// A record of text. Names are in upper case; of a name that comes twice the last counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record(BTreeMap<String, String>);

impl Record {
    /// A record of fields that a file has as bytes; their names in upper case.
    pub fn of<const N: usize>(fields: [(&str, String); N]) -> Record {
        Record(fields.map(|(name, value)| (name.to_owned(), value)).into())
    }

    pub fn parse(bytes: &[u8]) -> Record {
        let mut out = BTreeMap::new();
        let mut wide = Vec::new();
        for field in bytes.split(|b| *b == b'|') {
            let field: &[u8] = field.strip_suffix(b"\0").unwrap_or(field);
            let Some(at) = field.iter().position(|b| *b == b'=') else {
                continue;
            };
            let name = decode(&field[..at]).trim().to_ascii_uppercase();
            let value = decode(&field[at + 1..])
                .trim_end_matches(['\r', '\n', '\0'])
                .to_owned();
            // The same text once more, for what the code page does not have.
            if let Some(name) = name.strip_prefix("%UTF8%") {
                wide.push((name.to_owned(), value));
            } else if let Some(name) = name.strip_prefix("UNICODE__") {
                let units: Vec<u16> = value.split(',').filter_map(|n| n.trim().parse().ok()).collect();
                wide.push((name.to_owned(), String::from_utf16_lossy(&units)));
            } else {
                out.insert(name, value);
            }
        }
        out.extend(wide);
        Record(out)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// The text of a field, empty where there is none.
    pub fn text(&self, name: &str) -> &str {
        self.get(name).unwrap_or("")
    }

    pub fn int(&self, name: &str) -> i64 {
        self.get(name).and_then(|v| v.trim().parse().ok()).unwrap_or(0)
    }

    pub fn is_set(&self, name: &str) -> bool {
        matches!(self.text(name).trim(), "T" | "TRUE" | "True" | "true" | "1")
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// A place in a schematic: a whole number of 10 mil and a fraction in 1/100000 of that.
    pub fn grid(&self, name: &str) -> Units {
        let whole = self.int(name).saturating_mul(100_000);
        Units(whole.saturating_add(self.int(&format!("{name}_FRAC"))))
    }

    /// A length in a board: `39.3701mil`.
    pub fn length(&self, name: &str) -> Option<Units> {
        let text = self.get(name)?.trim();
        let text = text.strip_suffix("mil").unwrap_or(text);
        decimal(text, 4).map(Units)
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.get(name)?.trim().replace(',', ".").parse().ok()
    }

    pub fn angle(&self, name: &str) -> Angle {
        angle(self.number(name).unwrap_or(0.0))
    }
}

/// An angle in degrees, to the millionth.
pub fn angle(degrees: f64) -> Angle {
    let micro = zap_base::num::round::round_f64_to_i64(degrees * 1e6).unwrap_or(0);
    Angle(micro).normalized()
}

/// A decimal number times ten to the `places`, rounded; the comma of some countries is a point, too.
fn decimal(text: &str, places: u32) -> Option<i64> {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text),
    };
    let (whole, part) = digits.split_once(['.', ',']).unwrap_or((digits, ""));
    if !whole.bytes().chain(part.bytes()).all(|b| b.is_ascii_digit()) || digits.is_empty() {
        let value: f64 = text.replace(',', ".").parse().ok()?;
        return zap_base::num::round::round_f64_to_i64(value * 10f64.powi(places.try_into().ok()?));
    }
    let mut out: i64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let mut rest = part.bytes();
    for _ in 0..places {
        let digit = rest.next().map_or(0, |b| i64::from(b - b'0'));
        out = out.checked_mul(10)?.checked_add(digit)?;
    }
    if rest.next().is_some_and(|b| b >= b'5') {
        out += 1;
    }
    Some(sign * out)
}

/// The characters 0x80 to 0x9F of Windows-1252.
const WINDOWS: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}',
    '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/// New files are in UTF-8, old ones in the code page of the machine, which is nearly always Windows-1252.
pub fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes
            .iter()
            .map(|b| match b {
                0x80..=0x9F => WINDOWS[usize::from(b - 0x80)],
                b => char::from(*b),
            })
            .collect(),
    }
}

/// Reads the bytes of a stream in order.
#[derive(Clone, Debug)]
pub struct Reader<'b> {
    stream: &'b str,
    bytes: &'b [u8],
    at: usize,
}

impl<'b> Reader<'b> {
    pub fn new(stream: &'b str, bytes: &'b [u8]) -> Reader<'b> {
        Reader { stream, bytes, at: 0 }
    }

    pub fn is_done(&self) -> bool {
        self.at >= self.bytes.len()
    }

    pub fn take(&mut self, count: usize) -> Result<&'b [u8], AltiumError> {
        let end = self.at.checked_add(count);
        let found = end.and_then(|end| self.bytes.get(self.at..end));
        let found = found.ok_or_else(|| AltiumError::record(self.stream.to_owned(), self.at))?;
        self.at += count;
        Ok(found)
    }

    pub fn u8(&mut self) -> Result<u8, AltiumError> {
        Ok(self.take(1)?[0])
    }

    pub fn i16(&mut self) -> Result<i16, AltiumError> {
        let bytes = self.take(2)?;
        Ok(i16::from_le_bytes([bytes[0], bytes[1]]))
    }

    pub fn u32(&mut self) -> Result<u32, AltiumError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// A text with its length in one byte before it.
    pub fn short_text(&mut self) -> Result<String, AltiumError> {
        let length = usize::from(self.u8()?);
        Ok(decode(self.take(length)?))
    }

    /// A block: its length in three bytes, a byte with flags, and as many bytes.
    pub fn block(&mut self) -> Result<Block<'b>, AltiumError> {
        Ok(self.flagged()?.1)
    }

    /// A block and its flags: 1 is a pin of a library, which is no text.
    pub fn flagged(&mut self) -> Result<(u8, Block<'b>), AltiumError> {
        let head = self.take(4)?;
        let length = u32::from_le_bytes([head[0], head[1], head[2], 0]);
        Ok((head[3], Block(self.take(length as usize)?)))
    }

    /// The records of text in the rest of the stream, with `lead` bytes before each.
    pub fn records(mut self, lead: usize) -> Result<Vec<Record>, AltiumError> {
        let mut out = Vec::new();
        while !self.is_done() {
            self.take(lead)?;
            out.push(Record::parse(self.block()?.0));
        }
        Ok(out)
    }
}

/// Fields at fixed places. Old files have shorter blocks: a field past the end is `None`.
#[derive(Clone, Copy, Debug)]
pub struct Block<'b>(pub &'b [u8]);

impl<'b> Block<'b> {
    fn array<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.0.get(at..at.checked_add(N)?)?.try_into().ok()
    }

    pub fn u8(&self, at: usize) -> Option<u8> {
        self.0.get(at).copied()
    }

    pub fn u16(&self, at: usize) -> Option<u16> {
        self.array(at).map(u16::from_le_bytes)
    }

    pub fn u32(&self, at: usize) -> Option<u32> {
        self.array(at).map(u32::from_le_bytes)
    }

    pub fn units(&self, at: usize) -> Option<Units> {
        self.array(at).map(|b| Units(i64::from(i32::from_le_bytes(b))))
    }

    pub fn f64(&self, at: usize) -> Option<f64> {
        self.array(at).map(f64::from_le_bytes).filter(|v| v.is_finite())
    }

    pub fn angle(&self, at: usize) -> Option<Angle> {
        self.f64(at).map(angle)
    }

    /// A text with its length in the first byte.
    pub fn short_text(&self) -> String {
        let length = usize::from(self.u8(0).unwrap_or(0));
        decode(self.0.get(1..).map_or(&[][..], |b| &b[..length.min(b.len())]))
    }

    pub fn after(&self, at: usize) -> Block<'b> {
        Block(self.0.get(at..).unwrap_or(&[]))
    }
}
