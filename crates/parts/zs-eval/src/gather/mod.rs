//! `zs-eval gather`: the documents of the large training set (`docs/parts/18-evaluation.typ`, "A larger and more
//! varied training set"). Only makers' own public sites, no model. Nothing here shows a document of `test`.

mod alike;
mod category;
mod choose;
mod crawl;
mod library;
mod makers;
mod report;
mod sheet;
mod site;
mod strata;

use crate::docs::{Document, read_lines, write_lines};
use crate::eval::{self, Truth};
use crate::split::{Split, base, stable};
use crate::truth::{Context, toml_file};
use alike::Alike;
use choose::{Item, Set};
use clap::Subcommand;
use crawl::{Fetched, Right};
use makers::{Maker, Makers, place};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use strata::Strata;

const DOCUMENTS: &str = "data/truth/documents.jsonl";
const TEST_ONLY: &str = "data/truth/test-makers.toml";
/// Documents that may be looked at: they never leave `train`.
const OPEN: &str = "data/truth/open.jsonl";

#[derive(Subcommand)]
pub enum Cmd {
    /// Search the makers' sites and download. Goes on where the last run stopped.
    Crawl {
        #[arg(long, default_value_os_t = crate::share().join("upstream"))]
        upstream: PathBuf,
        /// Only these makers (slugs, comma separated), also when their search has ended before.
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// Makers searched at once; a host is never asked twice at a time.
        #[arg(long, default_value_t = 64)]
        makers: usize,
        #[arg(long, default_value_t = 34)]
        max_gb: u64,
        #[arg(long, default_value_t = 690)]
        max_minutes: u64,
        /// With `--only`: look for so many more documents of one kind, by a pattern for addresses and link texts.
        #[arg(long, requires = "only")]
        seek: Option<regex::Regex>,
        #[arg(long, default_value_t = 15)]
        more: usize,
    },
    /// Guess the strata, find copies and families, draw the sets: data/truth/documents.jsonl.
    Sort,
    /// The tables for data/truth/COLLECTION.md.
    Report,
    /// The hashes of `train` documents drawn at random, to look at.
    Sample {
        #[arg(default_value_t = 60)]
        count: usize,
    },
    /// Name so many `train` documents of every category that may be opened, and keep them in `train` for good.
    Open {
        #[arg(default_value_t = 6)]
        per_category: usize,
    },
    /// The guesses for the tuning documents of the earlier sets, with what the library says: to work on a rule
    /// without looking at a new document.
    Guess,
    /// What the rules say now about the `train` documents of the last draw, to work on them without a new one.
    Again,
    /// Move the chosen documents into the datasheet cache and delete the others.
    Prune,
}

/// A line of `data/truth/documents.jsonl`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Row {
    pub sha256: String,
    pub url: String,
    pub maker: String,
    /// The base part number that decides the split, or the file's name where there is none.
    pub part: String,
    pub set: Set,
    /// Order of the draw.
    pub rank: usize,
    /// Stands in for a document of the set that a labeller passes over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reserve: bool,
    /// Copies, revisions and siblings of a sheet share the number.
    pub family: usize,
    pub strata: Strata,
    pub rights: Right,
}

/// A line of `data/truth/open.jsonl`.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Open {
    sha256: String,
    maker: String,
    #[serde(default)]
    part: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    pages: u32,
    #[serde(default)]
    language: String,
    why: String,
}

const OPENED_EARLY: &str = "opened before the draw";

fn opened(x: &Context<'_>) -> Result<Vec<Open>, String> {
    let path = x.root.join(OPEN);
    if path.is_file() {
        read_lines(&path)
    } else {
        Ok(Vec::new())
    }
}

/// The items of the last draw, for the report.
fn pool() -> PathBuf {
    crawl::dir().join("pool.jsonl")
}

fn open(x: &Context<'_>, per_category: usize) -> Result<(), String> {
    #[derive(Serialize)]
    struct Line<'a> {
        #[serde(flatten)]
        open: &'a Open,
        path: PathBuf,
    }
    let rows: Vec<Row> = read_lines(&x.root.join(DOCUMENTS))?;
    let mut list = opened(x)?;
    for c in category::load(x.root)? {
        let mut have = list.iter().filter(|o| o.category == c.id).count();
        for r in rows
            .iter()
            .filter(|r| r.set == Set::Train && r.strata.category == c.id)
        {
            if have >= per_category {
                break;
            }
            if list.iter().any(|o| o.sha256 == r.sha256) {
                continue;
            }
            list.push(Open {
                sha256: r.sha256.clone(),
                maker: r.maker.clone(),
                part: r.part.clone(),
                category: c.id.clone(),
                pages: r.strata.pages,
                language: r.strata.languages.first().cloned().unwrap_or_default(),
                why: "drawn for train".into(),
            });
            have += 1;
        }
    }
    write_lines(&x.root.join(OPEN), &list)?;
    let from = crawl::cache();
    let lines: Vec<Line<'_>> = list
        .iter()
        .map(|o| Line {
            open: o,
            path: if x.cache.has(&o.sha256) {
                x.cache.pdf_path(&o.sha256)
            } else {
                from.pdf_path(&o.sha256)
            },
        })
        .collect();
    let path = crawl::dir().join("open-train.jsonl");
    write_lines(&path, &lines)?;
    println!("{} documents may be opened: {}", list.len(), path.display());
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct TestOnly {
    makers: BTreeSet<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Guess {
    sha256: String,
    version: u32,
    raw: strata::Raw,
}

pub fn run(cmd: &Cmd, x: &Context<'_>) -> Result<u8, String> {
    let makers = Makers::load(x.root)?;
    match cmd {
        Cmd::Crawl {
            upstream,
            only,
            makers: jobs,
            max_gb,
            max_minutes,
            seek,
            more,
        } => {
            let links = library::links(upstream);
            if links.is_empty() {
                return Err(format!("no library links under {}", upstream.display()));
            }
            let limits = crawl::Limits {
                seek: seek.clone().map(|r| (r, *more)),
                jobs: *jobs,
                bytes: max_gb * 1_000_000_000,
                deadline: Duration::from_secs(max_minutes * 60),
            };
            let old = read_lines(&x.cache.attempts())?;
            crawl::crawl(&makers, links, &old, only, &limits)?;
        }
        Cmd::Sort => sort(x, &makers)?,
        Cmd::Open { per_category } => open(x, *per_category)?,
        Cmd::Report => print!("{}", tables(x, &makers)?),
        Cmd::Sample { count } => {
            let mut rows: Vec<Row> = read_lines(&x.root.join(DOCUMENTS))?;
            rows.retain(|r| r.set == Set::Train);
            rows.sort_by_key(|r| stable(&format!("strata-check-1|{}", r.sha256)));
            for r in rows.iter().take(*count) {
                println!("{}", r.sha256);
            }
        }
        Cmd::Guess => {
            let silver = read_lines(&x.root.join("data/eval/silver.jsonl"))?;
            let mut cases = eval::cases(x.documents.clone(), x.gold.clone(), silver, Vec::new())?;
            cases.retain(|c| c.split == Split::Dev);
            let lines = each(&cases, x.jobs, |c| {
                let s = earlier(x, &c.doc).ok()?;
                let library = match &c.truth {
                    Truth::Silver(l) => format!("{} pins, {:?}", l.terminals, l.package),
                    _ => String::new(),
                };
                let s = serde_json::to_string(&s).ok()?;
                Some(format!("{} {} {s} {library}", c.doc.sha256, c.doc.part))
            });
            for l in lines.into_iter().flatten() {
                println!("{l}");
            }
        }
        Cmd::Again => {
            let rows: Vec<Row> = read_lines(&x.root.join(DOCUMENTS))?;
            let train: HashMap<&str, &Row> = rows
                .iter()
                .filter(|r| r.set == Set::Train)
                .map(|r| (r.sha256.as_str(), r))
                .collect();
            let of = |f: &Fetched| train.get(f.outcome.as_deref().unwrap_or_default()).copied();
            let mut list = usable(x.jobs, &makers, |sha| train.contains_key(sha))?;
            list.retain(|f| of(f).is_some());
            let now = guesses(x, &list, &makers)?;
            for (f, s) in list.iter().zip(&now) {
                if let Some(r) = of(f) {
                    println!("{} {} {}", r.sha256, r.strata.category, s.category);
                }
            }
        }
        Cmd::Prune => prune(x)?,
    }
    Ok(0)
}

/// `f` of every item on several threads, in order.
fn each<T: Sync, R: Send>(items: &[T], jobs: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let (next, out) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(x) = items.get(i) else { break };
                    let r = f(x);
                    out.lock().expect("results").push((i, r));
                }
            });
        }
    });
    let mut out = out.into_inner().expect("results");
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, r)| r).collect()
}

/// The usable documents, each once and with its rights record.
fn usable(jobs: usize, makers: &Makers, wanted: impl Fn(&str) -> bool) -> Result<Vec<Fetched>, String> {
    {
        let kinds = kinds(makers);
        let reserved: BTreeSet<String> = crawl::reserved_hosts()?;
        let cache = crawl::cache();
        let mut list: Vec<Fetched> = crawl::fetched()?;
        list.retain(|f| {
            f.outcome
                .as_ref()
                .ok()
                .or(f.file.as_ref())
                .is_some_and(|sha| wanted(sha))
                && f.right.as_ref().is_some_and(|r| {
                    !reserved.contains(&place(&f.url)) && !reserved.contains(&place(&r.final_url))
                })
        });
        // The rules may have changed since the download.
        let taken = each(&list, jobs, |f| {
            let sha = f.outcome.as_ref().ok().or(f.file.as_ref())?;
            let end = f.right.as_ref().map_or("", |r| &r.final_url);
            let name = format!("{} {end} {}", f.url, f.text);
            let text = crawl::legible(&cache, sha).ok()?;
            let drawings = kinds.get(f.maker.as_str()).is_some_and(|m| sheet::draws(&m.kind));
            sheet::reject(&text, &name, f.from == "library", drawings)
                .is_none()
                .then(|| sha.clone())
        });
        let mut out: Vec<Fetched> = list
            .into_iter()
            .zip(taken)
            .filter_map(|(mut f, sha)| {
                f.outcome = Ok(sha?);
                Some(f)
            })
            .collect();
        // Of several addresses the library is the better one: it names the part.
        out.sort_by_key(|f| (f.from != "library", f.url.clone()));
        let mut seen = HashSet::new();
        out.retain(|f| seen.insert(f.outcome.clone().unwrap_or_default()));
        out.sort_by_key(|f| f.outcome.clone().unwrap_or_default());
        Ok(out)
    }
}

fn kinds(makers: &Makers) -> HashMap<&str, &Maker> {
    makers.all.iter().map(|m| (m.slug.as_str(), m)).collect()
}

fn file_name(url: &str) -> String {
    let path = crate::net::path(url);
    let path = path.split('?').next().unwrap_or(&path);
    let last = path.rsplit('/').find(|p| !p.is_empty()).unwrap_or(path);
    let last = url::form_urlencoded::parse(last.replace('+', "%2B").as_bytes())
        .map(|(k, v)| format!("{k}{v}"))
        .collect::<String>();
    let low = last.to_lowercase();
    last[..low
        .rfind(".pdf")
        .filter(|i| last.is_char_boundary(*i))
        .unwrap_or(last.len())]
        .to_owned()
}

/// The base part numbers a document goes by, the telling one first: the library's name of the part, then the
/// words with letters and digits in the file name and the title.
fn bases(f: &Fetched, title: &str, front: &str) -> Vec<String> {
    let mut out = Vec::new();
    let alnum = |s: &str| -> String {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_uppercase()
    };
    if f.from == "library"
        && let Some((_, name)) = f.text.split_once('/')
        && name.chars().any(|c| c.is_ascii_digit())
    {
        // Footprints and generic symbols have names of their own, which no sheet knows.
        let b = base(name);
        if alnum(&format!("{} {front}", f.url)).contains(&alnum(&b)) {
            out.push(b);
        }
    }
    let word = site::re!(r"[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*");
    let last = f.right.as_ref().map(|r| file_name(&r.final_url));
    for source in [file_name(&f.url), last.unwrap_or_default(), title.to_owned()] {
        for m in word.find_iter(&source) {
            let w = m.as_str();
            if w.len() >= 4
                && w.chars().any(|c| c.is_ascii_digit())
                && w.chars().any(|c| c.is_ascii_alphabetic())
            {
                out.push(base(w));
            }
        }
    }
    if out.is_empty() {
        out.push(file_name(&f.url).to_uppercase());
    }
    let mut seen = HashSet::new();
    out.retain(|b| seen.insert(b.clone()));
    out.truncate(12);
    out
}

fn guesses(x: &Context<'_>, list: &[Fetched], makers: &Makers) -> Result<Vec<Strata>, String> {
    let path = crawl::dir().join("strata.jsonl");
    // An older version has other fields: it is made anew.
    let had: HashMap<String, strata::Raw> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Guess>(l).ok())
        .filter(|g| g.version == strata::VERSION)
        .map(|g| (g.sha256, g.raw))
        .collect();
    let (cache, kinds) = (crawl::cache(), kinds(makers));
    let got = each(list, x.jobs, |f| -> Result<_, String> {
        let sha = f.outcome.clone()?;
        let text = cache.text(&sha)?;
        let raw = match had.get(&sha) {
            Some(r) => r.clone(),
            None => strata::raw(&cache.pdf_path(&sha), &text, &cache.facts(&sha)?),
        };
        let end = f.right.as_ref().map_or("", |r| &r.final_url);
        let from = if f.from == "library" { "" } else { &f.from };
        let strata = strata::finish(
            &raw,
            &text,
            &format!("{} {}", file_name(&f.url), f.text),
            &format!(
                "{} {} {}",
                crate::net::path(from),
                crate::net::path(&f.url),
                crate::net::path(end)
            ),
            kinds.get(f.maker.as_str()).map_or("links", |m| &m.kind),
        );
        Ok((
            Guess {
                sha256: sha,
                version: strata::VERSION,
                raw,
            },
            strata,
        ))
    });
    let (raws, out): (Vec<Guess>, Vec<Strata>) = got
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .unzip();
    // Those not asked for this time stay known.
    let mut all = had;
    all.extend(raws.into_iter().map(|g| (g.sha256, g.raw)));
    let mut all: Vec<Guess> = all
        .into_iter()
        .map(|(sha256, raw)| Guess {
            sha256,
            version: strata::VERSION,
            raw,
        })
        .collect();
    all.sort_by(|a, b| a.sha256.cmp(&b.sha256));
    write_lines(&path, &all)?;
    Ok(out)
}
fn check(x: &Context<'_>) -> Result<report::Check, String> {
    let path = x.root.join("data/truth/strata-check.toml");
    if path.is_file() {
        toml_file(&path)
    } else {
        Ok(report::Check::default())
    }
}
fn sort(x: &Context<'_>, makers: &Makers) -> Result<(), String> {
    let check = check(x)?;
    let seen: HashMap<&str, &report::Seen> = check.document.iter().map(|d| (d.sha256.as_str(), d)).collect();
    let of = |f: &Fetched| seen.get(f.outcome.as_deref().unwrap_or_default()).copied();
    let mut list = usable(x.jobs, makers, |_| true)?;
    list.retain(|f| of(f).is_none_or(|d| d.other.is_none()));
    eprintln!("{} usable documents", list.len());
    let mut strata = guesses(x, &list, makers)?;
    for (s, f) in strata.iter_mut().zip(&list) {
        if let Some(c) = of(f).and_then(|d| d.category.clone()) {
            s.category = c;
        }
    }
    let cache = crawl::cache();
    let silver = read_lines(&x.root.join("data/eval/silver.jsonl"))?;
    let cases = eval::cases(x.documents.clone(), x.gold.clone(), silver, Vec::new())?;
    let mut by_sha: HashMap<String, Split> = HashMap::new();
    let mut by_part: HashMap<(String, String), Split> = HashMap::new();
    let mut seen_houses: BTreeSet<String> = BTreeSet::new();
    for c in &cases {
        let mpn = match &c.truth {
            Truth::Gold(g) => &g.mpn,
            Truth::Silver(s) => &s.mpn,
            Truth::Values(s) => &s.mpn,
        };
        by_sha.insert(c.doc.sha256.clone(), c.split);
        by_part.insert((c.doc.manufacturer.clone(), base(mpn)), c.split);
        seen_houses.insert(makers.house(&c.doc.manufacturer).to_owned());
    }
    let open_ones = opened(x)?;
    for o in &open_ones {
        by_sha.insert(o.sha256.clone(), Split::Dev);
        if o.why == OPENED_EARLY {
            seen_houses.insert(makers.house(&o.maker).to_owned());
        }
    }
    let open_ones: HashSet<&str> = open_ones.iter().map(|o| o.sha256.as_str()).collect();
    let read = each(&list, x.jobs, |f| -> Result<_, String> {
        let sha = f.outcome.clone()?;
        let text = cache.text(&sha)?;
        let mut print = alike::print(&text);
        if sheet::word_count(&text) < 400 {
            print.ink = alike::ink(&cache.pdf_path(&sha));
        }
        let front: String = (0..3).map(|p| sheet::page_string(&text, p)).collect();
        Ok((bases(f, &sheet::title(&text), &front), print))
    });
    let (names, mut prints): (Vec<Vec<String>>, Vec<alike::Print>) = read
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .unzip();
    let slugs: Vec<&str> = list.iter().map(|f| f.maker.as_str()).collect();
    let pairs = alike::pairs(&mut prints, &slugs);
    drop(prints);
    // The same part of the same maker is one family, whatever the sheets look like.
    let mut same_part: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut joined: Vec<(usize, usize)> = pairs.iter().map(|(a, b, _)| (*a, *b)).collect();
    for (i, n) in names.iter().enumerate() {
        if let Some(first) = same_part.insert((slugs[i], &n[0]), i) {
            joined.push((first, i));
        }
    }
    let families = alike::groups(list.len(), joined.into_iter());
    // Of copies and revisions one is kept: the one an earlier set has, else the latest.
    let copies = alike::groups(
        list.len(),
        pairs
            .iter()
            .filter(|(_, _, a)| *a == Alike::Copy)
            .map(|(a, b, _)| (*a, *b)),
    );
    let mut best: HashMap<usize, usize> = HashMap::new();
    for (i, group) in copies.iter().enumerate() {
        let value = |i: usize| {
            let sha = list[i].outcome.clone().unwrap_or_default();
            (by_sha.contains_key(&sha), strata[i].year.unwrap_or(0), sha)
        };
        let b = best.entry(*group).or_insert(i);
        if value(i) > value(*b) {
            *b = i;
        }
    }
    let kept: Vec<usize> = (0..list.len()).filter(|i| best[&copies[*i]] == *i).collect();
    let mut size: BTreeMap<usize, usize> = BTreeMap::new();
    for i in &kept {
        *size.entry(families[*i]).or_default() += 1;
    }
    println!(
        "{} copies and revisions left out, {} documents in {} families, the largest of {}",
        list.len() - kept.len(),
        kept.len(),
        size.len(),
        size.values().max().unwrap_or(&0)
    );
    let mut torn = 0;
    let mut items = Vec::new();
    let mut from = Vec::new();
    for i in kept {
        let f = &list[i];
        let sha = f.outcome.clone()?;
        let mut known: BTreeSet<Split> = names[i]
            .iter()
            .filter_map(|b| by_part.get(&(f.maker.clone(), b.clone())))
            .copied()
            .collect();
        known.extend(by_sha.get(&sha));
        let open = open_ones.contains(sha.as_str());
        if open {
            known = [Split::Dev].into();
        }
        if known.len() > 1 {
            torn += 1;
            continue;
        }
        from.push(i);
        items.push(Item {
            sha,
            maker: f.maker.clone(),
            house: makers.house(&f.maker).to_owned(),
            base: names[i][0].clone(),
            strata: strata[i].clone(),
            known: known.into_iter().next(),
            open,
            family: families[i],
        });
    }
    println!("{torn} name parts of both earlier sides and are left out");
    // Drawn once: a later run with more documents must not move a maker.
    let path = x.root.join(TEST_ONLY);
    let only = if path.is_file() {
        toml_file::<TestOnly>(&path)?.makers
    } else {
        let makers = choose::test_only(&items, &seen_houses);
        let text = toml::to_string(&TestOnly {
            makers: makers.clone(),
        })
        .map_err(|e| e.to_string())?;
        let head = "# Makers that occur in `test` only, drawn by hash (`zs-eval gather sort`) before a document of theirs was opened.\n";
        std::fs::write(&path, format!("{head}{text}")).map_err(|e| e.to_string())?;
        makers
    };
    let categories = category::load(x.root)?;
    let mut rows: Vec<Row> = choose::choose(&items, &only, &categories)
        .into_iter()
        .filter_map(|d| {
            let (item, f) = (&items[d.item], &list[from[d.item]]);
            Some(Row {
                sha256: item.sha.clone(),
                url: f.url.clone(),
                maker: item.maker.clone(),
                part: item.base.clone(),
                set: d.set,
                rank: d.rank,
                reserve: d.reserve,
                family: item.family,
                strata: item.strata.clone(),
                rights: f.right.clone()?,
            })
        })
        .collect();
    rows.sort_by_key(|r| (r.set, r.rank));
    write_lines(&x.root.join(DOCUMENTS), &rows)?;
    write_lines(&pool(), &items)?;
    println!(
        "{} makers in test only\n\n{}\n{}",
        only.len(),
        report::categories(&categories, &strata, &items, &rows, makers),
        report::quotas(&rows, &items)
    );
    Ok(())
}

/// The same guess for a document of the earlier sets.
fn earlier(x: &Context<'_>, d: &Document) -> Result<Strata, String> {
    {
        let text = x.cache.text(&d.sha256)?;
        let raw = strata::raw(&x.cache.pdf_path(&d.sha256), &text, &x.cache.facts(&d.sha256)?);
        let name = format!("{} {}", file_name(&d.url), d.part);
        Ok(strata::finish(&raw, &text, &name, "", "links"))
    }
}

fn tables(x: &Context<'_>, makers: &Makers) -> Result<String, String> {
    let rows: Vec<Row> = read_lines(&x.root.join(DOCUMENTS))?;
    // The cached documents of the earlier sets, by the same script.
    let before = each(&x.documents, x.jobs, |d| -> Result<_, String> {
        Ok((makers.house(&d.manufacturer).to_owned(), earlier(x, d)?))
    });
    let before: Vec<(String, Strata)> = before.into_iter().filter_map(Result::ok).collect();
    let of = |set: Set| -> Vec<(&str, &Strata)> {
        rows.iter()
            .filter(|r| r.set == set && !r.reserve)
            .map(|r| (makers.house(&r.maker), &r.strata))
            .collect()
    };
    let columns = [
        report::Column {
            title: "Before",
            rows: before.iter().map(|(m, s)| (m.as_str(), s)).collect(),
        },
        report::Column {
            title: "`train`",
            rows: of(Set::Train),
        },
        report::Column {
            title: "`dev`",
            rows: of(Set::Dev),
        },
        report::Column {
            title: "`test`",
            rows: of(Set::Test),
        },
    ];
    let items: Vec<Item> = read_lines(&pool())?;
    let all = guesses(x, &usable(x.jobs, makers, |_| true)?, makers)?;
    Ok(format!(
        "## Categories\n\n{}\n## Quotas\n\n{}\n## Variety\n\n{}\n## Accuracy\n\n{}\n## Failures\n\n{}\n## Makers\n\n{}",
        report::categories(&category::load(x.root)?, &all, &items, &rows, makers),
        report::quotas(&rows, &items),
        report::variety(&columns),
        report::accuracy(&check(x)?, &rows),
        report::failures(&crawl::fetched()?, &crawl::done()?, makers),
        report::per_maker(&rows)
    ))
}

fn prune(x: &Context<'_>) -> Result<(), String> {
    let rows: Vec<Row> = read_lines(&x.root.join(DOCUMENTS))?;
    let from = crawl::cache();
    let (mut moved, mut bytes) = (0, 0);
    for r in &rows {
        if !x.cache.has(&r.sha256) {
            x.cache.put(&from.pdf(&r.sha256)?)?;
            moved += 1;
        }
        bytes += x.cache.pdf(&r.sha256)?.len();
    }
    let mut deleted = 0;
    for sub in ["datasheets".to_owned(), "eval".to_owned()] {
        let dir = crawl::dir().join(sub);
        if dir.is_dir() {
            deleted += std::fs::read_dir(&dir).map_or(0, Iterator::count);
            std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
    }
    println!(
        "{moved} documents moved to the cache, {:.1} GB in the sets; {deleted} entries of the search deleted",
        bytes as f64 / 1e9
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_a_document() {
        let f = |from: &str, text: &str, url: &str| Fetched {
            maker: "m".into(),
            url: url.into(),
            from: from.into(),
            text: text.into(),
            outcome: Ok("x".into()),
            file: None,
            right: None,
        };
        let b = bases(
            &f(
                "library",
                "kicad:Reg/AP2112K-3.3",
                "https://m.com/a/ds_AP2112.pdf?v=2",
            ),
            "",
            "",
        );
        assert_eq!(b[0], "AP2112");
        let b = bases(
            &f("https://m.com/p", "", "https://m.com/STM32F103C8T6.pdf"),
            "",
            "",
        );
        assert_eq!(b, ["STM32F103"]);
        let b = bases(&f("https://m.com/p", "", "https://m.com/relays.pdf"), "", "");
        assert_eq!(b, ["RELAYS"]);
        let b = bases(
            &f("library", "kicad:Relay_THT/Relay_X_40.31", "https://m.com/G5.pdf"),
            "",
            "Relay G5 of 16 A",
        );
        assert_eq!(b, ["G5"]);
    }
}
