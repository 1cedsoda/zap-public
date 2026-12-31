//! The datasheet links of the CAD libraries, of symbols and footprints alike: only the address and how many
//! pins the symbol draws, no labels.

use super::site::re;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub url: String,
    /// `kicad-symbols/MCU.kicad_symdir/X.kicad_sym` as `kicad:MCU/X`.
    pub part: String,
    pub pins: usize,
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut list: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    list.sort();
    for p in list {
        if p.is_dir() {
            walk(&p, out);
        } else if p
            .extension()
            .is_some_and(|e| e == "kicad_sym" || e == "kicad_mod" || e == "lp")
        {
            out.push(p);
        }
    }
}

fn urls(text: &str) -> Vec<String> {
    re!(r#"https?://[^\s"\\<>]+"#)
        .find_iter(text)
        .map(|m| m.as_str().trim_end_matches(['.', ',', ';', ')', ']']).to_owned())
        .collect()
}

pub fn links(upstream: &Path) -> Vec<Link> {
    let mut files = Vec::new();
    for dir in ["kicad-symbols", "kicad-footprints", "LibrePCB_Base.lplib"] {
        walk(&upstream.join(dir), &mut files);
    }
    let mut out: BTreeMap<String, Link> = BTreeMap::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        let stem = |p: &Path| {
            p.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let count = |t: &str| t.matches("(number \"").count();
        let mut pins = count(&text);
        if pins == 0
            && let Some(c) = re!(r#"\(extends "([^"]+)"\)"#).captures(&text)
        {
            let parent = f.with_file_name(format!("{}.kicad_sym", &c[1]));
            pins = std::fs::read_to_string(parent).map_or(0, |t| count(&t));
        }
        let library = f.parent().map(stem).unwrap_or_default();
        let part = match f.extension().and_then(|e| e.to_str()) {
            Some("lp") => format!("librepcb:{library}"),
            _ => format!("kicad:{library}/{}", stem(&f)),
        };
        for url in urls(&text) {
            let l = out.entry(url.clone()).or_insert(Link {
                url,
                part: part.clone(),
                pins,
            });
            l.pins = l.pins.max(pins);
        }
    }
    out.into_values().collect()
}
