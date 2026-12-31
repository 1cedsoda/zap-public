//! Which documents are the same sheet under another name, another revision of it, or its family's: by the
//! word sequences they share, and by the picture of the pages where there is no text.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::{Command, Stdio};
use zs_extract::PageText;

/// Fewer sequences than this say too little: the picture decides.
const FEW: usize = 60;

#[derive(Clone, Debug, Default)]
pub struct Print {
    /// Sequences with every number as it is, sorted.
    exact: Vec<u64>,
    /// The same with numbers as `#`: siblings differ in little else.
    family: Vec<u64>,
    /// The first pages as small maps of where ink is.
    pub ink: Vec<Vec<bool>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alike {
    Copy,
    Sibling,
}

fn hash(words: &[&str]) -> u64 {
    // FNV-1a: the same in every build, unlike the standard hasher.
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for w in words {
        for b in w.bytes().chain(*b" ") {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h ^ (h >> 29)
}

fn tokens(t: &PageText) -> Vec<String> {
    let mut out = Vec::new();
    for l in t.pages.iter().flat_map(|p| &p.lines) {
        let mut word = String::new();
        for c in l.text.chars().chain([' ']) {
            let cjk = matches!(c as u32, 0x3040..=0x30FF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF);
            if c.is_alphanumeric() && !cjk {
                word.extend(c.to_lowercase());
                continue;
            }
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            if cjk {
                out.push(c.to_string());
            }
        }
    }
    out
}

fn set(words: &[String]) -> Vec<u64> {
    let refs: Vec<&str> = words.iter().map(String::as_str).collect();
    let mut out: Vec<u64> = refs.windows(4).map(hash).collect();
    // Of a long document every fourth sequence is enough, and the same ones everywhere.
    if out.len() > 40_000 {
        out.retain(|h| h % 4 == 0);
    }
    out.sort_unstable();
    out.dedup();
    out
}

pub fn print(t: &PageText) -> Print {
    let words = tokens(t);
    let plain: Vec<String> = words
        .iter()
        .map(|w| {
            if w.chars().any(|c| c.is_ascii_digit()) {
                "#".to_owned()
            } else {
                w.clone()
            }
        })
        .collect();
    let mut family = set(&plain);
    // A run of numbers alone is in every table.
    let numbers = hash(&["#", "#", "#", "#"]);
    family.retain(|h| *h != numbers);
    Print {
        exact: set(&words),
        family,
        ink: Vec::new(),
    }
}

/// The first three pages, 96 cells wide: whether there is ink in a cell.
pub fn ink(pdf: &Path) -> Vec<Vec<bool>> {
    let Ok(out) = Command::new("pdftoppm")
        .args(["-gray", "-scale-to", "96", "-l", "3"])
        .arg(pdf)
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    pgm(&out.stdout)
}

fn pgm(mut b: &[u8]) -> Vec<Vec<bool>> {
    let mut out = Vec::new();
    while b.starts_with(b"P5") {
        let mut fields = Vec::new();
        let mut at = 2;
        while fields.len() < 3 && at < b.len() {
            while at < b.len() && b[at].is_ascii_whitespace() {
                at += 1;
            }
            let from = at;
            while at < b.len() && b[at].is_ascii_digit() {
                at += 1;
            }
            let n = std::str::from_utf8(&b[from..at])
                .ok()
                .and_then(|s| s.parse::<usize>().ok());
            match n {
                Some(n) => fields.push(n),
                None => return out,
            }
        }
        let [w, h, _] = fields[..] else { return out };
        let from = at + 1;
        let Some(cells) = b.get(from..from + w * h) else {
            return out;
        };
        let mut v: Vec<bool> = cells.iter().map(|c| *c < 215).collect();
        v.insert(0, w > h);
        out.push(v);
        b = &b[from + w * h..];
    }
    out
}

fn common(a: &[u64], b: &[u64]) -> usize {
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                n += 1;
                i += 1;
                j += 1;
            }
        }
    }
    n
}

/// (shared of all, shared of the smaller).
fn shares(a: &[u64], b: &[u64]) -> (f64, f64) {
    let c = common(a, b) as f64;
    let (x, y) = (a.len() as f64, b.len() as f64);
    (c / (x + y - c).max(1.0), c / x.min(y).max(1.0))
}

fn ink_alike(a: &[Vec<bool>], b: &[Vec<bool>]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    a.iter()
        .zip(b)
        .map(|(x, y)| {
            if x.len() != y.len() {
                return 0.0;
            }
            let both = x.iter().zip(y).filter(|(p, q)| **p && **q).count();
            let any = x.iter().zip(y).filter(|(p, q)| **p || **q).count();
            if any < 40 { 0.0 } else { both as f64 / any as f64 }
        })
        .fold(1.0, f64::min)
}

/// Every pair that is alike. `makers` is the maker per document: what many of its sheets share is its small print
/// and says nothing about two of them.
pub fn pairs(prints: &mut [Print], makers: &[&str]) -> Vec<(usize, usize, Alike)> {
    let mut of_maker: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, m) in makers.iter().enumerate() {
        of_maker.entry(m).or_default().push(i);
    }
    for list in of_maker.values().filter(|l| l.len() >= 8) {
        let limit = (list.len() / 4).max(6);
        for exact in [true, false] {
            let mut seen: HashMap<u64, usize> = HashMap::new();
            for i in list {
                let p = &prints[*i];
                for h in if exact { &p.exact } else { &p.family } {
                    *seen.entry(*h).or_default() += 1;
                }
            }
            seen.retain(|_, n| *n > limit);
            for i in list {
                let p = &mut prints[*i];
                let s = if exact { &mut p.exact } else { &mut p.family };
                s.retain(|h| !seen.contains_key(h));
            }
        }
    }
    let mut index: Vec<(u64, u32)> = prints
        .iter()
        .enumerate()
        .flat_map(|(i, p)| p.family.iter().map(move |h| (*h, i as u32)))
        .collect();
    index.sort_unstable();
    let mut shared: HashMap<(u32, u32), u32> = HashMap::new();
    let mut at = 0;
    while at < index.len() {
        let mut to = at + 1;
        while to < index.len() && index[to].0 == index[at].0 {
            to += 1;
        }
        // In more documents than this it is a phrase of the trade.
        if to - at <= 60 {
            for a in at..to {
                for b in a + 1..to {
                    *shared.entry((index[a].1, index[b].1)).or_default() += 1;
                }
            }
        }
        at = to;
    }
    let mut out = Vec::new();
    for ((a, b), n) in shared {
        let (i, j) = (a as usize, b as usize);
        let (p, q) = (&prints[i], &prints[j]);
        let small = p.family.len().min(q.family.len());
        if small < FEW || (n as usize) * 4 < small {
            continue;
        }
        let (all, of_smaller) = shares(&p.exact, &q.exact);
        let (like, inside) = shares(&p.family, &q.family);
        if all >= 0.7 || of_smaller >= 0.9 {
            out.push((i, j, Alike::Copy));
        } else if like >= 0.4 || inside >= 0.65 {
            out.push((i, j, Alike::Sibling));
        }
    }
    let few: Vec<usize> = (0..prints.len())
        .filter(|i| prints[*i].family.len() < FEW && !prints[*i].ink.is_empty())
        .collect();
    for (k, i) in few.iter().enumerate() {
        for j in &few[k + 1..] {
            let s = ink_alike(&prints[*i].ink, &prints[*j].ink);
            if s >= 0.85 {
                out.push((*i, *j, Alike::Copy));
            } else if s >= 0.6 && makers[*i] == makers[*j] {
                out.push((*i, *j, Alike::Sibling));
            }
        }
    }
    out.sort_by_key(|(i, j, _)| (*i, *j));
    out
}

/// Groups of joined items: per item the least index of its group.
pub fn groups(n: usize, joined: impl Iterator<Item = (usize, usize)>) -> Vec<usize> {
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let mut p: Vec<usize> = (0..n).collect();
    for (a, b) in joined {
        let (a, b) = (root(&mut p, a), root(&mut p, b));
        let (low, high) = (a.min(b), a.max(b));
        p[high] = low;
    }
    (0..n).map(|i| root(&mut p, i)).collect()
}

#[cfg(test)]
mod tests {
    use super::super::sheet::text_of;
    use super::*;

    fn sheet(part: &str, volts: u32, tail: &str) -> Print {
        let mut s = String::new();
        for i in 0..40 {
            s.push_str(&format!(
                "{part} {tail} {} for {tail} word{} at {volts} volts {tail}{}\n",
                ["coil", "contact", "case", "pin"][i % 4],
                ["a", "b", "c", "d", "e", "f", "g"][i % 7],
                ["x", "y", "z"][i % 3]
            ));
        }
        print(&text_of(&[&s]))
    }

    #[test]
    fn copies_and_siblings() {
        let mut p = vec![
            sheet("XR5", 12, "in"),
            sheet("XR5", 12, "in"),
            sheet("XR7", 24, "in"),
            sheet("QQ", 3, "other"),
        ];
        assert!(p[0].family.len() >= FEW, "{}", p[0].family.len());
        let got = pairs(&mut p, &["m", "n", "m", "m"]);
        assert_eq!(got[0], (0, 1, Alike::Copy));
        assert!(got.contains(&(0, 2, Alike::Sibling)), "{got:?}");
        assert!(!got.iter().any(|(_, j, _)| *j == 3), "{got:?}");
        assert_eq!(groups(4, [(2, 1), (3, 2)].into_iter()), [0, 1, 1, 1]);
    }

    #[test]
    fn scans_are_compared_by_ink() {
        let page = |f: fn(usize) -> bool| {
            let mut b = b"P5\n20 10\n255\n".to_vec();
            b.extend((0..200).map(|i| if f(i) { 0u8 } else { 255 }));
            pgm(&b)
        };
        let (a, b) = (page(|i| i % 2 == 0), page(|i| i % 2 == 1));
        assert_eq!(a[0].len(), 201);
        assert!(ink_alike(&a, &a) > 0.99 && ink_alike(&a, &b) < 0.1);
    }
}
