//! Which symbols of the library name a part of a maker. The library has no field for the maker; the site its
//! datasheet lies on is taken for it, and only if it is a maker's own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;
use zs_identity::mpn;

/// Libraries whose symbols stand for a function or a series that many make: the datasheet is an example.
const GENERIC: &[&str] = &[
    "4xxx",
    "4xxx_IEEE",
    "74xGxx",
    "74xx",
    "74xx_IEEE",
    "Auxiliary_Items",
    "Connector",
    "Connector_Generic",
    "Connector_Generic_MountingPin",
    "Connector_Generic_Shielded",
    "Device",
    "Graphic",
    "Jumper",
    "Mechanical",
    "Simulation_SPICE",
    "Switch",
    "power",
];

/// Brands whose parts another maker sells today, as the key of a part has it.
const OWNERS: &[(&str, &str)] = &[
    ("atmel", "microchip"),
    ("fairchild", "onsemi"),
    ("infineon-irf", "infineon"),
    ("linear", "analog-devices"),
    ("maxim", "analog-devices"),
    ("national", "ti"),
    ("nxp-freescale", "nxp"),
];

fn hosts() -> &'static BTreeMap<String, String> {
    static HOSTS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    HOSTS.get_or_init(|| {
        toml::from_str(include_str!(
            "../../../../../../parts/data/eval/manufacturers.toml"
        ))
        .expect("the hosts of makers parse")
    })
}

/// The slug of the maker on whose site a document lies; `None` for distributors, archives and unknown sites.
pub fn maker_of(url: &str) -> Option<&'static str> {
    let host = url.split_once("://")?.1.split(['/', ':', '?']).next()?;
    let host = host.to_lowercase();
    let mut rest = host.as_str();
    let slug = loop {
        if let Some(slug) = hosts().get(rest) {
            break slug.as_str();
        }
        rest = rest.split_once('.')?.1;
    };
    Some(
        OWNERS
            .iter()
            .find(|(brand, _)| *brand == slug)
            .map_or(slug, |o| o.1),
    )
}

/// The name of a maker as text; its slug is the slug of the maker again.
pub fn maker_name(slug: &str) -> String {
    let word = |w: &str| {
        if w.len() <= 3 {
            return w.to_uppercase();
        }
        let (first, rest) = w.split_at(1);
        format!("{}{rest}", first.to_uppercase())
    };
    match slug {
        "onsemi" | "u-blox" => slug.to_owned(),
        _ => slug.split('-').map(word).collect::<Vec<_>>().join(" "),
    }
}

/// Whether a symbol's name is a number and not a pattern for several: `MAX9715xTE+` and `STM32F103C8Tx` leave
/// letters open. An `x` before a small letter belongs to the name, as in `ATxmega128A1`.
pub fn is_number(library: &str, name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    let open = chars
        .iter()
        .enumerate()
        .any(|(i, c)| *c == 'x' && !chars.get(i + 1).is_some_and(char::is_ascii_lowercase));
    let twice = name.contains("xx");
    !GENERIC.contains(&library)
        && chars.len() >= 5
        && chars.iter().any(char::is_ascii_digit)
        && chars.iter().any(char::is_ascii_alphabetic)
        && !open
        && !twice
        && !name.contains(['_', ' ', '*'])
}

/// The numbers a store knows, to be asked by the beginning.
pub struct Known(BTreeSet<String>);

impl Known {
    pub fn new(numbers: &[String]) -> Known {
        Known(numbers.iter().map(|n| mpn(n)).collect())
    }

    pub fn has(&self, number: &str) -> bool {
        self.0.contains(&mpn(number))
    }

    /// The numbers a symbol of this name stands for, by the rule of [`super::names_part`].
    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a String> {
        let start = mpn(name);
        let begins = start.clone();
        self.0
            .range(start..)
            .take_while(move |n| n.starts_with(&begins))
            .filter(move |n| super::names_part(name, n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_identity::manufacturer_slug;

    #[test]
    fn the_site_names_the_maker() {
        assert_eq!(
            maker_of("https://www.ti.com/lit/ds/symlink/lm358.pdf"),
            Some("ti")
        );
        assert_eq!(
            maker_of("http://datasheets.maximintegrated.com/en/ds/MAX1.pdf"),
            Some("analog-devices")
        );
        // A name that merely ends like a known one.
        assert_eq!(maker_of("https://noti.com/x.pdf"), None);
        assert_eq!(maker_of("https://www.mouser.com/ds/x.pdf"), None);
        assert_eq!(maker_of("~"), None);
    }

    #[test]
    fn a_name_leads_back_to_its_slug() {
        for slug in hosts().values() {
            let slug = OWNERS
                .iter()
                .find(|(b, _)| b == slug)
                .map_or(slug.as_str(), |o| o.1);
            assert_eq!(manufacturer_slug(&maker_name(slug)), slug);
        }
    }

    #[test]
    fn patterns_and_functions_are_no_numbers() {
        for name in ["AP2112K-3.3", "LM358", "ATmega328P-AU", "ATxmega128A1U-AU"] {
            assert!(is_number("Amplifier_Operational", name), "{name}");
        }
        for name in [
            "MAX9715xTE+",
            "STM32F103C8Tx",
            "INA199xxDCK",
            "4001",
            "NE555_DIP",
            "OPAMP",
        ] {
            assert!(!is_number("Amplifier_Operational", name), "{name}");
        }
        assert!(!is_number("74xx", "74HC00"));
    }

    #[test]
    fn known_numbers_are_found_by_their_beginning() {
        let known = Known::new(&["AP2112K-3.3TRG1".into(), "AP2112K-3.30".into(), "LM3588".into()]);
        let named = |n: &str| known.named(n).cloned().collect::<Vec<_>>();
        assert_eq!(named("AP2112K-3.3"), ["AP2112K-3.3TRG1"]);
        assert!(named("LM358").is_empty());
    }
}
