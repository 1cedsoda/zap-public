//! Recorded source answers, so two runs of the pipelines differ only through the code (`docs/parts/17-model-v2.typ`,
//! "The loop is the test"). A [`ReplaySet`] is a directory with one answer per request, named by the hash of
//! the request; [`Recording`] fills it, [`Replay`] serves it and never touches the network.
//!
//! The answers are supplier data that must not be redistributed, so a set stays on the machine that recorded
//! it. Only its [`Manifest`], which holds hashes and no locators, is meant for the repository.

use crate::http::{self, Transport};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zs_model::Hash;

const ANSWERS: &str = "answers";
const UPSTREAM: &str = "upstream";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub body: String,
}

impl Request {
    pub fn get(url: &str) -> Request {
        Request {
            method: "GET",
            url: url.to_owned(),
            body: String::new(),
        }
    }

    pub fn post(url: &str, body: &str) -> Request {
        Request {
            method: "POST",
            url: url.to_owned(),
            body: body.to_owned(),
        }
    }

    pub fn key(&self) -> String {
        let text = format!("{}\n{}\n{}", self.method, self.url, self.body);
        Hash::of(text.as_bytes()).hex().to_owned()
    }
}

impl std::fmt::Display for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.method, self.url)?;
        if !self.body.is_empty() {
            write!(f, " {}", self.body)?;
        }
        Ok(())
    }
}

/// What is known about one recorded answer; the bytes lie next to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recorded {
    pub method: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// `None` when the source refused for good (404), which is an answer too.
    pub hash: Option<Hash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub size: u64,
    /// `live`, or where the bytes were taken from instead of asking the source again.
    pub origin: String,
}

/// The identity of a set: enough to tell whether two machines replay the same answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub name: String,
    /// Offline sources by directory: the commit of the checkout, or a hash over its files.
    pub upstream: BTreeMap<String, String>,
    /// Request key to answer hash, or to the recorded refusal.
    pub answers: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct ReplaySet {
    dir: PathBuf,
}

impl ReplaySet {
    /// An existing set.
    pub fn open(dir: &Path) -> Result<ReplaySet, String> {
        if !dir.join(ANSWERS).is_dir() {
            return Err(format!("{}: no replay set here", dir.display()));
        }
        Ok(ReplaySet { dir: dir.into() })
    }

    pub fn create(dir: &Path) -> Result<ReplaySet, String> {
        fs::create_dir_all(dir.join(ANSWERS)).map_err(|e| format!("{}: {e}", dir.display()))?;
        ReplaySet::open(dir)
    }

    /// The offline sources recorded with the answers.
    pub fn upstream(&self) -> PathBuf {
        self.dir.join(UPSTREAM)
    }

    fn path(&self, key: &str, ext: &str) -> PathBuf {
        self.dir.join(ANSWERS).join(format!("{key}.{ext}"))
    }

    pub fn contains(&self, r: &Request) -> bool {
        self.path(&r.key(), "json").is_file()
    }

    /// The recorded answer: the bytes, or the refusal as `Err` inside; `None` if never recorded.
    pub fn answer(&self, r: &Request) -> Result<Option<Result<Vec<u8>, String>>, String> {
        let key = r.key();
        let Ok(meta) = fs::read(self.path(&key, "json")) else {
            return Ok(None);
        };
        let meta: Recorded = serde_json::from_slice(&meta).map_err(|e| format!("replay {key}: {e}"))?;
        let Some(hash) = meta.hash else {
            return Ok(Some(Err(meta.error.unwrap_or_default())));
        };
        let bytes = fs::read(self.path(&key, "body")).map_err(|e| format!("replay {key}: {e}"))?;
        if Hash::of(&bytes) != hash {
            return Err(format!("replay {key}: the answer does not match its hash"));
        }
        Ok(Some(Ok(bytes)))
    }

    pub fn put(&self, r: &Request, answer: Result<&[u8], &str>, origin: &str) -> Result<(), String> {
        let key = r.key();
        let meta = Recorded {
            method: r.method.into(),
            url: r.url.clone(),
            body: r.body.clone(),
            hash: answer.ok().map(Hash::of),
            error: answer.err().map(str::to_owned),
            size: answer.map_or(0, |b| b.len() as u64),
            origin: origin.into(),
        };
        // The metadata is what makes an answer exist, so it is written last.
        if let Ok(bytes) = answer {
            write(&self.path(&key, "body"), bytes)?;
        }
        let meta = serde_json::to_vec_pretty(&meta).map_err(|e| e.to_string())?;
        write(&self.path(&key, "json"), &meta)
    }

    /// Every recorded answer by request key.
    pub fn entries(&self) -> Result<BTreeMap<String, Recorded>, String> {
        let mut out = BTreeMap::new();
        for e in fs::read_dir(self.dir.join(ANSWERS)).map_err(|e| e.to_string())? {
            let path = e.map_err(|e| e.to_string())?.path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let key = path.file_stem().unwrap_or_default().to_string_lossy();
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            let meta = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            out.insert(key.into_owned(), meta);
        }
        Ok(out)
    }

    /// Copy the offline sources into the set, so a `git pull` in the live checkout does not move the
    /// baseline. A source already in the set stays as recorded.
    pub fn record_upstream(&self, from: &Path) -> Result<(), String> {
        let mut versions = self.upstream_versions()?;
        let Ok(dirs) = fs::read_dir(from) else {
            return Ok(());
        };
        for d in dirs {
            let src = d.map_err(|e| e.to_string())?.path();
            let name = src.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if !src.is_dir() || versions.contains_key(&name) {
                continue;
            }
            let to = self.upstream().join(&name);
            let io = |e: std::io::Error| format!("{}: {e}", src.display());
            copy_tree(&src, &to).map_err(io)?;
            let version = match commit(&src) {
                Some(c) => c,
                None => {
                    let mut files = BTreeMap::new();
                    hash_tree(&to, "", &mut files).map_err(io)?;
                    let text: String = files.iter().map(|(p, h)| format!("{p} {h}\n")).collect();
                    Hash::of(text.as_bytes()).0
                }
            };
            versions.insert(name, version);
        }
        let json = serde_json::to_vec_pretty(&versions).map_err(|e| e.to_string())?;
        write(&self.dir.join("upstream.json"), &json)
    }

    fn upstream_versions(&self) -> Result<BTreeMap<String, String>, String> {
        match fs::read(self.dir.join("upstream.json")) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("upstream.json: {e}")),
            Err(_) => Ok(BTreeMap::new()),
        }
    }

    pub fn manifest(&self) -> Result<Manifest, String> {
        let answers = self
            .entries()?
            .into_iter()
            .map(|(k, r)| {
                let v = match r.hash {
                    Some(h) => h.0,
                    None => format!("refused: {}", r.error.unwrap_or_default()),
                };
                (k, v)
            })
            .collect();
        Ok(Manifest {
            name: self
                .dir
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            upstream: self.upstream_versions()?,
            answers,
        })
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)
        .and_then(|()| fs::rename(&tmp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The commit a checkout is at, read from its files: the head is a hash or names a ref.
fn commit(checkout: &Path) -> Option<String> {
    let git = checkout.join(".git");
    let head = fs::read_to_string(git.join("HEAD")).ok()?;
    let Some(name) = head.trim().strip_prefix("ref: ") else {
        return Some(head.trim().to_owned());
    };
    if let Ok(h) = fs::read_to_string(git.join(name)) {
        return Some(h.trim().to_owned());
    }
    let packed = fs::read_to_string(git.join("packed-refs")).ok()?;
    packed
        .lines()
        .find_map(|l| l.strip_suffix(name).map(|h| h.trim().to_owned()))
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let name = e.file_name();
        // The history is the larger half of a checkout and no provider reads it.
        if name == ".git" {
            continue;
        }
        if e.file_type()?.is_dir() {
            copy_tree(&e.path(), &to.join(&name))?;
        } else if e.path().is_file() {
            fs::copy(e.path(), to.join(&name))?;
        }
    }
    Ok(())
}

fn hash_tree(dir: &Path, rel: &str, files: &mut BTreeMap<String, Hash>) -> std::io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        let path = format!("{rel}/{}", e.file_name().to_string_lossy());
        if e.file_type()?.is_dir() {
            hash_tree(&e.path(), &path, files)?;
        } else {
            files.insert(path, Hash::of(&fs::read(e.path())?));
        }
    }
    Ok(())
}

/// Requests a replay had no answer for. Shared, because the providers own their transports.
#[derive(Clone, Debug, Default)]
pub struct Unanswered(Arc<Mutex<Vec<String>>>);

impl Unanswered {
    fn add(&self, r: &Request, why: &str) -> String {
        let text = format!("{r}: {why}");
        let mut list = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !list.contains(&text) {
            list.push(text.clone());
        }
        text
    }

    pub fn list(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Serves a set. A request it does not know fails and is remembered: to the pipelines it looks like any
/// other source error, so the run has to ask [`Unanswered`] whether it was complete.
pub struct Replay {
    pub set: ReplaySet,
    pub unanswered: Unanswered,
}

impl Replay {
    fn serve(&self, r: &Request) -> Result<Vec<u8>, String> {
        match self.set.answer(r) {
            Ok(Some(a)) => a,
            Ok(None) => Err(self.unanswered.add(r, "not in the replay set")),
            Err(e) => Err(self.unanswered.add(r, &e)),
        }
    }
}

impl Transport for Replay {
    fn post_json(&mut self, url: &str, body: &str) -> Result<String, String> {
        text(self.serve(&Request::post(url, body))?)
    }

    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        self.serve(&Request::get(url))
    }

    fn send(&mut self, _: &http::Request) -> Result<http::Answer, String> {
        Err(NOT_RECORDED.into())
    }
}

/// Serves what a set holds and asks `live` for the rest, at most one request per `pause`.
pub struct Recording<T: Transport> {
    pub set: ReplaySet,
    pub unanswered: Unanswered,
    pub live: T,
    pub pause: Duration,
    last: Option<Instant>,
}

impl<T: Transport> Recording<T> {
    pub fn new(set: ReplaySet, live: T, unanswered: Unanswered) -> Recording<T> {
        Recording {
            set,
            unanswered,
            live,
            pause: Duration::from_secs(1),
            last: None,
        }
    }

    fn serve(
        &mut self,
        r: &Request,
        ask: impl FnOnce(&mut T) -> Result<Vec<u8>, String>,
    ) -> Result<Vec<u8>, String> {
        if let Some(a) = self.set.answer(r)? {
            return a;
        }
        if let Some(t) = self.last {
            std::thread::sleep(self.pause.saturating_sub(t.elapsed()));
        }
        let answer = ask(&mut self.live);
        self.last = Some(Instant::now());
        match &answer {
            Ok(b) => self.set.put(r, Ok(b), "live")?,
            Err(e) if refused(e) => self.set.put(r, Err(e), "live")?,
            // A timeout says nothing about the source; recording it would freeze the accident.
            Err(e) => {
                self.unanswered.add(r, e);
            }
        }
        answer
    }
}

/// Calls with credentials go to distributors whose terms forbid storing an answer (`Obligation::NoStore`), so
/// a set can neither hold nor serve them.
const NOT_RECORDED: &str = "calls with credentials are not recorded";
/// Whether an error is the source's lasting answer.
fn refused(error: &str) -> bool {
    ["http status: 404", "http status: 410"]
        .iter()
        .any(|s| error.contains(s))
}

fn text(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

impl<T: Transport> Transport for Recording<T> {
    fn post_json(&mut self, url: &str, body: &str) -> Result<String, String> {
        let r = Request::post(url, body);
        text(self.serve(&r, |t| t.post_json(url, body).map(String::into_bytes))?)
    }

    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        self.serve(&Request::get(url), |t| t.get(url))
    }

    fn send(&mut self, _: &http::Request) -> Result<http::Answer, String> {
        Err(NOT_RECORDED.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Failing(&'static str);

    impl Transport for Failing {
        fn post_json(&mut self, _: &str, _: &str) -> Result<String, String> {
            Err(self.0.into())
        }
        fn get(&mut self, _: &str) -> Result<Vec<u8>, String> {
            Err(self.0.into())
        }
        fn send(&mut self, _: &http::Request) -> Result<http::Answer, String> {
            Err(self.0.into())
        }
    }

    fn set() -> (tempfile::TempDir, ReplaySet) {
        let dir = tempfile::tempdir().unwrap();
        let set = ReplaySet::create(dir.path()).unwrap();
        (dir, set)
    }

    #[test]
    fn a_recording_is_served_again_without_the_source() {
        let (_dir, set) = set();
        let mut live = http::Recorded::default();
        live.answers.insert("https://a/x.pdf".into(), b"%PDF".to_vec());
        live.answers.insert(
            http::Recorded::post_key("https://a/s", "{\"k\":1}"),
            b"{}".to_vec(),
        );
        let mut rec = Recording::new(set.clone(), live, Unanswered::default());
        rec.pause = Duration::ZERO;
        for _ in 0..2 {
            assert_eq!(rec.get("https://a/x.pdf").unwrap(), b"%PDF");
            assert_eq!(rec.post_json("https://a/s", "{\"k\":1}").unwrap(), "{}");
        }
        assert_eq!(rec.live.calls.len(), 2, "the second round came from the set");

        let mut replay = Replay {
            set: set.clone(),
            unanswered: Unanswered::default(),
        };
        assert_eq!(replay.get("https://a/x.pdf").unwrap(), b"%PDF");
        assert_eq!(replay.post_json("https://a/s", "{\"k\":1}").unwrap(), "{}");
        assert!(replay.unanswered.list().is_empty());
        assert!(replay.post_json("https://a/s", "{\"k\":2}").is_err());
        assert_eq!(replay.unanswered.list().len(), 1);
        assert_eq!(set.manifest().unwrap().answers.len(), 2);
    }

    #[test]
    fn a_refusal_is_an_answer_and_a_timeout_is_not() {
        let (_dir, set) = set();
        let un = Unanswered::default();
        let mut gone = Recording::new(set.clone(), Failing("http status: 404"), un.clone());
        assert!(gone.get("https://a/gone").is_err());
        assert!(un.list().is_empty());
        let mut slow = Recording::new(set.clone(), Failing("timeout: global"), un.clone());
        assert!(slow.get("https://a/slow").is_err());
        assert_eq!(un.list().len(), 1);
        assert!(set.contains(&Request::get("https://a/gone")));
        assert!(!set.contains(&Request::get("https://a/slow")));
        let mut replay = Replay {
            set,
            unanswered: Unanswered::default(),
        };
        assert_eq!(replay.get("https://a/gone").unwrap_err(), "http status: 404");
        assert!(replay.unanswered.list().is_empty());
    }

    #[test]
    fn a_damaged_answer_is_not_served() {
        let (dir, set) = set();
        let r = Request::get("https://a/x");
        set.put(&r, Ok(b"right"), "live").unwrap();
        let body = dir.path().join(ANSWERS).join(format!("{}.body", r.key()));
        fs::write(body, b"wrong").unwrap();
        let mut replay = Replay {
            set,
            unanswered: Unanswered::default(),
        };
        assert!(replay.get("https://a/x").is_err());
        assert_eq!(replay.unanswered.list().len(), 1);
    }

    #[test]
    fn upstream_is_pinned_by_commit_or_content() {
        let (_dir, set) = set();
        let up = tempfile::tempdir().unwrap();
        for d in ["lib/.git/refs/heads", "lib/sub", "rows"] {
            fs::create_dir_all(up.path().join(d)).unwrap();
        }
        fs::write(up.path().join("lib/.git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(up.path().join("lib/.git/refs/heads/main"), "abc\n").unwrap();
        fs::write(up.path().join("lib/sub/a"), "a").unwrap();
        fs::write(up.path().join("rows/r.jsonl"), "{}").unwrap();
        set.record_upstream(up.path()).unwrap();
        let first = set.manifest().unwrap();
        assert_eq!(first.upstream["lib"], "abc");
        assert!(first.upstream["rows"].starts_with("sha256:"));
        assert!(set.upstream().join("lib/sub/a").is_file());
        assert!(!set.upstream().join("lib/.git").exists());
        fs::write(up.path().join("lib/.git/refs/heads/main"), "def\n").unwrap();
        set.record_upstream(up.path()).unwrap();
        assert_eq!(set.manifest().unwrap(), first, "a later pull changes nothing");
    }
}
