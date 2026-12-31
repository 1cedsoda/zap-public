//! The whole set: which cases there are, in which directory each half of a case lies, the manifest.

use crate::label::{Anchors, Meta, label};
use crate::layouts::{LAYOUTS, hard, make};
use crate::names;
use crate::rng::Rng;
use crate::scan::{Recipe, scan};
use crate::typeset::{typeset, versions};
use crate::wear::Grade;
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use zs_model::Hash;

pub const MAIN: &str = "synthetic";
pub const HARD: &str = "synthetic-hard";
/// Its labels lie in [`CHECK_LABELS`], outside of the directory a labeller is given.
pub const CHECK: &str = "labeller-check";
pub const CHECK_LABELS: &str = "labeller-check-answers";

/// Scans in the main set: twins of typeset cases, so that the loss of the reader alone can be measured.
const SCANS: usize = 40;

#[derive(Clone, Debug)]
pub struct Plan {
    pub id: String,
    pub set: &'static str,
    pub layout: &'static str,
    pub index: usize,
    pub stream: &'static str,
    pub wear: Option<Grade>,
    /// The typeset case a scan was made from.
    pub twin: Option<String>,
}

/// 140 typeset cases and 40 scans of them, 20 cases of the check with parts of their own, the 40 of the hard tier.
pub fn plan(seed: u64) -> Vec<Plan> {
    let mut out = Vec::new();
    for (layout, n, _) in LAYOUTS {
        for index in 0..n {
            out.push(Plan {
                id: format!("syn-{:03}", out.len() + 1),
                set: MAIN,
                layout,
                index,
                stream: "main",
                wear: None,
                twin: None,
            });
        }
    }
    let mut rng = Rng::stream(seed, "scans");
    let base = out.len();
    // Spread over the layouts: every third or fourth case in order, from a drawn start.
    let start = rng.below(base);
    for k in 0..SCANS {
        let of = out[(start + k * base / SCANS) % base].clone();
        out.push(Plan {
            id: format!("syn-{:03}", out.len() + 1),
            wear: Some(Grade::Office),
            twin: Some(of.id.clone()),
            ..of
        });
    }
    let mut check: Vec<(&'static str, usize)> = LAYOUTS
        .iter()
        .flat_map(|(l, _, n)| (0..*n).map(move |i| (*l, i)))
        .collect();
    // The order must not tell the layout, nor which cases are scans.
    let mut rng = Rng::stream(seed, "check");
    rng.shuffle(&mut check);
    for (k, (layout, index)) in check.into_iter().enumerate() {
        out.push(Plan {
            id: format!("check-{:02}", k + 1),
            set: CHECK,
            layout,
            index,
            stream: "check",
            wear: (k % 5 < 2).then_some(Grade::Office),
            twin: None,
        });
    }
    let all = hard::HARD.iter().flat_map(|(l, n)| (0..*n).map(move |i| (*l, i)));
    for (k, (layout, index)) in all.enumerate() {
        out.push(Plan {
            id: format!("hard-{:02}", k + 1),
            set: HARD,
            layout,
            index,
            stream: "hard",
            wear: hard::wear(layout),
            twin: None,
        });
    }
    out
}

#[derive(Serialize)]
struct Entry {
    case: String,
    set: &'static str,
    /// Left out for the check, whose layout would say what to look for.
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scan_of: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scan: Option<Recipe>,
    sha256: String,
    label_sha256: String,
    pages: usize,
    bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pins: Option<usize>,
    /// Facts placed by the typesetter, and those the finished PDF's words confirm once more.
    facts: usize,
    proved_in_pdf: usize,
}

pub fn write(path: &Path, b: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(path, b).map_err(|e| format!("{}: {e}", path.display()))
}

/// One line per pin, dimension or rating: small enough for Git, and a diff shows the fact.
pub fn pretty(v: &Value) -> String {
    fn go(v: &Value, depth: usize, out: &mut String) {
        let pad = " ".repeat(depth);
        match v {
            Value::Object(m) if depth < 3 && !m.is_empty() => {
                out.push_str("{\n");
                for (i, (k, x)) in m.iter().enumerate() {
                    out.push_str(&format!("{pad} {}: ", Value::from(k.as_str())));
                    go(x, depth + 1, out);
                    out.push_str(if i + 1 < m.len() { ",\n" } else { "\n" });
                }
                out.push_str(&format!("{pad}}}"));
            }
            Value::Array(a) if a.iter().any(Value::is_object) => {
                out.push_str("[\n");
                for (i, x) in a.iter().enumerate() {
                    out.push_str(&format!("{pad} {x}{}\n", if i + 1 < a.len() { "," } else { "" }));
                }
                out.push_str(&format!("{pad}]"));
            }
            x => out.push_str(&x.to_string()),
        }
    }
    let mut s = String::new();
    go(v, 0, &mut s);
    s.push('\n');
    s
}

fn one(p: &Plan, seed: u64, work: &Path, out: &Path, labels: &Path) -> Result<(Entry, Value), String> {
    let mut case = make(seed, p.layout, p.index, p.stream);
    let dir = work.join(&p.id);
    let set = typeset(&dir, &mut case.doc)?;
    let (mut pdf, mut spots, mut recipe) = (set.pdf, set.spots, None);
    if p.set == HARD && !hard::PAGES.contains(&set.pages) {
        return Err(format!("{} pages", set.pages));
    }
    if let Some(grade) = p.wear {
        let sizes: Vec<(f64, f64)> = zs_extract::text_pages(&pdf)?
            .pages
            .iter()
            .map(|q| (f64::from(q.width), f64::from(q.height)))
            .collect();
        let mut rng = Rng::stream(seed, &format!("scan/{}", p.id));
        let s = scan(
            &dir,
            &pdf,
            &sizes,
            &spots,
            if p.layout == "mux" { 200 } else { 150 },
            grade,
            &mut rng,
        )?;
        (pdf, spots, recipe) = (s.pdf, s.spots, Some(s.recipe));
    }
    let sha256 = Hash::of(&pdf).hex().to_owned();
    let meta = Meta {
        case: &p.id,
        sha256: sha256.clone(),
        pages: set.pages,
        seed,
    };
    let l = label(&case, &Anchors::new(&spots, &set.marks), &meta)?;
    let text = pretty(&l);
    let check = p.set == CHECK;
    write(&out.join(p.set).join(format!("{}.pdf", p.id)), &pdf)?;
    write(
        &if check {
            out.join(CHECK_LABELS)
        } else {
            labels.join(p.set)
        }
        .join(format!("{}.json", p.id)),
        text.as_bytes(),
    )?;
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    let entry = Entry {
        case: p.id.clone(),
        set: p.set,
        layout: (!check).then_some(p.layout),
        scan_of: p.twin.clone(),
        scan: recipe.filter(|_| !check),
        label_sha256: Hash::of(text.as_bytes()).hex().to_owned(),
        sha256,
        pages: set.pages,
        bytes: pdf.len(),
        pins: (!check).then(|| case.part.variants[case.target].pins.len()),
        facts: spots.len(),
        proved_in_pdf: if p.wear.is_some() { 0 } else { set.proved },
    };
    Ok((
        entry,
        json!({"case": p.id, "class": case.part.class, "manufacturer": l["manufacturer"], "target": l["target"], "sha256": l["document"]["sha256"]}),
    ))
}

pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get().min(16))
}

/// `f` for every item on several threads, results in order.
pub fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, R)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads() {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(x) = items.get(i) else { break };
                    let r = f(x);
                    done.lock().expect("no panic while held").push((i, r));
                }
            });
        }
    });
    let mut v = done.into_inner().expect("no panic while held");
    v.sort_by_key(|(i, _)| *i);
    v.into_iter().map(|(_, r)| r).collect()
}

/// The library's symbols, when this machine has them.
pub fn kicad() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let p = PathBuf::from(home).join(".local/share/zapsourcing/upstream/kicad-symbols");
    p.is_dir().then_some(p)
}

pub fn build(seed: u64, out: &Path, labels: &Path, only: Option<&str>) -> Result<(), String> {
    let typesetter = versions()?;
    let mut cases = plan(seed);
    if let Some(x) = only {
        cases.retain(|p| p.id.contains(x) || p.layout.contains(x));
    }
    let work = out.join(format!("work-{}", std::process::id()));
    let made = parallel(&cases, |p| {
        one(p, seed, &work, out, labels).map_err(|e| format!("{} ({}): {e}", p.id, p.layout))
    });
    let mut entries = Vec::new();
    let mut targets = Vec::new();
    let mut errors = Vec::new();
    for m in made {
        match m {
            Ok((e, t)) => {
                if e.set == CHECK {
                    targets.push(t);
                }
                entries.push(e);
            }
            Err(e) => errors.push(e),
        }
    }
    if !errors.is_empty() {
        return Err(format!(
            "{} of {} cases failed, their files are in {}\n{}",
            errors.len(),
            cases.len(),
            work.display(),
            errors.join("\n")
        ));
    }
    std::fs::remove_dir_all(&work).ok();
    // Never a reason to draw again: that would make the set depend on this machine's checkout.
    match kicad() {
        Some(k) => {
            let known = names::known_numbers(&k).map_err(|e| e.to_string())?;
            for p in &cases {
                let n = make(seed, p.layout, p.index, p.stream).part.number;
                if names::exists(&known, &n) {
                    return Err(format!("{}: {n} is a part of the KiCad library", p.id));
                }
            }
        }
        None => eprintln!("no KiCad checkout: the part numbers were not checked against it"),
    }
    let (n, pages, facts) = (
        entries.len(),
        entries.iter().map(|e| e.pages).sum::<usize>(),
        entries.iter().map(|e| e.facts).sum::<usize>(),
    );
    let bytes: usize = entries.iter().map(|e| e.bytes).sum();
    if only.is_none() {
        let m = json!({"generator": crate::VERSION, "seed": seed, "typesetter": typesetter, "documents": entries});
        write(
            &labels.join(MAIN).join("manifest/manifest.json"),
            pretty(&m).as_bytes(),
        )?;
        write(
            &out.join(CHECK).join("targets.json"),
            pretty(&json!({"cases": targets})).as_bytes(),
        )?;
    }
    println!(
        "{n} documents, {pages} pages, {facts} facts placed and proved, {:.1} MB",
        bytes as f64 / 1e6
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_has_every_case_once_and_the_check_shares_no_part_with_the_set() {
        let p = plan(1);
        let of = |set: &str| p.iter().filter(|p| p.set == set).count();
        assert_eq!((of(MAIN), of(CHECK), of(HARD)), (180, 20, 40));
        assert!(p.iter().all(|p| (p.set == CHECK) == (p.stream == "check")));
        assert!(p.iter().all(|p| p.twin.is_none() || p.set == MAIN));
        let worn = |set: &str| p.iter().filter(|p| p.set == set && p.wear.is_some()).count();
        assert_eq!((worn(MAIN), worn(CHECK), worn(HARD)), (SCANS, 8, 8));
        let ids: std::collections::BTreeSet<&str> = p.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids.len(), p.len());
    }

    #[test]
    fn a_document_is_the_same_twice_and_its_label_quotes_it() {
        let d = tempfile::tempdir().unwrap();
        let p = plan(1).into_iter().find(|p| p.layout == "discrete").unwrap();
        let run = |n: &str| one(&p, 1, &d.path().join("w"), &d.path().join(n), &d.path().join(n)).unwrap();
        let (a, b) = (run("a"), run("b"));
        assert_eq!((a.0.sha256, a.0.label_sha256), (b.0.sha256, b.0.label_sha256));
    }
}
