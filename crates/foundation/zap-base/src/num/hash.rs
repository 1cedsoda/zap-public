//! The stable hash of ZapDesigner: 64-bit FNV-1a. Pick ids, mesh ids and hashed test references are stored
//! or compared across runs and platforms, so the function is fixed here once and must never change: start at
//! the offset basis `0xcbf29ce484222325`, for each byte xor it in, then multiply by the prime
//! `0x100000001b3` (wrapping). Not for hash tables of untrusted input (no seed) and not cryptographic.

#[cfg(test)]
mod tests;

/// The FNV-1a 64 offset basis.
pub const FNV1A64_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// The FNV-1a 64 prime.
pub const FNV1A64_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Separates the parts in [`fnv1a64_parts`] and [`Fnv1a64::part`]: `0xFF` never occurs in UTF-8, so for
/// text parts `["ab", "c"]` and `["a", "bc"]` hash differently.
pub const PART_SEPARATOR: u8 = 0xff;

/// FNV-1a 64 of `bytes`.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = Fnv1a64::new();
    h.write(bytes);
    h.finish()
}

/// FNV-1a 64 of the parts with [`PART_SEPARATOR`] after each part, for ids built from several fields
/// (`fnv1a64_parts([b"pad".as_slice(), path.as_bytes()])`).
pub fn fnv1a64_parts<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> u64 {
    let mut h = Fnv1a64::new();
    for part in parts {
        h.part(part);
    }
    h.finish()
}

/// An incremental FNV-1a 64; `write` calls concatenate (`write(a); write(b)` equals `write(a ++ b)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fnv1a64 {
    state: u64,
}

impl Default for Fnv1a64 {
    fn default() -> Fnv1a64 {
        Fnv1a64::new()
    }
}

impl Fnv1a64 {
    pub const fn new() -> Fnv1a64 {
        Fnv1a64 {
            state: FNV1A64_OFFSET,
        }
    }

    pub fn write(&mut self, bytes: &[u8]) -> &mut Fnv1a64 {
        for byte in bytes {
            self.byte(*byte);
        }
        self
    }

    pub fn byte(&mut self, byte: u8) -> &mut Fnv1a64 {
        self.state ^= u64::from(byte);
        self.state = self.state.wrapping_mul(FNV1A64_PRIME);
        self
    }

    /// `bytes` followed by [`PART_SEPARATOR`].
    pub fn part(&mut self, bytes: &[u8]) -> &mut Fnv1a64 {
        self.write(bytes).byte(PART_SEPARATOR)
    }

    /// The little-endian bytes of `value` (fixed width, so no separator is needed).
    pub fn i64(&mut self, value: i64) -> &mut Fnv1a64 {
        self.write(&value.to_le_bytes())
    }

    pub fn finish(&self) -> u64 {
        self.state
    }
}

impl core::hash::Hasher for Fnv1a64 {
    fn finish(&self) -> u64 {
        self.state
    }
    fn write(&mut self, bytes: &[u8]) {
        Fnv1a64::write(self, bytes);
    }
}
