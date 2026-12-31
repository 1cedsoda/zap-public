//! CBOR in the core deterministic encoding (RFC 8949, section 4.2.1), as far as the ABI uses it: no byte strings
//! outside bignums, no `undefined`, no simple values, tag 30 besides the bignum tags.

use core::cmp::Ordering;

use super::AbiError;

/// How deep arrays, maps and tags may nest.
pub const MAX_DEPTH: usize = 64;

/// The tag of a rational number, `[numerator, denominator]` (30 in the IANA registry of CBOR tags).
const TAG_RATIONAL: u64 = 30;
const TAG_POSITIVE_BIGNUM: u64 = 2;
const TAG_NEGATIVE_BIGNUM: u64 = 3;

/// A whole number of any size.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Int {
    /// The number is `-1 - magnitude`, as in CBOR, so there is no negative zero.
    negative: bool,
    /// Big-endian, without leading zeros.
    magnitude: Vec<u8>,
}

impl Int {
    /// `magnitude` in big-endian order, or `-1 - magnitude` if `negative`.
    pub fn from_magnitude(negative: bool, magnitude: &[u8]) -> Int {
        let zeros = magnitude.iter().take_while(|b| **b == 0).count();
        Int {
            negative,
            magnitude: magnitude[zeros..].to_vec(),
        }
    }

    pub fn is_negative(&self) -> bool {
        self.negative
    }

    /// See [`Int::from_magnitude`].
    pub fn magnitude(&self) -> &[u8] {
        &self.magnitude
    }

    pub fn to_i128(&self) -> Option<i128> {
        let mut bytes = [0u8; 16];
        let at = bytes.len().checked_sub(self.magnitude.len())?;
        bytes[at..].copy_from_slice(&self.magnitude);
        let magnitude = i128::try_from(u128::from_be_bytes(bytes)).ok()?;
        Some(if self.negative { -1 - magnitude } else { magnitude })
    }

    pub fn to_i64(&self) -> Option<i64> {
        i64::try_from(self.to_i128()?).ok()
    }

    fn small(&self) -> Option<u64> {
        let mut bytes = [0u8; 8];
        let at = bytes.len().checked_sub(self.magnitude.len())?;
        bytes[at..].copy_from_slice(&self.magnitude);
        Some(u64::from_be_bytes(bytes))
    }
}

impl From<i128> for Int {
    fn from(n: i128) -> Int {
        let magnitude = if n < 0 { -1 - n } else { n };
        Int::from_magnitude(n < 0, &magnitude.to_be_bytes())
    }
}
impl From<i64> for Int {
    fn from(n: i64) -> Int {
        Int::from(i128::from(n))
    }
}

/// A CBOR item.
#[derive(Clone, Debug)]
pub enum Cbor {
    Null,
    Bool(bool),
    Int(Int),
    Float(f64),
    Text(String),
    Array(Vec<Cbor>),
    /// In any order; the encoding sorts them. Two entries with one key cannot be written.
    Map(Vec<(Cbor, Cbor)>),
    /// Tag 30: numerator and denominator.
    Rational(Int, Int),
}

/// By the encoding, so maps are equal in any order and floats by their value (all NaNs are one).
impl PartialEq for Cbor {
    fn eq(&self, other: &Cbor) -> bool {
        self.to_bytes() == other.to_bytes()
    }
}
impl Eq for Cbor {}

impl Cbor {
    pub fn text(text: impl Into<String>) -> Cbor {
        Cbor::Text(text.into())
    }

    /// A map with names as keys.
    pub fn map<K: Into<String>>(entries: impl IntoIterator<Item = (K, Cbor)>) -> Cbor {
        Cbor::Map(
            entries
                .into_iter()
                .map(|(name, value)| (Cbor::text(name), value))
                .collect(),
        )
    }

    /// What an item is, for messages.
    pub fn what(&self) -> &'static str {
        match self {
            Cbor::Null => "nothing",
            Cbor::Bool(_) => "a Bool",
            Cbor::Int(_) => "a whole number",
            Cbor::Float(_) => "a float",
            Cbor::Text(_) => "a text",
            Cbor::Array(_) => "an array",
            Cbor::Map(_) => "a map",
            Cbor::Rational(..) => "an exact number",
        }
    }

    /// The deterministic encoding. Of map entries with one key the last is kept.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write(self, &mut out);
        out
    }

    /// The one item `bytes` encode. Anything but its deterministic encoding is [`AbiError::malformed`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Cbor, AbiError> {
        let mut reader = Reader { bytes, at: 0 };
        let item = reader.item(MAX_DEPTH)?;
        if reader.at != bytes.len() {
            return Err(reader.malformed("more bytes follow the value"));
        }
        Ok(item)
    }
}

fn head(major: u8, argument: u64, out: &mut Vec<u8>) {
    let major = major << 5;
    // The shortest form that holds the argument.
    if let Ok(small) = u8::try_from(argument) {
        if small < 24 {
            out.push(major | small);
        } else {
            out.extend([major | 24, small]);
        }
    } else if let Ok(n) = u16::try_from(argument) {
        out.push(major | 25);
        out.extend(n.to_be_bytes());
    } else if let Ok(n) = u32::try_from(argument) {
        out.push(major | 26);
        out.extend(n.to_be_bytes());
    } else {
        out.push(major | 27);
        out.extend(argument.to_be_bytes());
    }
}

fn write_int(n: &Int, out: &mut Vec<u8>) {
    match n.small() {
        Some(small) => head(u8::from(n.negative), small, out),
        None => {
            head(6, TAG_POSITIVE_BIGNUM + u64::from(n.negative), out);
            head(2, n.magnitude.len() as u64, out);
            out.extend(&n.magnitude);
        }
    }
}

fn write_float(x: f64, out: &mut Vec<u8>) {
    if x.is_nan() {
        out.extend([0xf9, 0x7e, 0x00]);
        return;
    }
    let single = x as f32;
    if f64::from(single).to_bits() != x.to_bits() {
        out.push(0xfb);
        out.extend(x.to_bits().to_be_bytes());
    } else if let Some(half) = to_half(single) {
        out.push(0xf9);
        out.extend(half.to_be_bytes());
    } else {
        out.push(0xfa);
        out.extend(single.to_bits().to_be_bytes());
    }
}

/// The half-precision float equal to `x`, which is not NaN.
fn to_half(x: f32) -> Option<u16> {
    let bits = x.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32 - 127;
    let mantissa = bits & 0x007f_ffff;
    let half = match exponent {
        128 => 0x7c00,
        -14..=15 if mantissa & 0x1fff == 0 => (((exponent + 15) as u16) << 10) | (mantissa >> 13) as u16,
        // A subnormal half: `mantissa * 2^-24` with the leading one written out.
        -24..=-15 => {
            let full = mantissa | 0x0080_0000;
            let shift = (-1 - exponent) as u32;
            if full.trailing_zeros() < shift {
                return None;
            }
            (full >> shift) as u16
        }
        -127 if mantissa == 0 => 0,
        _ => return None,
    };
    Some(sign | half)
}

fn from_half(half: u16) -> f64 {
    let sign = if half & 0x8000 == 0 { 1.0 } else { -1.0 };
    let mantissa = f64::from(half & 0x03ff);
    match (half >> 10) & 0x1f {
        0 => sign * mantissa / 16_777_216.0,
        31 if half & 0x03ff == 0 => sign * f64::INFINITY,
        31 => f64::NAN,
        exponent => {
            // `(1024 + mantissa) * 2^(exponent - 25)`, both factors exact.
            let scale = f64::from(1u32 << exponent) / 33_554_432.0;
            sign * (1024.0 + mantissa) * scale
        }
    }
}

fn write(item: &Cbor, out: &mut Vec<u8>) {
    match item {
        Cbor::Null => out.push(0xf6),
        Cbor::Bool(false) => out.push(0xf4),
        Cbor::Bool(true) => out.push(0xf5),
        Cbor::Int(n) => write_int(n, out),
        Cbor::Float(x) => write_float(*x, out),
        Cbor::Text(text) => {
            head(3, text.len() as u64, out);
            out.extend(text.as_bytes());
        }
        Cbor::Array(items) => {
            head(4, items.len() as u64, out);
            for item in items {
                write(item, out);
            }
        }
        Cbor::Map(entries) => {
            let sorted: std::collections::BTreeMap<Vec<u8>, &Cbor> =
                entries.iter().map(|(k, v)| (k.to_bytes(), v)).collect();
            head(5, sorted.len() as u64, out);
            for (key, value) in sorted {
                out.extend(key);
                write(value, out);
            }
        }
        Cbor::Rational(num, den) => {
            head(6, TAG_RATIONAL, out);
            head(4, 2, out);
            write_int(num, out);
            write_int(den, out);
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn malformed(&self, reason: &'static str) -> AbiError {
        AbiError::malformed(self.at, reason)
    }

    fn take(&mut self, len: u64) -> Result<&'a [u8], AbiError> {
        let rest = &self.bytes[self.at..];
        match usize::try_from(len).ok().and_then(|len| rest.get(..len)) {
            Some(taken) => {
                self.at += taken.len();
                Ok(taken)
            }
            None => Err(self.malformed("the bytes end within a value")),
        }
    }

    fn unsigned(&mut self, len: u64) -> Result<u64, AbiError> {
        Ok(self.take(len)?.iter().fold(0, |n, b| (n << 8) | u64::from(*b)))
    }

    /// The major type and the argument, whose length must be the shortest. Not for major type 7.
    fn head(&mut self) -> Result<(u8, u64), AbiError> {
        let start = self.at;
        let first = self.unsigned(1)? as u8;
        let (major, info) = (first >> 5, first & 0x1f);
        let (argument, least) = match info {
            0..=23 => (u64::from(info), 0),
            24 => (self.unsigned(1)?, 24),
            25 => (self.unsigned(2)?, 1 << 8),
            26 => (self.unsigned(4)?, 1 << 16),
            27 => (self.unsigned(8)?, 1 << 32),
            31 => return Err(AbiError::malformed(start, "a value of indefinite length")),
            _ => return Err(AbiError::malformed(start, "a reserved head")),
        };
        if argument < least {
            return Err(AbiError::malformed(start, "a number is not in its shortest form"));
        }
        Ok((major, argument))
    }

    fn item(&mut self, depth: usize) -> Result<Cbor, AbiError> {
        let start = self.at;
        let Some(first) = self.bytes.get(start) else {
            return Err(self.malformed("the bytes end within a value"));
        };
        if first >> 5 == 7 {
            return self.simple();
        }
        let (major, argument) = self.head()?;
        if major >= 4 && depth == 0 {
            return Err(AbiError::malformed(start, "the values are nested too deeply"));
        }
        match major {
            0 | 1 => Ok(Cbor::Int(Int::from_magnitude(
                major == 1,
                &argument.to_be_bytes(),
            ))),
            3 => match std::str::from_utf8(self.take(argument)?) {
                Ok(text) => Ok(Cbor::text(text)),
                Err(_) => Err(AbiError::malformed(start, "a text is not UTF-8")),
            },
            4 => {
                // No allocation by the stated length: every item has at least one byte.
                let mut items = Vec::new();
                for _ in 0..argument {
                    items.push(self.item(depth - 1)?);
                }
                Ok(Cbor::Array(items))
            }
            5 => self.map(argument, depth - 1),
            6 => self.tagged(start, argument),
            _ => Err(AbiError::malformed(start, "a byte string")),
        }
    }

    fn simple(&mut self) -> Result<Cbor, AbiError> {
        let start = self.at;
        let x = match self.unsigned(1)? as u8 {
            0xf4 => return Ok(Cbor::Bool(false)),
            0xf5 => return Ok(Cbor::Bool(true)),
            0xf6 => return Ok(Cbor::Null),
            0xf9 => from_half(self.unsigned(2)? as u16),
            0xfa => f64::from(f32::from_bits(self.unsigned(4)? as u32)),
            0xfb => f64::from_bits(self.unsigned(8)?),
            _ => return Err(AbiError::malformed(start, "an unknown simple value")),
        };
        let item = Cbor::Float(x);
        if item.to_bytes() != self.bytes[start..self.at] {
            return Err(AbiError::malformed(start, "a float is not in its shortest form"));
        }
        Ok(item)
    }

    fn map(&mut self, len: u64, depth: usize) -> Result<Cbor, AbiError> {
        let mut entries = Vec::new();
        let mut last: Option<&[u8]> = None;
        for _ in 0..len {
            let start = self.at;
            let key = self.item(depth)?;
            let bytes = &self.bytes[start..self.at];
            match last.map_or(Ordering::Less, |last| last.cmp(bytes)) {
                Ordering::Less => last = Some(bytes),
                Ordering::Equal => return Err(AbiError::malformed(start, "a key occurs twice")),
                Ordering::Greater => return Err(AbiError::malformed(start, "the keys are not sorted")),
            }
            entries.push((key, self.item(depth)?));
        }
        Ok(Cbor::Map(entries))
    }

    /// The value of the tag at `start`.
    fn tagged(&mut self, start: usize, tag: u64) -> Result<Cbor, AbiError> {
        match tag {
            TAG_POSITIVE_BIGNUM | TAG_NEGATIVE_BIGNUM => {
                self.bignum(start, tag == TAG_NEGATIVE_BIGNUM).map(Cbor::Int)
            }
            TAG_RATIONAL => {
                if self.head()? != (4, 2) {
                    return Err(AbiError::malformed(start, "an exact number is not a pair"));
                }
                Ok(Cbor::Rational(self.int()?, self.int()?))
            }
            _ => Err(AbiError::malformed(start, "an unknown tag")),
        }
    }

    fn bignum(&mut self, start: usize, negative: bool) -> Result<Int, AbiError> {
        let (major, len) = self.head()?;
        if major != 2 {
            return Err(AbiError::malformed(start, "a big number is not a byte string"));
        }
        let magnitude = self.take(len)?;
        if magnitude.len() <= 8 || magnitude[0] == 0 {
            return Err(AbiError::malformed(start, "a number is not in its shortest form"));
        }
        Ok(Int::from_magnitude(negative, magnitude))
    }

    fn int(&mut self) -> Result<Int, AbiError> {
        let start = self.at;
        match self.head()? {
            (major @ (0 | 1), n) => Ok(Int::from_magnitude(major == 1, &n.to_be_bytes())),
            (6, TAG_POSITIVE_BIGNUM) => self.bignum(start, false),
            (6, TAG_NEGATIVE_BIGNUM) => self.bignum(start, true),
            _ => Err(AbiError::malformed(start, "an exact number of something else")),
        }
    }
}
