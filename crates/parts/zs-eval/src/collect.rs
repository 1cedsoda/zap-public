//! Growing the silver set: which library parts to download the datasheet of, and what became of it.

use crate::docs::{Cache, Document, read_lines, write_lines};
use crate::label::Silver;
use crate::net::{Polite, host};
use crate::split::{base, stable};
use crate::upstream::Candidate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use zs_extract::PageText;

/// One download attempt, kept so that a second run asks no host twice.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attempt {
    pub part: String,
    pub manufacturer: String,
    pub base: String,
    pub url: String,
    /// The hash of a usable document, or why there is none.
    pub outcome: Result<String, String>,
}

pub struct Limits {
    pub per_manufacturer: usize,
    pub total: usize,
    pub jobs: usize,
    /// Longer documents are reference manuals or whole catalogues.
    pub max_pages: usize,
}

const GIVEN_UP: &str = "host given up";

pub fn collect(candidates: Vec<Candidate>, cache: &Cache, limits: &Limits) -> Result<Vec<Attempt>, String> {
    let log = cache.attempts();
    let done: Vec<Attempt> = if log.is_file() {
        read_lines(&log)?
    } else {
        Vec::new()
    };
    let given_up = |a: &Attempt| matches!(&a.outcome, Err(e) if e.starts_with(GIVEN_UP));
    let tried: HashSet<String> = done
        .iter()
        .filter(|a| !given_up(a))
        .map(|a| a.url.clone())
        .collect();
    let mut by_maker: BTreeMap<String, BTreeMap<String, Vec<Candidate>>> = BTreeMap::new();
    for c in candidates {
        by_maker
            .entry(c.silver.manufacturer.clone())
            .or_default()
            .entry(base(&c.silver.mpn))
            .or_default()
            .push(c);
    }
    // Small makers first: they make the set diverse, and the total can end the run.
    let mut makers: Vec<_> = by_maker.into_iter().collect();
    makers.sort_by_key(|(_, b)| b.len());
    let usable = AtomicUsize::new(done.iter().filter(|a| a.outcome.is_ok()).count());
    std::fs::create_dir_all(log.parent().ok_or("no cache directory")?).map_err(|e| e.to_string())?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .map_err(|e| format!("{}: {e}", log.display()))?;
    let out = Mutex::new((done, file));
    let (net, next) = (Polite::default(), AtomicUsize::new(0));
    std::thread::scope(|s| {
        for _ in 0..limits.jobs {
            s.spawn(|| {
                while let Some((maker, bases)) = makers.get(next.fetch_add(1, Ordering::SeqCst)) {
                    let known: BTreeSet<String> = {
                        let g = out.lock().expect("attempts");
                        g.0.iter()
                            .filter(|a| &a.manufacturer == maker && a.outcome.is_ok())
                            .map(|a| a.base.clone())
                            .collect()
                    };
                    let mut have = known.len();
                    let mut order: Vec<_> = bases.iter().filter(|(b, _)| !known.contains(*b)).collect();
                    order.sort_by_key(|(b, _)| stable(&format!("{maker}|{b}")));
                    for (b, list) in order {
                        if have >= limits.per_manufacturer || usable.load(Ordering::SeqCst) >= limits.total {
                            break;
                        }
                        let mut list: Vec<&Candidate> = list.iter().collect();
                        list.sort_by_key(|c| stable(&c.silver.id));
                        let mut urls = BTreeSet::new();
                        list.retain(|c| urls.insert(c.url.clone()));
                        // A second URL of the same part, when the first is a dead link.
                        for c in list.into_iter().take(2) {
                            if tried.contains(&c.url) {
                                continue;
                            }
                            let outcome = download(&net, cache, c, b, limits.max_pages);
                            let ok = outcome.is_ok();
                            let a = Attempt {
                                part: c.silver.id.clone(),
                                manufacturer: maker.clone(),
                                base: b.clone(),
                                url: c.url.clone(),
                                outcome,
                            };
                            let mut g = out.lock().expect("attempts");
                            if let Ok(line) = serde_json::to_string(&a) {
                                let _ = writeln!(g.1, "{line}");
                            }
                            g.0.push(a);
                            drop(g);
                            if ok {
                                have += 1;
                                usable.fetch_add(1, Ordering::SeqCst);
                                break;
                            }
                        }
                    }
                    eprintln!("{maker}: {have} of {} parts", bases.len());
                }
            });
        }
    });
    Ok(out.into_inner().expect("attempts").0)
}

fn download(
    net: &Polite,
    cache: &Cache,
    c: &Candidate,
    base: &str,
    max_pages: usize,
) -> Result<String, String> {
    let bytes = net.get(&c.url)?;
    if !is_pdf(&bytes) {
        return Err("not a PDF".into());
    }
    let sha = cache.put(&bytes)?;
    let text = cache.text(&sha).map_err(|_| "unreadable PDF")?;
    if text.pages.len() > max_pages {
        return Err(format!("more than {max_pages} pages"));
    }
    if !names_part(&text, base, &c.url) {
        return Err("part not named in the document".into());
    }
    Ok(sha)
}

pub fn is_pdf(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(1024)].windows(4).any(|w| w == b"%PDF")
}

/// Generic symbols link the datasheet of some similar part. The part's base number has to occur in the
/// text; a scan has no text, there the file name has to carry it.
fn names_part(text: &PageText, base: &str, url: &str) -> bool {
    let alnum = |s: &str| -> String {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_uppercase()
    };
    let want = alnum(base);
    let letters: usize = text
        .pages
        .iter()
        .flat_map(|p| &p.lines)
        .map(|l| l.text.len())
        .sum();
    text.pages.iter().any(|p| {
        let all: String = p
            .lines
            .iter()
            .map(|l| alnum(&l.text))
            .collect::<Vec<_>>()
            .join(" ");
        all.contains(&want)
    }) || (letters < 500 && alnum(url).contains(&want))
}

/// Failures by reason, for the report.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct FetchReport {
    pub attempted: usize,
    pub usable: usize,
    /// Different documents among them: a family's parts often link one PDF.
    pub documents: usize,
    /// Reason to number of URLs.
    pub failed: BTreeMap<String, usize>,
    /// Hosts that were given up, with the reason and the number of URLs not asked for.
    pub hosts_given_up: BTreeMap<String, (String, usize)>,
}

pub fn report(attempts: &[Attempt]) -> FetchReport {
    let mut r = FetchReport::default();
    // A URL of a host that was given up may have been asked in a later run: the last word counts.
    let last: BTreeMap<&str, &Attempt> = attempts.iter().map(|a| (a.url.as_str(), a)).collect();
    for a in last.into_values() {
        match &a.outcome {
            Ok(_) => r.usable += 1,
            Err(e) => {
                if let Some(why) = e.strip_prefix(GIVEN_UP) {
                    let h = r
                        .hosts_given_up
                        .entry(host(&a.url).unwrap_or_default())
                        .or_insert((why.trim_start_matches([':', ' ']).to_owned(), 0));
                    h.1 += 1;
                    continue;
                }
                *r.failed.entry(e.clone()).or_default() += 1;
            }
        }
        r.attempted += 1;
    }
    let shas: HashSet<&String> = attempts.iter().filter_map(|a| a.outcome.as_ref().ok()).collect();
    r.documents = shas.len();
    r
}

/// The manifest rows and labels of all usable documents. A document several parts link belongs to the
/// first in hash order, so one PDF never counts twice.
pub fn manifest(
    attempts: &[Attempt],
    candidates: &BTreeMap<String, Silver>,
    cache: &Cache,
) -> Result<(Vec<Document>, Vec<Silver>), String> {
    let mut ok: Vec<(&Attempt, &String)> = attempts
        .iter()
        .filter_map(|a| a.outcome.as_ref().ok().map(|s| (a, s)))
        .collect();
    ok.sort_by_key(|(a, _)| stable(&a.part));
    let mut seen = HashSet::new();
    let (mut docs, mut labels) = (Vec::new(), Vec::new());
    for (a, sha) in ok {
        let Some(silver) = candidates.get(&a.part) else {
            continue;
        };
        if !seen.insert(sha.clone()) {
            continue;
        }
        docs.push(document(cache, sha, &a.url, &a.manufacturer, &a.part)?);
        labels.push(silver.clone());
    }
    docs.sort_by(|a, b| a.part.cmp(&b.part));
    labels.sort_by(|a, b| a.id.cmp(&b.id));
    Ok((docs, labels))
}

pub fn document(
    cache: &Cache,
    sha: &str,
    url: &str,
    manufacturer: &str,
    part: &str,
) -> Result<Document, String> {
    let facts = cache.facts(sha)?;
    Ok(Document {
        sha256: sha.to_owned(),
        url: url.to_owned(),
        manufacturer: manufacturer.to_owned(),
        language: facts.language.map(|f| f.value),
        revision: facts.revision.map(|f| f.value),
        date: facts.date.map(|f| f.value),
        pages: cache.text(sha)?.pages.len(),
        part: part.to_owned(),
    })
}

/// Bring the documents of the manifest into the cache: from the live store's blobs (read only), else
/// from their URL. A URL that serves other bytes than the manifest's is reported and not used.
pub fn restore(docs: &[Document], cache: &Cache, store: &Path, jobs: usize) -> Vec<(String, String)> {
    let missing: Vec<&Document> = docs.iter().filter(|d| !cache.has(&d.sha256)).collect();
    // One host's documents in a row would leave the other workers waiting for its lock.
    let mut order = missing.clone();
    order.sort_by_key(|d| stable(&d.sha256));
    let (net, next, failed) = (Polite::default(), AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                while let Some(d) = order.get(next.fetch_add(1, Ordering::SeqCst)) {
                    if let Err(e) = restore_one(d, cache, store, &net) {
                        failed.lock().expect("failures").push((d.part.clone(), e));
                    }
                }
            });
        }
    });
    let mut failed = failed.into_inner().expect("failures");
    failed.sort();
    failed
}

fn restore_one(d: &Document, cache: &Cache, store: &Path, net: &Polite) -> Result<(), String> {
    let blob = store.join("blobs").join(&d.sha256[..2]).join(&d.sha256[2..]);
    let bytes = match std::fs::read(&blob) {
        Ok(b) => b,
        Err(_) => get_pdf(net, &d.url)?,
    };
    let got = zs_model::Hash::of(&bytes).hex().to_owned();
    if got != d.sha256 {
        return Err(format!(
            "the URL serves another revision now ({}, was {})",
            &got[..12],
            &d.sha256[..12]
        ));
    }
    cache.put(&bytes).map(|_| ())
}

/// Whether the URLs still serve the documents of the manifest, asked anew: (part, what is there now).
pub fn verify(docs: &[Document], jobs: usize) -> Vec<(String, String)> {
    let (net, next, out) = (Polite::default(), AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                while let Some(d) = docs.get(next.fetch_add(1, Ordering::SeqCst)) {
                    let why = match get_pdf(&net, &d.url) {
                        Ok(b) if zs_model::Hash::of(&b).hex() == d.sha256 => continue,
                        Ok(b) => format!("other bytes ({} instead of the known document)", b.len()),
                        Err(e) => e,
                    };
                    out.lock().expect("answers").push((d.part.clone(), why));
                }
            });
        }
    });
    let mut out = out.into_inner().expect("answers");
    out.sort();
    out
}
/// A PDF by URL. LCSC's datasheet URLs answer with a viewer page that links the file.
pub fn get_pdf(net: &Polite, url: &str) -> Result<Vec<u8>, String> {
    let bytes = net.get(url)?;
    if is_pdf(&bytes) {
        return Ok(bytes);
    }
    let html = String::from_utf8_lossy(&bytes);
    let link = html
        .split(['"', '\'', ' ', '<', '>'])
        .map(|s| s.replace("\\u002F", "/").replace("\\/", "/"))
        .find(|s| s.starts_with("https://") && s.contains("://datasheet.lcsc.com/") && s.contains(".pdf"))
        .ok_or("not a PDF")?;
    let bytes = net.get(&link)?;
    is_pdf(&bytes).then_some(bytes).ok_or("not a PDF".into())
}

pub fn save(root: &Path, docs: &[Document], labels: &[Silver]) -> Result<(), String> {
    write_lines(&root.join("data/eval/documents.jsonl"), docs)?;
    write_lines(&root.join("data/eval/silver.jsonl"), labels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_extract::{Line, Page};

    fn text(t: &str) -> PageText {
        PageText {
            pages: vec![Page {
                number: 1,
                width: 1.0,
                height: 1.0,
                lines: vec![Line {
                    text: t.into(),
                    bbox: [0.0; 4],
                    words: vec![],
                }],
            }],
            ocr: vec![],
        }
    }

    #[test]
    fn a_datasheet_must_name_the_part() {
        assert!(names_part(&text("The AP-2112 regulator"), "AP2112", "x"));
        assert!(!names_part(
            &text(&"other part ".repeat(60)),
            "AP2112",
            "https://x/ap2112.pdf"
        ));
        // A scan: nothing to read, the file name decides.
        assert!(names_part(&text(""), "AP2112", "https://x/ap2112.pdf"));
        assert!(!names_part(&text(""), "AP2112", "https://x/other.pdf"));
    }

    #[test]
    fn given_up_hosts_are_counted_apart() {
        let a = |url: &str, outcome: Result<&str, &str>| Attempt {
            part: "p".into(),
            manufacturer: "m".into(),
            base: "b".into(),
            url: url.into(),
            outcome: outcome.map(str::to_owned).map_err(str::to_owned),
        };
        let r = report(&[
            a("https://a/1", Ok("sha")),
            a("https://b/1", Err("HTTP 403")),
            a("https://b/2", Err("host given up: HTTP 403")),
            a("https://b/3", Err("host given up: HTTP 403")),
        ]);
        assert_eq!((r.attempted, r.usable), (2, 1));
        assert_eq!(r.hosts_given_up["b"], ("HTTP 403".into(), 2));
        assert_eq!(r.failed["HTTP 403"], 1);
    }
}
