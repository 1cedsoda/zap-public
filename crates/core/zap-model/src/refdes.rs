//! Reference designators (`R1`, `C12`, `U3`): the names assembly houses, BOMs, placement files and
//! silkscreens use for part instances. Identity stays the path; a designator is a stable alias of it.
//!
//! The prefix comes from what the part is: its `designator` parameter, its `symbol` parameter (`std::symbol::Symbol`), else its package
//! (a mounting hole, a connector), else its component name, else `U` ([`prefix`]). Numbers are given in
//! path order per prefix. [`assign`] keeps every designator it is given (the ones a lock file recorded)
//! as long as the path is still a part and the prefix still fits, and numbers new parts after the highest
//! number of their prefix ever kept, so an edit never renumbers the rest and a removed part's designator
//! is not handed to another part.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::{Design, Path, Value};

#[cfg(test)]
mod tests;

/// The parameter with which a part states its prefix itself.
const PREFIX_PARAM: &str = "designator";
/// The parameter holding a part's schematic symbol (`std::symbol::Symbol`).
pub const SYMBOL_PARAM: &str = "symbol";
/// The parameter holding a part's package (`std::package::Package`).
pub const PACKAGE_PARAM: &str = "package";

/// Designators by instance path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Designators {
    by_path: BTreeMap<Path, String>,
    provisional: bool,
}

impl Designators {
    pub fn get(&self, path: &Path) -> Option<&str> {
        self.by_path.get(path).map(String::as_str)
    }

    /// The same for a design that only looks at a part of the project: they name nothing outside of it, and are drawn
    /// in italics.
    #[must_use]
    pub fn provisional(mut self) -> Designators {
        self.provisional = true;
        self
    }

    pub fn is_provisional(&self) -> bool {
        self.provisional
    }

    /// The designator of `path`, else the path's text (a part without a designator stays nameable).
    pub fn reference(&self, path: &Path) -> String {
        self.get(path).map_or_else(|| path.to_string(), str::to_owned)
    }

    /// The instance a designator names.
    pub fn path_of(&self, designator: &str) -> Option<&Path> {
        self.by_path
            .iter()
            .find(|(_, d)| d.as_str() == designator)
            .map(|(p, _)| p)
    }

    /// In path order.
    pub fn iter(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.by_path.iter().map(|(p, d)| (p, d.as_str()))
    }

    pub fn len(&self) -> usize {
        self.by_path.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_path.is_empty()
    }

    /// Path text to designator, as a lock file stores them.
    pub fn to_map(&self) -> BTreeMap<String, String> {
        self.by_path
            .iter()
            .map(|(p, d)| (p.to_string(), d.clone()))
            .collect()
    }

    pub fn insert(&mut self, path: Path, designator: String) {
        self.by_path.insert(path, designator);
    }
}

/// The designator prefix of a part instance; `None` for an instance that is no part (`part` not set on its
/// component).
pub fn prefix(design: &Design, path: &Path) -> Option<Cow<'static, str>> {
    let instance = design.instance(path)?;
    if !design.component(&instance.def)?.part {
        return None;
    }
    if let Some(Value::Str(stated)) = instance.params.get(PREFIX_PARAM)
        && !stated.is_empty()
    {
        return Some(Cow::Owned(stated.clone()));
    }
    let variant = |name: &str| match instance.params.get(name) {
        Some(Value::Variant { variant, .. }) => Some(variant.as_str().to_owned()),
        _ => None,
    };
    let (symbol, package) = (variant(SYMBOL_PARAM), variant(PACKAGE_PARAM));
    Some(Cow::Borrowed(usual_prefix(
        symbol.as_deref(),
        package.as_deref(),
        instance.type_name(),
    )))
}

/// The prefix of a part by the names of its symbol, its package and its component.
pub fn usual_prefix(symbol: Option<&str>, package: Option<&str>, component: &str) -> &'static str {
    let by_symbol = symbol.and_then(|s| match s {
        "Resistor" => Some("R"),
        "Capacitor" | "PolarizedCapacitor" => Some("C"),
        "Inductor" => Some("L"),
        "Ferrite" => Some("FB"),
        "Diode" | "Schottky" | "Zener" | "Tvs" | "Led" => Some("D"),
        "Crystal" | "CrystalCase" => Some("Y"),
        "Npn" | "Pnp" | "Nmos" | "Pmos" => Some("Q"),
        "OpAmp" => Some("U"),
        "Connector" => Some("J"),
        _ => None,
    });
    let by_package = || match package? {
        "MountingHole" => Some("H"),
        "MouseBites" => Some("MB"),
        "PinHeader" | "UsbC16" => Some("J"),
        "Crystal3225" | "Crystal" => Some("Y"),
        _ => None,
    };
    if let Some(p) = by_symbol.or_else(by_package) {
        return p;
    }
    let name = component
        .rsplit("::")
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let by_name = [
        ("resistor", "R"),
        ("capacitor", "C"),
        ("inductor", "L"),
        ("ferrite", "FB"),
        ("diode", "D"),
        ("zener", "D"),
        ("tvs", "D"),
        ("led", "D"),
        ("crystal", "Y"),
        ("connector", "J"),
        ("header", "J"),
        ("hole", "H"),
        ("fuse", "F"),
        ("switch", "SW"),
        ("button", "SW"),
        ("battery", "BT"),
        ("testpoint", "TP"),
        ("fiducial", "FID"),
    ];
    let stem = by_name.iter().find(|(stem, _)| name.contains(stem));
    stem.map_or("U", |(_, p)| *p)
}

/// The prefix and number of a designator (`FB12` is `("FB", 12)`); `None` unless it is upper-case letters
/// followed by a number without leading zeros.
pub fn split(designator: &str) -> Option<(&str, u32)> {
    let at = designator.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = designator.split_at(at);
    if letters.is_empty() || !letters.chars().all(|c| c.is_ascii_uppercase()) {
        return None;
    }
    if !digits.chars().all(|c| c.is_ascii_digit()) || digits.starts_with('0') {
        return None;
    }
    Some((letters, digits.parse().ok()?))
}

/// Orders designators by prefix, then number (`R2` before `R10`); anything else by text.
pub fn compare(a: &str, b: &str) -> Ordering {
    match (split(a), split(b)) {
        (Some(x), Some(y)) => x.cmp(&y),
        _ => a.cmp(b),
    }
}

/// The designators of every part instance of `design`. `pinned` (path text to designator, as a lock file
/// records them) is kept where the path is still a part whose prefix matches and no other path took the
/// designator first; then a top-level part named like a designator (`r1`, `usb1`) keeps that name
/// upper-cased; every other part gets the next number of its prefix, in path order. A pinned path or a
/// designator-like name the design moved (`moved r1 -> r_in`) counts for the new path.
pub fn assign(design: &Design, pinned: &BTreeMap<String, String>) -> Designators {
    let parts: Vec<(&Path, Cow<'static, str>)> = design
        .instances()
        .keys()
        .filter_map(|path| prefix(design, path).map(|p| (path, p)))
        .collect();
    let moves = design.moves();
    // A key the lock has under its current path wins over one that reaches it through a move.
    let mut followed: BTreeMap<String, String> = BTreeMap::new();
    for (key, d) in pinned {
        followed
            .entry(moves.follow_text(key))
            .or_insert_with(|| d.clone());
    }
    for (key, d) in pinned {
        followed.insert(key.clone(), d.clone());
    }
    let pinned = &followed;
    let named: BTreeMap<&Path, String> = parts
        .iter()
        .filter_map(|(path, _)| named(design, path, &Path::root()).map(|d| (*path, d)))
        .collect();
    let mut next: BTreeMap<String, u32> = BTreeMap::new();
    for designator in pinned.values().chain(named.values()) {
        if let Some((p, n)) = split(designator) {
            let at = next.entry(p.to_owned()).or_insert(0);
            *at = (*at).max(n);
        }
    }
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut by_path = BTreeMap::new();
    let mut unpinned = Vec::new();
    for (path, prefix) in &parts {
        let kept = pinned
            .get(&path.to_string())
            .filter(|d| number(d, prefix).is_some())
            .filter(|d| !taken.contains(d.as_str()));
        match kept {
            Some(d) => {
                taken.insert(d.clone());
                by_path.insert((*path).clone(), d.clone());
            }
            None => unpinned.push((*path, prefix)),
        }
    }
    let mut fresh = Vec::new();
    for (path, prefix) in unpinned {
        match named.get(path).filter(|d| !taken.contains(d.as_str())) {
            Some(d) => {
                taken.insert(d.clone());
                by_path.insert(path.clone(), d.clone());
            }
            None => fresh.push((path, prefix)),
        }
    }
    for (path, prefix) in fresh {
        let n = next.entry(prefix.to_string()).or_insert(0);
        *n += 1;
        by_path.insert(path.clone(), format!("{prefix}{n}"));
    }
    Designators {
        by_path,
        provisional: false,
    }
}
/// The number in `designator` if it is one with this prefix.
pub fn number(designator: &str, prefix: &str) -> Option<u32> {
    let digits = designator.strip_prefix(prefix)?;
    let plain = !digits.starts_with('0') && digits.bytes().all(|b| b.is_ascii_digit());
    plain.then(|| digits.parse().ok())?
}

/// The designator a part directly in `scope` is named as, now or before a `moved`.
pub fn named(design: &Design, path: &Path, scope: &Path) -> Option<String> {
    let own = |path: &Path| own_designator(&path.below(scope)?);
    own(path).or_else(|| design.moves().origins(path).find_map(|old| own(&old)))
}

/// The designator a top-level instance is already named as (`r1`, `usb1`: imported from a tool that names
/// parts by their designators), upper-cased; kept whatever the prefix says, as that tool chose it.
fn own_designator(path: &Path) -> Option<String> {
    let text = path.to_string();
    if !text.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let upper = text.to_ascii_uppercase();
    split(&upper).is_some().then_some(upper)
}
