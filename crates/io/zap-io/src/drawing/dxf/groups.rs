//! The groups of a DXF file: a code and a value, on two lines of text or in the binary form.

use std::borrow::Cow;

use zap_geom::drawing::{DrawingError, MAX_COORDINATE};

use super::super::{text, unreadable};

const BINARY: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\0";

pub(super) fn is_binary(bytes: &[u8]) -> bool {
    bytes.starts_with(BINARY)
}

#[derive(Clone, Debug, PartialEq)]
enum Value<'a> {
    Text(Cow<'a, str>),
    Real(f64),
    Int(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Group<'a> {
    pub code: i32,
    value: Value<'a>,
    /// The line, or the byte of a binary file, for messages.
    at: usize,
}

impl Group<'_> {
    pub fn text(&self) -> &str {
        match &self.value {
            Value::Text(text) => text,
            _ => "",
        }
    }

    pub fn is(&self, code: i32, text: &str) -> bool {
        self.code == code && self.text() == text
    }

    pub fn real(&self) -> Result<f64, DrawingError> {
        let value = match &self.value {
            Value::Text(text) => text.trim().parse().ok(),
            Value::Real(x) => Some(*x),
            Value::Int(i) => Some(*i as f64),
        };
        let sound = value.filter(|x: &f64| x.is_finite() && x.abs() <= MAX_COORDINATE);
        sound.ok_or_else(|| unreadable(format!("there is no usable number at {}", self.at)))
    }

    pub fn int(&self) -> Result<i64, DrawingError> {
        let value = match &self.value {
            Value::Text(text) => text.trim().parse().ok(),
            Value::Int(i) => Some(*i),
            Value::Real(_) => None,
        };
        value.ok_or_else(|| unreadable(format!("there is no whole number at {}", self.at)))
    }
}

enum Source<'a> {
    Text {
        lines: core::str::Lines<'a>,
        line: usize,
    },
    Binary {
        bytes: &'a [u8],
        at: usize,
        wide: bool,
    },
}

pub(super) struct Groups<'a> {
    source: Source<'a>,
    ahead: Option<Group<'a>>,
}

/// The text of a file with its byte order mark gone.
pub(super) fn decoded(bytes: &[u8]) -> String {
    text(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
}

impl<'a> Groups<'a> {
    pub fn text(text: &'a str) -> Groups<'a> {
        Groups {
            source: Source::Text {
                lines: text.lines(),
                line: 0,
            },
            ahead: None,
        }
    }

    pub fn binary(bytes: &'a [u8]) -> Groups<'a> {
        // Codes have one byte up to release 12 and two after it: the first group is `0 SECTION`.
        let wide = bytes.get(BINARY.len() + 1) == Some(&0);
        Groups {
            source: Source::Binary {
                bytes,
                at: BINARY.len(),
                wide,
            },
            ahead: None,
        }
    }

    pub fn peek(&mut self) -> Result<&Group<'a>, DrawingError> {
        if self.ahead.is_none() {
            self.ahead = Some(self.read()?);
        }
        self.ahead.as_ref().ok_or_else(ended)
    }

    pub fn next(&mut self) -> Result<Group<'a>, DrawingError> {
        match self.ahead.take() {
            Some(group) => Ok(group),
            None => self.read(),
        }
    }

    fn read(&mut self) -> Result<Group<'a>, DrawingError> {
        match &mut self.source {
            Source::Text { lines, line } => {
                let code = lines.next().ok_or_else(ended)?;
                *line += 2;
                let code = code
                    .trim()
                    .parse()
                    .map_err(|_| unreadable(format!("there is no group code in line {}", *line - 1)))?;
                let value = lines.next().ok_or_else(ended)?;
                Ok(Group {
                    code,
                    value: Value::Text(unescaped(value.trim())),
                    at: *line,
                })
            }
            Source::Binary { bytes, at, wide } => binary(bytes, at, *wide),
        }
    }
}

fn ended() -> DrawingError {
    unreadable("the file ends too early: it has no `EOF`")
}

/// `\U+00E4` is how files before 2007 write a character outside of their code page.
fn unescaped(value: &str) -> Cow<'_, str> {
    if !value.contains("\\U+") {
        return Cow::Borrowed(value);
    }
    let mut parts = value.split("\\U+");
    let mut out = parts.next().unwrap_or("").to_owned();
    for part in parts {
        let code = part.get(..4).and_then(|hex| u32::from_str_radix(hex, 16).ok());
        match code.and_then(char::from_u32) {
            Some(c) => {
                out.push(c);
                out.push_str(&part[4..]);
            }
            None => {
                out.push_str("\\U+");
                out.push_str(part);
            }
        }
    }
    Cow::Owned(out)
}

fn binary<'a>(bytes: &'a [u8], at: &mut usize, wide: bool) -> Result<Group<'a>, DrawingError> {
    let begin = *at;
    fn take<const N: usize>(bytes: &[u8], at: &mut usize) -> Result<[u8; N], DrawingError> {
        let found = bytes.get(*at..*at + N).and_then(|b| b.try_into().ok());
        *at += N;
        found.ok_or_else(ended)
    }
    let code = if wide {
        i32::from(i16::from_le_bytes(take(bytes, at)?))
    } else {
        match take::<1>(bytes, at)?[0] {
            255 => i32::from(i16::from_le_bytes(take(bytes, at)?)),
            code => i32::from(code),
        }
    };
    let value = match code {
        10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => {
            Value::Real(f64::from_le_bytes(take(bytes, at)?))
        }
        60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 | 1060..=1070 => {
            Value::Int(i64::from(i16::from_le_bytes(take(bytes, at)?)))
        }
        90..=99 | 420..=429 | 440..=459 | 1071 => Value::Int(i64::from(i32::from_le_bytes(take(bytes, at)?))),
        160..=169 => Value::Int(i64::from_le_bytes(take(bytes, at)?)),
        290..=299 => Value::Int(i64::from(take::<1>(bytes, at)?[0])),
        310..=319 | 1004 => {
            let length = usize::from(take::<1>(bytes, at)?[0]);
            *at += length;
            Value::Text(Cow::Borrowed(""))
        }
        _ => {
            let rest = bytes.get(*at..).ok_or_else(ended)?;
            let length = rest.iter().position(|b| *b == 0).ok_or_else(ended)?;
            *at += length + 1;
            let raw = text(&rest[..length]);
            Value::Text(Cow::Owned(unescaped(raw.trim()).into_owned()))
        }
    };
    Ok(Group {
        code,
        value,
        at: begin,
    })
}
