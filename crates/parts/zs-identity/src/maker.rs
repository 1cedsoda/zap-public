//! Package codes in part numbers (`TMP1075DSGR`: TI's DSG, a 2 × 2 mm WSON-8), declared per maker in
//! `data/packages/maker_codes.toml`.

use crate::PackageName;
use regex::Regex;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    maker: Vec<Maker>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Maker {
    slug: String,
    suffix: String,
    codes: Vec<Code>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Code {
    code: String,
    names: Vec<String>,
    /// Documentation, and checked by a test.
    #[cfg_attr(not(test), allow(dead_code))]
    source: String,
}

struct Known {
    slug: String,
    pattern: Regex,
    names: Vec<PackageName>,
}

fn load() -> Result<Vec<Known>, String> {
    let file: File = toml::from_str(include_str!("../../../../parts/data/packages/maker_codes.toml"))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for m in file.maker {
        let mut codes = m.codes;
        // `DGK` before `K`: the longest code a number ends in is the one it carries.
        codes.sort_by_key(|c| std::cmp::Reverse(c.code.len()));
        for c in codes {
            let names = c
                .names
                .iter()
                .map(|n| PackageName::parse(n).ok_or_else(|| format!("{}: {n}", c.code)))
                .collect::<Result<_, _>>()?;
            out.push(Known {
                slug: m.slug.clone(),
                pattern: Regex::new(&format!(r"\d[A-Z0-9]*?{}{}$", c.code, m.suffix))
                    .map_err(|e| e.to_string())?,
                names,
            });
        }
    }
    Ok(out)
}

/// The package the code in a maker's part number stands for. `terminals` picks among the counts a code covers;
/// without it only a code with one package says anything.
pub fn maker_package(maker: &str, mpn: &str, terminals: Option<u32>) -> Option<PackageName> {
    static CODES: OnceLock<Vec<Known>> = OnceLock::new();
    let codes = CODES.get_or_init(|| load().expect("data/packages/maker_codes.toml is valid"));
    let mpn = mpn.trim().to_uppercase();
    let hit = codes
        .iter()
        .find(|k| k.slug == maker && k.pattern.is_match(&mpn))?;
    match terminals {
        Some(n) => hit.names.iter().find(|k| k.terminals == n).cloned(),
        None if hit.names.len() == 1 => hit.names.first().cloned(),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Stated;

    #[test]
    fn a_code_in_the_number_names_the_package() {
        let name = |mpn: &str, n: Option<u32>| maker_package("ti", mpn, n).map(|k| k.name());
        let wson = name("TMP1075DSGR", None).unwrap();
        assert_eq!(wson, "DFN-8-1EP_2x2mm_P0.5mm");
        assert_eq!(name("TMP1075DSGT", Some(8)), Some(wson));
        assert_eq!(name("LMV358QDGKRG4", None).as_deref(), Some("MSOP-8"));
        assert_eq!(name("LMV321IDBVR", Some(5)).as_deref(), Some("SOT-23-5"));
        assert_eq!(name("LMV321IDBVR", None), None, "five or six leads");
        assert_eq!(name("LMV321M5X/NOPB", None).as_deref(), Some("SOT-23-5"));
        assert_eq!(name("LMV358DR", Some(8)).as_deref(), Some("SOIC-8"));
        assert!(maker_package("onsemi", "LMV358DR", Some(8)).is_none());
    }

    #[test]
    fn every_code_is_sourced_and_means_one_outline() {
        let file: File =
            toml::from_str(include_str!("../../../../parts/data/packages/maker_codes.toml")).unwrap();
        for c in file.maker.iter().flat_map(|m| &m.codes) {
            assert!(!c.source.is_empty(), "{}", c.code);
            for n in &c.names {
                let r = PackageName::parse(n).unwrap().resolve(&Stated::default());
                assert!(r.is_unique(), "{} {n}: {r:?}", c.code);
            }
        }
    }
}
