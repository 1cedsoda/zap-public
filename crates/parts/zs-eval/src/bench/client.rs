//! Calls to a chat model: the key, the limits of a run, the kept answers.
//!
//! The key exists in this process only. It is not in the request that is hashed, and everything that comes
//! back or goes wrong passes [`Key::redact`] before it is kept or shown: a proxy may repeat a header in an
//! error.

use super::config::Endpoint;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use zs_model::Hash;

/// The pool is shared with a colleague; the slots are files, so two runs share them too.
pub const PARALLEL: usize = 4;
/// After this many limits in a row the run ends: somebody else needs the pool.
const MAX_LIMITS: u32 = 3;
const LONGEST_WAIT: Duration = Duration::from_secs(120);

pub struct Key(String);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key([key])")
    }
}

fn local(base: &str) -> bool {
    let host = crate::net::host(base).unwrap_or_default();
    let name = host.split(':').next().unwrap_or_default();
    matches!(name, "127.0.0.1" | "localhost")
}

impl Key {
    /// Where the key comes from is configured; what is read there never becomes part of an error.
    pub fn load(
        endpoint: &Endpoint,
        user: &str,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Key, String> {
        if !local(&endpoint.base) && !endpoint.base.starts_with("https://") {
            return Err(format!(
                "{}: a key goes only over https or to this machine",
                endpoint.base
            ));
        }
        if let Some(k) = env("ZS_MODEL_KEY") {
            return Key::new(&k, "ZS_MODEL_KEY");
        }
        match endpoint.key.split_once(':') {
            Some(("env", name)) => {
                let k = env(name).ok_or_else(|| format!("{name} is not set"))?;
                Key::new(&k, name)
            }
            Some(("user-line", path)) => {
                if !local(&endpoint.base) {
                    return Err(format!("the key in {path} is not sent to {}", endpoint.base));
                }
                let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
                let line = text
                    .lines()
                    .find_map(|l| l.split_once('=').filter(|(u, _)| *u == user))
                    .ok_or_else(|| format!("{path} has no line for {user}"))?;
                Key::new(line.1, path)
            }
            _ => Err("key: `user-line:<file>` or `env:<name>`".into()),
        }
    }

    fn new(key: &str, from: &str) -> Result<Key, String> {
        let key = key.trim();
        // Shorter ones could not be redacted without tearing up ordinary text.
        if key.len() < 8 || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(format!("{from} holds no usable key"));
        }
        Ok(Key(key.to_owned()))
    }

    pub fn redact(&self, text: &str) -> String {
        text.replace(&self.0, "[key]")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    /// Part of `output` where the server says so.
    #[serde(default)]
    pub reasoning: u64,
    /// Part of `input`.
    #[serde(default)]
    pub cached: u64,
}

/// A kept answer: one file per request.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Raw {
    pub request: String,
    pub method: String,
    pub case: String,
    pub purpose: String,
    pub endpoint: String,
    pub asked_model: String,
    pub model: String,
    pub at: String,
    pub seconds: f64,
    /// `None` when the server did not say; the limits then count the estimate.
    pub usage: Option<Usage>,
    pub finish: String,
    pub content: String,
    pub response: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub calls: u64,
    pub input: u64,
    pub output: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    pub calls: u64,
    pub input: u64,
    pub output: u64,
}

pub enum Mode {
    /// Only kept answers: `rescore`.
    Offline,
    /// Kept answers, and a sum of what is missing: `--dry-run`.
    Plan,
    Live {
        key: Key,
        limits: Limits,
    },
}

/// Why there is no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Not kept, and this run makes no calls.
    Missing,
    /// The run has reached a limit, its own or the pool's.
    Stopped(String),
    Failed(String),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::Missing => f.write_str("not run"),
            Fault::Stopped(s) => write!(f, "stopped: {s}"),
            Fault::Failed(s) => write!(f, "failed: {s}"),
        }
    }
}

pub struct Request<'a> {
    pub method: &'a str,
    pub case: &'a str,
    /// `pages`, `extract`, `check`, `repair`.
    pub purpose: &'a str,
    pub model: &'a str,
    pub body: &'a Value,
    pub input_estimate: u64,
    pub max_output: u64,
}

pub struct Client {
    pub endpoint: String,
    pub base: String,
    pub mode: Mode,
    /// `~/.cache/zapsourcing/runs`
    pub runs: PathBuf,
    pub backoff: Duration,
    spent: Mutex<Spent>,
    state: Mutex<State>,
    /// Requests already in the plan: a combination asks what its parts ask.
    planned: Mutex<HashSet<String>>,
}

#[derive(Default)]
struct State {
    limits_in_a_row: u32,
    stopped: Option<String>,
}

impl Client {
    pub fn new(endpoint: &str, base: &str, mode: Mode, runs: PathBuf) -> Client {
        Client {
            endpoint: endpoint.to_owned(),
            base: base.trim_end_matches('/').to_owned(),
            mode,
            runs,
            backoff: Duration::from_secs(5),
            spent: Mutex::default(),
            state: Mutex::default(),
            planned: Mutex::default(),
        }
    }

    fn path(&self, method: &str, case: &str, hash: &str) -> PathBuf {
        self.runs.join(method).join(case).join(format!("{hash}.json"))
    }

    /// An answer of an earlier call by the hash of its request.
    pub fn kept(&self, method: &str, case: &str, hash: &str) -> Option<Raw> {
        let b = std::fs::read(self.path(method, case, hash)).ok()?;
        serde_json::from_slice(&b).ok()
    }

    /// What was used, or in a dry run what would be.
    pub fn spent(&self) -> Spent {
        *self.spent.lock().expect("spent")
    }

    pub fn planning(&self) -> bool {
        matches!(self.mode, Mode::Plan)
    }

    pub fn ask(&self, r: &Request<'_>) -> Result<Raw, Fault> {
        let text = serde_json::to_string(r.body).map_err(|e| Fault::Failed(e.to_string()))?;
        let hash = Hash::of(format!("{}\n{text}", self.endpoint).as_bytes())
            .hex()
            .to_owned();
        if let Some(raw) = self.kept(r.method, r.case, &hash) {
            return Ok(raw);
        }
        let path = self.path(r.method, r.case, &hash);
        match &self.mode {
            Mode::Offline => Err(Fault::Missing),
            Mode::Plan => {
                if self.planned.lock().expect("planned").insert(hash) {
                    self.count(r.input_estimate, r.max_output);
                }
                Err(Fault::Missing)
            }
            Mode::Live { key, limits } => {
                let raw = self.send(r, &text, hash, key, limits)?;
                let json = serde_json::to_vec_pretty(&raw).map_err(|e| Fault::Failed(e.to_string()))?;
                crate::truth::write_file(&path, &json).map_err(Fault::Failed)?;
                Ok(raw)
            }
        }
    }

    fn count(&self, input: u64, output: u64) {
        let mut s = self.spent.lock().expect("spent");
        s.calls += 1;
        s.input += input;
        s.output += output;
    }

    /// The whole of what a call may use is set aside before it starts, so that parallel calls cannot
    /// pass a limit together.
    fn reserve(&self, r: &Request<'_>, limits: &Limits) -> Result<(), Fault> {
        if let Some(why) = &self.state.lock().expect("state").stopped {
            return Err(Fault::Stopped(why.clone()));
        }
        let mut s = self.spent.lock().expect("spent");
        for (what, after, most) in [
            ("calls", s.calls + 1, limits.calls),
            ("input tokens", s.input + r.input_estimate, limits.input),
            ("output tokens", s.output + r.max_output, limits.output),
        ] {
            if after > most {
                return Err(Fault::Stopped(format!("the limit of {most} {what}")));
            }
        }
        s.calls += 1;
        s.input += r.input_estimate;
        s.output += r.max_output;
        Ok(())
    }

    fn settle(&self, r: &Request<'_>, used: Option<Usage>) {
        let Some(u) = used else { return };
        let mut s = self.spent.lock().expect("spent");
        s.input = s.input - r.input_estimate + u.input;
        s.output = s.output - r.max_output + u.output;
    }

    fn stop(&self, why: &str) -> Fault {
        let mut s = self.state.lock().expect("state");
        s.stopped.get_or_insert_with(|| why.to_owned());
        Fault::Stopped(why.to_owned())
    }

    fn send(
        &self,
        r: &Request<'_>,
        body: &str,
        hash: String,
        key: &Key,
        limits: &Limits,
    ) -> Result<Raw, Fault> {
        let mut tries = 0;
        loop {
            self.reserve(r, limits)?;
            let started = Instant::now();
            let got = {
                let _slot = self.slot()?;
                // The run may have been stopped while this call waited for its turn.
                if let Some(why) = &self.state.lock().expect("state").stopped {
                    return Err(Fault::Stopped(why.clone()));
                }
                post(&self.base, body, key)
            };
            let seconds = (started.elapsed().as_secs_f64() * 100.0).round() / 100.0;
            let (status, wait, text) = match got {
                Ok(x) => x,
                Err(e) => (0, None, e),
            };
            let text = key.redact(&text);
            let answer: Option<Value> = serde_json::from_str(&text).ok();
            let content = answer
                .as_ref()
                .and_then(|v| v.pointer("/choices/0/message/content"))
                .and_then(Value::as_str);
            let used = answer.as_ref().and_then(usage);
            self.ledger(r, &hash, status, seconds, used);
            if status == 200
                && let (Some(v), Some(content)) = (&answer, content)
            {
                self.settle(r, used);
                self.state.lock().expect("state").limits_in_a_row = 0;
                let s = |p: &str| {
                    v.pointer(p)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                return Ok(Raw {
                    request: hash,
                    method: r.method.to_owned(),
                    case: r.case.to_owned(),
                    purpose: r.purpose.to_owned(),
                    endpoint: self.endpoint.clone(),
                    asked_model: r.model.to_owned(),
                    model: s("/model"),
                    at: chrono::Utc::now().to_rfc3339(),
                    seconds,
                    usage: used,
                    finish: s("/choices/0/finish_reason"),
                    content: content.to_owned(),
                    response: v.clone(),
                });
            }
            // A refused call used nothing; one that broke off may have, so its reservation stays.
            if (400..500).contains(&status) {
                self.settle(r, Some(Usage::default()));
            }
            tries += 1;
            let short: String = text.chars().take(300).collect();
            match status {
                429 => {
                    let n = {
                        let mut s = self.state.lock().expect("state");
                        s.limits_in_a_row += 1;
                        s.limits_in_a_row
                    };
                    let wait = wait.unwrap_or(self.backoff * 2u32.pow(tries.min(6)));
                    if n >= MAX_LIMITS || wait > LONGEST_WAIT {
                        return Err(self.stop(&format!("HTTP 429, {n} in a row: {short}")));
                    }
                    std::thread::sleep(wait);
                }
                401..=403 => return Err(self.stop(&format!("HTTP {status}: {short}"))),
                0 | 500.. if tries < 2 => std::thread::sleep(self.backoff),
                0 => return Err(Fault::Failed(short)),
                200 => return Err(Fault::Failed(format!("no content in the answer: {short}"))),
                _ => return Err(Fault::Failed(format!("HTTP {status}: {short}"))),
            }
        }
    }

    fn slot(&self) -> Result<File, Fault> {
        let dir = self.runs.join("slots");
        let err = |e: std::io::Error| Fault::Failed(format!("{}: {e}", dir.display()));
        std::fs::create_dir_all(&dir).map_err(err)?;
        loop {
            for i in 0..PARALLEL {
                let f = File::options()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .open(dir.join(i.to_string()))
                    .map_err(err)?;
                if f.try_lock().is_ok() {
                    return Ok(f);
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// One line per request that left, also for those without an answer to keep.
    fn ledger(&self, r: &Request<'_>, hash: &str, status: u16, seconds: f64, usage: Option<Usage>) {
        let line = json!({
            "at": chrono::Utc::now().to_rfc3339(), "method": r.method, "case": r.case,
            "purpose": r.purpose, "model": r.model, "request": hash, "status": status,
            "seconds": seconds, "usage": usage,
        });
        let path = self.runs.join("ledger.jsonl");
        let done = File::options()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(format!("{line}\n").as_bytes()));
        if let Err(e) = done {
            eprintln!("{}: {e}", path.display());
        }
    }
}

fn usage(v: &Value) -> Option<Usage> {
    let u = v.get("usage")?;
    let n = |p: &str| u.pointer(p).and_then(Value::as_u64);
    Some(Usage {
        input: n("/prompt_tokens")?,
        output: n("/completion_tokens")?,
        reasoning: n("/completion_tokens_details/reasoning_tokens").unwrap_or(0),
        cached: n("/prompt_tokens_details/cached_tokens").unwrap_or(0),
    })
}

type Reply = (u16, Option<Duration>, String);

fn post(base: &str, body: &str, key: &Key) -> Result<Reply, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(900)))
        .http_status_as_error(false)
        // A redirect would carry the key to another host.
        .max_redirects(0)
        .max_redirects_will_error(false)
        .build()
        .into();
    let mut r = agent
        .post(format!("{base}/chat/completions"))
        .header("authorization", format!("Bearer {}", key.0))
        .header("content-type", "application/json")
        .send(body)
        .map_err(|e| e.to_string())?;
    let wait = r
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok())
        .map(Duration::from_secs);
    let status = r.status().as_u16();
    let text = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
    Ok((status, wait, text))
}

/// Whoever runs this process, as the system knows it: `$USER` could name somebody else's line.
pub fn whoami() -> Result<String, String> {
    let out = std::process::Command::new("/usr/bin/id")
        .arg("-un")
        .output()
        .map_err(|e| format!("id: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn runs(cache_root: &Path) -> PathBuf {
    cache_root.join("runs")
}
