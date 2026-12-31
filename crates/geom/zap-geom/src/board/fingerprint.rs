//! Fingerprints for the board pipeline: a 128-bit FNV-1a, the same on every platform, over bytes and `Debug` text
//! without its source spans. Spans only place diagnostics; an edit that changes the length of an earlier line moves
//! every span after it, and a key that saw them would miss on every value edit. What a board reads from a design is in
//! [`super::content`], which is faster and lives as long as the process.

use std::fmt::{self, Debug, Write};

use zap_base::diag::without_spans;

#[cfg(test)]
mod tests;

const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

/// An incremental FNV-1a 128 with a span-blind [`Debug`] input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fingerprint {
    state: u128,
}

impl Default for Fingerprint {
    fn default() -> Fingerprint {
        Fingerprint::new()
    }
}

impl Fingerprint {
    pub const fn new() -> Fingerprint {
        Fingerprint { state: OFFSET }
    }

    pub fn write(&mut self, bytes: &[u8]) -> &mut Fingerprint {
        for byte in bytes {
            self.state ^= u128::from(*byte);
            self.state = self.state.wrapping_mul(PRIME);
        }
        self
    }

    /// `bytes` and a separator byte (0xFF, never in UTF-8), so `["ab", "c"]` and `["a", "bc"]` differ.
    pub fn part(&mut self, bytes: &[u8]) -> &mut Fingerprint {
        self.write(bytes).write(&[0xff])
    }

    /// The `Debug` text of `value` with every source span ([`zap_base::diag::Span`]) left out, then a separator.
    pub fn debug(&mut self, value: &dyn Debug) -> &mut Fingerprint {
        // Writing into a hash never fails.
        let _ = without_spans(|| write!(Text(self), "{value:?}"));
        self.write(&[0xff])
    }

    pub fn finish(&self) -> u128 {
        self.state
    }
}

/// Feeds text into a fingerprint.
struct Text<'a>(&'a mut Fingerprint);

impl Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.0.write(s.as_bytes());
        Ok(())
    }
}
