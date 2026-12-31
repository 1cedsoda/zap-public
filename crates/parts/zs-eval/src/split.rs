//! Which documents may be looked at while tuning. The split hangs on the manufacturer and the base
//! part number only, so a new document of a known part, a renamed file or a larger set never moves a
//! part from one side to the other.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use zs_model::Hash;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    Dev,
    HeldOut,
}

const HELD_OUT_PERCENT: u32 = 30;

/// A stable number for ordering and splitting.
pub fn stable(text: &str) -> u32 {
    u32::from_str_radix(&Hash::of(text.as_bytes()).hex()[..8], 16).expect("hex digits")
}

pub fn split(manufacturer: &str, base: &str) -> Split {
    if stable(&format!("{manufacturer}|{base}")) % 100 < HELD_OUT_PERCENT {
        Split::HeldOut
    } else {
        Split::Dev
    }
}

/// The part number without its variant: `AP2112K-3.3` and `AP2112M-1.8` are `AP2112`, `STM32F103C8T6`
/// is `STM32F103`. Siblings share a datasheet, so they must land on the same side.
pub fn base(mpn: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| Regex::new(r"^\d{0,2}[A-Z]{1,8}\d+(?:[A-Z]{1,3}\d{2,})?").expect("valid regex"));
    let up: String = mpn
        .to_uppercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    match re.find(&up) {
        Some(m) if m.len() >= 4 => m.as_str().to_owned(),
        _ => zs_identity::base_mpn(&up),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_share_a_base() {
        for (mpn, want) in [
            ("AP2112K-3.3TRG1", "AP2112"),
            ("STM32F103C8T6", "STM32F103"),
            ("74LVC1G00GW", "74LVC1G00"),
            ("2N7002LT1G", "2N7002"),
            ("NE555D", "NE555"),
            ("ATmega328P-A", "ATMEGA328"),
        ] {
            assert_eq!(base(mpn), want);
        }
    }

    /// Committed numbers depend on this assignment: a change here invalidates them.
    #[test]
    fn the_split_is_pinned() {
        assert_eq!(split("ti", "NE555"), split("ti", &base("NE555P")));
        let held = (0..10_000)
            .filter(|i| split("m", &format!("P{i}")) == Split::HeldOut)
            .count();
        assert!((2_800..3_200).contains(&held), "{held}");
        assert_eq!(split("ti", "NE555"), Split::HeldOut);
        assert_eq!(split("ti", "TPS563201"), Split::Dev);
        assert_eq!(split("nxp", "LPC1224"), Split::Dev);
        assert_eq!(stable(""), 0xe3b0_c442);
    }
}
