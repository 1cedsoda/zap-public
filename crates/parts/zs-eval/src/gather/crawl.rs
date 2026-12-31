//! The search on the makers' sites: library links first, then sitemaps and product pages, under the rules of
//! `net`. Everything asked and every answer goes to logs in the cache, so that a second run asks nothing twice.

use super::library::Link;
use super::makers::{Maker, Makers, place, start, storage};
use super::sheet;
use super::site;
use crate::collect::{Attempt, is_pdf};
use crate::docs::{Cache, read_lines};
use crate::net::{Polite, Reply, host};
use crate::split::stable;
use crate::truth::rights;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use zs_extract::PageText;

/// One address that was asked for as a document.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fetched {
    pub maker: String,
    pub url: String,
    /// The page or library part that names it.
    pub from: String,
    pub text: String,
    pub outcome: Result<String, String>,
    /// The hash of a PDF that was looked at and not taken: a better rule can judge it again without a request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<Right>,
}

/// The rights record. A document with a reservation has none: it is not kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Right {
    pub final_url: String,
    pub checked: String,
    pub status: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    pub robots: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub robots_ai_agents_disallowed: Vec<String>,
    pub tdmrep: String,
    pub reservations: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Visited {
    maker: String,
    url: String,
    outcome: Result<(), String>,
    papers: Vec<(String, String)>,
    pages: Vec<(String, i32)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Refused {
    host: String,
    why: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Done {
    pub maker: String,
    pub usable: usize,
    pub pages: usize,
    pub why: String,
}

pub struct Limits {
    /// Go on only with papers and pages whose address or link text matches, for so many more documents.
    pub seek: Option<(Regex, usize)>,
    pub jobs: usize,
    pub bytes: u64,
    pub deadline: Duration,
}

pub fn dir() -> PathBuf {
    crate::docs::cache_root().join("collect")
}

/// The documents of this package lie apart until the sets are drawn: most are not kept.
pub fn cache() -> Cache {
    Cache::new(dir())
}

pub fn fetched() -> Result<Vec<Fetched>, String> {
    log(&dir().join("documents.jsonl"))
}

/// Turned down by an earlier version of the rules, which did not note the file.
fn judged_blindly(f: &Fetched) -> bool {
    f.file.is_none()
        && site::paper_score(&f.url, &f.text) >= 0
        && matches!(&f.outcome, Err(e) if JUDGED.contains(&e.as_str()))
}

const JUDGED: &[&str] = &[
    "no text and no telling name",
    "another kind of document",
    "not a datasheet by its words",
];

/// The document as a rule sees it: a scan is read first.
pub fn legible(cache: &Cache, sha: &str) -> Result<PageText, String> {
    let text = cache.text(sha)?;
    Ok(if sheet::word_count(&text) < 25 * text.pages.len().min(10) {
        super::strata::read_first_page(&cache.pdf_path(sha))
    } else {
        text
    })
}
pub fn done() -> Result<Vec<Done>, String> {
    log(&dir().join("makers.jsonl"))
}

/// Hosts whose pages turned out to reserve after something was taken from them.
pub fn reserved_hosts() -> Result<BTreeSet<String>, String> {
    Ok(log::<Refused>(&dir().join("refused.jsonl"))?
        .into_iter()
        .filter(|r| r.why.starts_with("reservation"))
        .map(|r| r.host)
        .collect())
}
fn log<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Vec<T>, String> {
    if path.is_file() {
        read_lines(path)
    } else {
        Ok(Vec::new())
    }
}

struct Log(Mutex<std::fs::File>);

impl Log {
    fn open(path: &Path) -> Result<Log, String> {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map(|f| Log(Mutex::new(f)))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    fn add<T: Serialize>(&self, row: &T) {
        if let Ok(mut line) = serde_json::to_string(row) {
            line.push('\n');
            // One write per line: a killed run leaves no half line between two others.
            let _ = self.0.lock().expect("log").write_all(line.as_bytes());
        }
    }
}

/// What a host says about reservations as a whole.
#[derive(Clone)]
struct HostRights {
    tdmrep: Option<Value>,
    said: String,
    reserved: Option<String>,
}

struct Search<'a> {
    net: Polite,
    makers: &'a Makers,
    cache: &'a Cache,
    refused: Mutex<BTreeMap<String, String>>,
    rights: Mutex<HashMap<String, HostRights>>,
    today: String,
    bytes: AtomicU64,
    limits: &'a Limits,
    started: Instant,
    documents: Log,
    visits: Log,
    refusals: Log,
}

/// An address and the text of its link.
type Named = (String, String);

fn refusal(why: &str) -> bool {
    [
        "HTTP 401", "HTTP 403", "HTTP 407", "HTTP 429", "HTTP 451", "CAPTCHA",
    ]
    .iter()
    .any(|r| why.ends_with(r))
}

impl Search<'_> {
    fn over(&self) -> Option<&'static str> {
        if self.started.elapsed() > self.limits.deadline {
            Some("time is up")
        } else if self.bytes.load(Ordering::Relaxed) > self.limits.bytes {
            Some("space is up")
        } else {
            None
        }
    }

    /// One request, if the maker's domain has not refused one before.
    /// One request, if the host has not refused one before.
    fn once(&self, url: &str) -> Result<Reply, String> {
        let place = place(url);
        if let Some(why) = self.refused.lock().expect("refused").get(&place) {
            return Err(format!("host given up: {why}"));
        }
        let got = self.net.once(url);
        if let Some(why) = host(url).and_then(|h| self.net.given_up(&h))
            && refusal(&why)
        {
            self.refuse(place, why);
        }
        got
    }

    fn refuse(&self, host: String, why: String) {
        let mut refused = self.refused.lock().expect("refused");
        if refused.insert(host.clone(), why.clone()).is_none() {
            self.refusals.add(&Refused { host, why });
        }
    }

    /// The host's own word on text and data mining, asked before any document of it.
    fn host_rights(&self, url: &str) -> Result<HostRights, String> {
        let h = host(url).ok_or("not a URL")?;
        if let Some(r) = self.rights.lock().expect("rights").get(&h) {
            return Ok(r.clone());
        }
        let scheme = url.split("://").next().unwrap_or("https");
        let at = format!("{scheme}://{h}/.well-known/tdmrep.json");
        let mut r = HostRights {
            tdmrep: None,
            said: String::new(),
            reserved: None,
        };
        if storage(url) {
            r.said = format!("{h}: rented storage, not asked");
        } else {
            r.said = match self.once(&at) {
                Ok(a) if a.status == 200 => match serde_json::from_slice::<Value>(&a.body) {
                    Ok(v) => {
                        r.tdmrep = Some(v);
                        format!("{h}: found")
                    }
                    Err(_) => format!("{h}: none (no JSON)"),
                },
                Ok(a) if a.to.is_some() => format!("{h}: none (redirect)"),
                Ok(a) => format!("{h}: none (HTTP {})", a.status),
                Err(e) if e == "robots.txt disallows" => format!("{h}: not readable ({e})"),
                Err(e) => return Err(e),
            };
            if let Some(w) = host(url).and_then(|h| self.net.given_up(&h)) {
                return Err(format!("host given up: {w}"));
            }
        }
        r.reserved = self
            .net
            .robots_text(&h)
            .and_then(|t| rights::in_robots(&t).into_iter().next());
        self.rights.lock().expect("rights").insert(h, r.clone());
        Ok(r)
    }

    /// A page of a host reserves: nothing more is taken from there.
    fn reserve(&self, url: &str) {
        {
            self.refuse(place(url), "reservation: meta tag of a page".into());
        }
    }

    /// An address with its redirects, each step on a site of the maker and free of reservations.
    fn follow(&self, maker: &Maker, url: &str) -> Result<(Reply, Right), String> {
        let mut url = url.replace(' ', "%20");
        let mut right = Right {
            final_url: String::new(),
            checked: self.today.clone(),
            status: 0,
            content_type: None,
            robots: "allowed".into(),
            robots_ai_agents_disallowed: Vec::new(),
            tdmrep: String::new(),
            reservations: Vec::new(),
        };
        for _ in 0..6 {
            if !self.makers.may_ask(maker, &url) {
                return Err(format!(
                    "leaves the maker's sites: {}",
                    host(&url).unwrap_or_default()
                ));
            }
            let of_host = self.host_rights(&url)?;
            let path = crate::net::path(&url);
            if let Some(why) = &of_host.reserved {
                return Err(format!("reservation: {why}"));
            }
            if of_host.tdmrep.as_ref().and_then(|v| rights::in_tdmrep(v, &path)) == Some(true) {
                return Err("reservation: tdmrep.json".into());
            }
            if !right.tdmrep.contains(&of_host.said) {
                if !right.tdmrep.is_empty() {
                    right.tdmrep.push_str("; ");
                }
                right.tdmrep.push_str(&of_host.said);
            }
            let r = self.once(&url)?;
            if let Some(why) = rights::in_headers(&r.headers).into_iter().next() {
                return Err(format!("reservation: {why}"));
            }
            if let Some(text) = host(&url).and_then(|h| self.net.robots_text(&h)) {
                for a in rights::ai_agents_kept_out(&text, &path) {
                    if !right.robots_ai_agents_disallowed.contains(&a) {
                        right.robots_ai_agents_disallowed.push(a);
                    }
                }
            }
            if let Some(to) = &r.to {
                url = to.replace(' ', "%20");
                continue;
            }
            if r.status != 200 {
                return Err(format!("HTTP {}", r.status));
            }
            right.final_url = url;
            right.status = r.status;
            right.content_type = r
                .headers
                .iter()
                .find(|(k, _)| k == "content-type")
                .map(|(_, v)| v.clone());
            return Ok((r, right));
        }
        Err("too many redirects".into())
    }

    /// The hash of the stored file, and why it is not taken.
    fn keep(
        &self,
        body: &[u8],
        name: &str,
        linked: bool,
        drawings: bool,
    ) -> Result<(String, Option<&'static str>), String> {
        let meta = zs_extract::facts::raw_metadata(body).map_err(|_| "unreadable PDF")?;
        if let Some(why) = rights::in_metadata(&meta).into_iter().next() {
            return Err(format!("reservation: {why}"));
        }
        let sha = self.cache.put(body)?;
        let words = sheet::word_count(&self.cache.text(&sha).map_err(|_| "unreadable PDF")?) as u64;
        self.bytes
            .fetch_add(body.len() as u64 + words * 110, Ordering::Relaxed);
        let why = sheet::reject(&legible(self.cache, &sha)?, name, linked, drawings);
        Ok((sha, why))
    }
}

struct Site<'a> {
    s: &'a Search<'a>,
    maker: &'a Maker,
    /// Papers by address: text, page that links it.
    papers: BTreeMap<String, (String, String)>,
    pages: BTreeMap<String, i32>,
    asked: HashSet<String>,
    visited: HashSet<String>,
    /// Per kind of page: visits, papers found.
    shapes: HashMap<String, (u32, u32)>,
    shas: HashSet<String>,
    usable: usize,
}

const MAX_KNOWN: usize = 30_000;

impl Site<'_> {
    fn learn(&mut self, v: &Visited) {
        self.visited.insert(v.url.clone());
        let new = v
            .papers
            .iter()
            .filter(|(u, t)| !self.papers.contains_key(u) && site::paper_score(u, t) >= 0)
            .count();
        let shape = self.shapes.entry(site::shape(&v.url)).or_default();
        shape.0 += 1;
        shape.1 += new as u32;
        for (u, t) in &v.papers {
            if self.papers.len() < MAX_KNOWN {
                self.papers
                    .entry(u.clone())
                    .or_insert_with(|| (t.clone(), v.url.clone()));
            }
        }
        for (u, s) in &v.pages {
            if self.pages.len() < MAX_KNOWN {
                self.pages.entry(u.clone()).or_insert(*s);
            }
        }
    }

    fn sort_links(&self, list: Vec<Named>) -> (Vec<Named>, Vec<(String, i32)>) {
        let (mut papers, mut pages) = (Vec::new(), Vec::new());
        for (u, t) in list {
            if self.papers.contains_key(&u) || self.pages.contains_key(&u) || u == *"" {
                continue;
            }
            if site::names_pdf(&u) || site::may_be_paper(&u, &t) {
                if self.s.makers.may_ask(self.maker, &u) {
                    papers.push((u, t));
                }
            } else if !site::skipped(&u) && !storage(&u) && self.s.makers.may_ask(self.maker, &u) {
                let score = site::page_score(&u, &t);
                pages.push((u, score));
            }
        }
        (papers, pages)
    }

    fn note(&mut self, url: &str, outcome: Result<Vec<(String, String)>, String>) {
        let (outcome, (papers, pages)) = match outcome {
            Ok(l) => (Ok(()), self.sort_links(l)),
            Err(e) => (Err(e), (Vec::new(), Vec::new())),
        };
        let v = Visited {
            maker: self.maker.slug.clone(),
            url: url.to_owned(),
            outcome,
            papers,
            pages,
        };
        self.s.visits.add(&v);
        self.learn(&v);
    }

    fn visit(&mut self, url: &str) {
        let got = self.s.follow(self.maker, url).map(|(r, right)| {
            if is_pdf(&r.body) {
                return vec![(url.to_owned(), String::new())];
            }
            let html = site::decode(&r.headers, &r.body);
            if site::reserves(&html) {
                self.s.reserve(&right.final_url);
                return Vec::new();
            }
            if html.contains("<urlset") || html.contains("<sitemapindex") {
                return site::sitemap(&html)
                    .0
                    .into_iter()
                    .map(|u| (u, String::new()))
                    .collect();
            }
            site::links(&html, &right.final_url)
        });
        self.note(url, got);
    }

    /// The sitemaps of a site: robots.txt names them, or they lie at the usual place.
    fn sitemaps(&mut self, start: &str) {
        let Some(h) = host(start) else { return };
        let named: Vec<String> = self
            .s
            .net
            .robots_text(&h)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let (k, v) = l.split_once(':')?;
                (k.trim().eq_ignore_ascii_case("sitemap")).then(|| v.trim().to_owned())
            })
            .take(4)
            .collect();
        let mut open = if named.is_empty() {
            let scheme = start.split("://").next().unwrap_or("https");
            vec![format!("{scheme}://{h}/sitemap.xml")]
        } else {
            named
        };
        for _ in 0..16 {
            // The ones that name products first.
            open.sort_by_key(|u| (site::page_score(u, ""), std::cmp::Reverse(stable(u))));
            let Some(url) = open.pop() else { return };
            if url.ends_with(".gz") {
                continue;
            }
            match self.s.follow(self.maker, &url) {
                Ok((r, right)) => {
                    let (list, index) = site::sitemap(&site::decode(&r.headers, &r.body));
                    if index {
                        self.note(&url, Ok(Vec::new()));
                        open.extend(list);
                    } else {
                        // Every kind of page the site has, not its first two thousand.
                        let mut list: Vec<(String, String)> = list
                            .into_iter()
                            .filter(|u| *u != right.final_url)
                            .map(|u| (u, String::new()))
                            .collect();
                        list.sort_by_key(|(u, _)| stable(u));
                        list.truncate(3000);
                        self.note(&url, Ok(list));
                    }
                }
                Err(e) => self.note(&url, Err(e)),
            }
        }
    }

    fn sought(&self, s: &str) -> bool {
        let low = || s.to_lowercase();
        self.s
            .limits
            .seek
            .as_ref()
            .is_none_or(|(r, _)| r.is_match(&low()))
    }

    fn next_page(&self) -> Option<String> {
        self.pages
            .iter()
            .filter(|(u, _)| !self.visited.contains(*u))
            .max_by_key(|(u, s)| {
                let (visits, papers) = self.shapes.get(&site::shape(u)).copied().unwrap_or_default();
                // Pages of a kind that led to papers come first, those of a barren kind last.
                let yields = match (visits, papers) {
                    (0, _) => 1,
                    (v, 0) => -i32::try_from(v / 4).unwrap_or(9).min(9),
                    (v, p) if p >= v => 4,
                    _ => 2,
                };
                let seeks = self.s.limits.seek.is_some() && self.sought(u);
                (**s + yields + if seeks { 20 } else { 0 }, stable(u))
            })
            .map(|(u, _)| u.clone())
    }

    /// The papers not asked for yet: the likely ones first, and of each page one after the other's.
    fn queue(&self) -> Vec<(String, String, String)> {
        let mut of_page: BTreeMap<&str, Vec<(&String, &String)>> = BTreeMap::new();
        for (u, (t, from)) in &self.papers {
            if !self.asked.contains(u)
                && site::paper_score(u, t) >= 0
                && self.sought(&format!("{u} {t} {from}"))
            {
                of_page.entry(from).or_default().push((u, t));
            }
        }
        let mut out = Vec::new();
        for (from, mut list) in of_page {
            list.sort_by_key(|(u, t)| (-site::paper_score(u, t), !site::names_pdf(u), stable(u)));
            for (rank, (u, t)) in list.into_iter().enumerate() {
                let class = i32::from(!site::names_pdf(u)) - site::paper_score(u, t).min(1);
                out.push((rank, class, stable(u), u.clone(), t.clone(), from.to_owned()));
            }
        }
        out.sort();
        out.into_iter().map(|(_, _, _, u, t, f)| (u, t, f)).collect()
    }

    /// Ask for a paper. A page in its place may link the paper itself.
    fn fetch(&mut self, url: &str, text: &str, from: &str, linked: bool) {
        if !self.asked.insert(url.to_owned()) {
            return;
        }
        let (mut right, mut file) = (None, None);
        let outcome = self.s.follow(self.maker, url).and_then(|(r, rt)| {
            if !is_pdf(&r.body) {
                let html = site::decode(&r.headers, &r.body);
                let list = site::links(&html, &rt.final_url)
                    .into_iter()
                    .filter(|(u, _)| site::names_pdf(u))
                    .collect();
                self.note(url, Ok(list));
                return Err("not a PDF".into());
            }
            let name = format!("{url} {} {text}", rt.final_url);

            let drawings = sheet::draws(&self.maker.kind);
            let (sha, why) = self.s.keep(&r.body, &name, linked, drawings)?;
            right = Some(rt);
            if let Some(why) = why {
                file = Some(sha);
                return Err(why.to_owned());
            }
            Ok(sha)
        });
        if let Ok(sha) = &outcome
            && self.shas.insert(sha.clone())
        {
            self.usable += 1;
        }
        self.s.documents.add(&Fetched {
            maker: self.maker.slug.clone(),
            url: url.to_owned(),
            from: from.to_owned(),
            text: text.to_owned(),
            outcome,
            file,
            right,
        });
    }

    fn dead(&self) -> Option<String> {
        let refused = self.s.refused.lock().expect("refused");
        let mut why = None;
        for s in &self.maker.sites {
            let url = start(s);
            let gone = refused
                .get(&place(&url))
                .cloned()
                .or_else(|| host(&url).and_then(|h| self.s.net.given_up(&h)))?;
            why = Some(gone);
        }
        why
    }

    fn run(&mut self, links: &[Link]) -> String {
        let (want, had) = match &self.s.limits.seek {
            Some((_, more)) => (self.usable + more, self.visited.len()),
            None => (self.maker.want, 0),
        };
        // Many pins first: no other source has so many of them.
        let mut links: Vec<&Link> = links.iter().collect();
        links.retain(|l| self.sought(&format!("{} {}", l.url, l.part)));
        links.sort_by_key(|l| (l.pins <= 100, l.pins != usize::MAX, stable(&l.url)));
        let mut failures = 0;
        for l in links {
            if self.usable >= want || failures > 3 * want {
                break;
            }
            if let Some(w) = self.s.over() {
                return w.into();
            }
            let before = self.usable;
            self.fetch(&l.url, &l.part, "library", true);
            failures += usize::from(self.usable == before);
        }
        if self.usable >= want {
            return "enough".into();
        }
        if self.maker.sites.is_empty() {
            return "library links only".into();
        }
        for s in self.maker.sites.clone() {
            let start = start(&s);

            if self.visited.contains(&start) && self.visited.len() > 6 {
                continue;
            }
            self.visit(&start);
            if let Some(plain) = start.strip_prefix("https://")
                && host(&start).is_some_and(|h| self.s.net.without_tls(&h))
            {
                let plain = format!("http://{plain}");
                self.visit(&plain);
                self.sitemaps(&plain);
            } else {
                self.sitemaps(&start);
            }
        }
        let mut asked = 0;
        for budget in [60, 150, 300, 500] {
            while self.visited.len() < had + budget && self.queue().len() < 6 * want {
                if let Some(w) = self.s.over() {
                    return w.into();
                }
                if let Some(w) = self.dead() {
                    return format!("given up: {w}");
                }
                let Some(p) = self.next_page() else { break };
                self.visit(&p);
            }
            for (u, t, from) in self.queue() {
                if self.usable >= want {
                    return "enough".into();
                }
                if let Some(w) = self.s.over() {
                    return w.into();
                }
                if asked >= 6 * want {
                    return "enough papers that are no datasheets".into();
                }
                self.fetch(&u, &t, &from, false);
                asked += 1;
            }
        }
        match self.dead() {
            Some(w) => format!("given up: {w}"),
            None => "nothing more found".into(),
        }
    }
}

/// Hosts that refused in earlier collections: a refusal has no end date.
fn refused_before(old: &[Attempt]) -> Vec<Refused> {
    old.iter()
        .filter_map(|a| {
            let e = a.outcome.as_ref().err()?;
            refusal(e).then(|| Refused {
                host: place(&a.url),
                why: e.trim_start_matches("host given up: ").to_owned(),
            })
        })
        .collect()
}

pub fn crawl(
    makers: &Makers,
    links: Vec<Link>,
    old: &[Attempt],
    only: &[String],
    limits: &Limits,
) -> Result<(), String> {
    let d = dir();
    std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    let done: HashSet<String> = log::<Done>(&d.join("makers.jsonl"))?
        .into_iter()
        .map(|m| m.maker)
        .collect();
    let documents = fetched()?;
    let mut visits: HashMap<String, Vec<Visited>> = HashMap::new();
    for v in log::<Visited>(&d.join("pages.jsonl"))? {
        if !done.contains(&v.maker) || only.contains(&v.maker) {
            visits.entry(v.maker.clone()).or_default().push(v);
        }
    }
    let mut refused: BTreeMap<String, String> = BTreeMap::new();
    let refusals = Log::open(&d.join("refused.jsonl"))?;
    for r in log::<Refused>(&d.join("refused.jsonl"))? {
        refused.insert(r.host, r.why);
    }
    for r in refused_before(old) {
        if refused.insert(r.host.clone(), r.why.clone()).is_none() {
            refusals.add(&r);
        }
    }
    // What was dead or no PDF at the last collection is not asked for again.
    let gone: HashSet<&str> = old
        .iter()
        .filter(|a| matches!(&a.outcome, Err(e) if !e.starts_with("host given up") && e != "part not named in the document"))
        .map(|a| a.url.as_str())
        .collect();
    let mut of_maker: HashMap<String, Vec<Link>> = HashMap::new();
    for l in links {
        if let Some(m) = makers.of(&l.url)
            && !gone.contains(l.url.as_str())
        {
            of_maker.entry(m.to_owned()).or_default().push(l);
        }
    }
    for m in &makers.all {
        let given = m.links.iter().map(|url| Link {
            url: url.clone(),
            part: format!(
                "list/{}",
                url.rsplit('/').next().unwrap_or(url).trim_end_matches(".pdf")
            ),
            pins: usize::MAX,
        });
        of_maker.entry(m.slug.clone()).or_default().extend(given);
    }
    let size = |p: PathBuf| -> u64 {
        std::fs::read_dir(p).map_or(0, |d| {
            d.filter_map(|e| e.ok()?.metadata().ok()).map(|m| m.len()).sum()
        })
    };
    let had = size(d.join("datasheets"))
        + size(
            d.join("eval")
                .join(format!("text-v{}", zs_extract::PAGES_VERSION)),
        );
    let cache = cache();
    let search = Search {
        net: Polite::default(),
        makers,
        cache: &cache,
        refused: Mutex::new(refused),
        rights: Mutex::default(),
        today: chrono::Utc::now().format("%Y-%m-%d").to_string(),
        bytes: AtomicU64::new(had),
        limits,
        started: Instant::now(),
        documents: Log::open(&d.join("documents.jsonl"))?,
        visits: Log::open(&d.join("pages.jsonl"))?,
        refusals,
    };
    let finished = Log::open(&d.join("makers.jsonl"))?;
    let mut order: Vec<&Maker> = makers
        .all
        .iter()
        .filter(|m| {
            if only.is_empty() {
                !done.contains(&m.slug)
            } else {
                only.contains(&m.slug)
            }
        })
        .collect();
    // The long searches must not begin last.
    order.sort_by_key(|m| (std::cmp::Reverse(m.want), stable(&m.slug)));
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..limits.jobs {
            scope.spawn(|| {
                while let Some(m) = order.get(next.fetch_add(1, Ordering::SeqCst)) {
                    if search.over().is_some() {
                        return;
                    }
                    let mut site = Site {
                        s: &search,
                        maker: m,
                        papers: BTreeMap::new(),
                        pages: BTreeMap::new(),
                        asked: HashSet::new(),
                        visited: HashSet::new(),
                        shapes: HashMap::new(),
                        shas: HashSet::new(),
                        usable: 0,
                    };
                    for v in visits.get(&m.slug).into_iter().flatten() {
                        site.learn(v);
                    }
                    for f in documents
                        .iter()
                        .filter(|f| f.maker == m.slug && !judged_blindly(f))
                    {
                        site.asked.insert(f.url.clone());
                        if let Ok(sha) = &f.outcome
                            && site.shas.insert(sha.clone())
                        {
                            site.usable += 1;
                        }
                    }
                    let none = Vec::new();
                    let why = site.run(of_maker.get(&m.slug).unwrap_or(&none));
                    eprintln!(
                        "{}: {} usable, {} pages, {} papers known, {why}",
                        m.slug,
                        site.usable,
                        site.visited.len(),
                        site.papers.len()
                    );
                    if !why.ends_with(" is up") {
                        finished.add(&Done {
                            maker: m.slug.clone(),
                            usable: site.usable,
                            pages: site.visited.len(),
                            why,
                        });
                    }
                }
            });
        }
    });
    eprintln!(
        "{:.1} GB of documents and text, {} min",
        search.bytes.load(Ordering::Relaxed) as f64 / 1e9,
        search.started.elapsed().as_secs() / 60
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_refusals_outlive_a_run() {
        let a = |e: &str| Attempt {
            part: "p".into(),
            manufacturer: "m".into(),
            base: "b".into(),
            url: "https://cdn.m.com/x.pdf".into(),
            outcome: Err(e.into()),
        };
        let r = refused_before(&[
            a("host given up: HTTP 403"),
            a("host given up: timeout"),
            a("HTTP 404"),
        ]);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].host.as_str(), r[0].why.as_str()), ("cdn.m.com", "HTTP 403"));
    }
}
