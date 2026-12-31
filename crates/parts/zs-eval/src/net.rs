//! Downloads that a host's operator would not mind: robots.txt first, one request per second and host,
//! and no second try once a host refuses.

use regex::Regex;
use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const AGENT: &str = concat!(
    "zapsourcing-eval/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/1cedsoda/zap; datasheet extraction tests)"
);
const TOKEN: &str = "zapsourcing-eval";
const MIN_DELAY: Duration = Duration::from_millis(1100);
/// A longer crawl delay than this is a polite no.
const MAX_DELAY: Duration = Duration::from_secs(30);
const MAX_BYTES: u64 = 64 * 1024 * 1024;

pub fn host(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].rsplit('@').next()?.to_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Path and query of a URL.
pub fn path(url: &str) -> String {
    url.split_once("://")
        .and_then(|(_, r)| r.find('/').map(|i| r[i..].to_owned()))
        .unwrap_or_else(|| "/".into())
}

/// A robots.txt pattern (`*`, `$`) against a path; TDMRep uses the same ones.
pub fn matches(pattern: &str, path: &str) -> bool {
    let (body, end) = match pattern.strip_suffix('$') {
        Some(p) => (p, "$"),
        None => (pattern, ""),
    };
    let re: Vec<String> = body.split('*').map(regex::escape).collect();
    Regex::new(&format!("^{}{end}", re.join(".*"))).is_ok_and(|r| r.is_match(path))
}

/// Whether a robots.txt lets another crawler have a path.
pub fn allows(robots: &str, agent: &str, path: &str) -> bool {
    Robots::parse(robots, &agent.to_lowercase()).allows(path)
}

/// One answer on the way to a document, without its body.
pub struct Hop {
    pub url: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
}

/// One answer with its body. A redirect is not followed: the caller decides whether it may be.
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub to: Option<String>,
}

impl Status for Reply {
    fn status(&self) -> u16 {
        self.status
    }
}

/// A page that asks for proof of a human instead of answering. A form with a CAPTCHA on an ordinary page is none.
pub fn challenge(headers: &[(String, String)], body: &[u8]) -> bool {
    const MARKS: &[&str] = &[
        "cf-chl-",
        "_cf_chl_opt",
        "incapsula incident id",
        "pardon our interruption",
        "px-captcha",
        "captcha-delivery.com",
        "sec-if-cpt-container",
        "/_sec/cp_challenge",
        "awswafintegration",
        "aliyun_waf",
        "please complete the security check",
        "verify you are human",
        "are you a robot",
        "<title>人机验证",
        "<title>访问验证",
        "<title>安全验证",
    ];
    if headers
        .iter()
        .any(|(k, _)| k == "cf-mitigated" || k == "x-amzn-waf-action")
    {
        return true;
    }
    // Challenge pages are small; a long page that quotes such a word is an ordinary one. The script that a
    // protection service puts into every page is no challenge either.
    if body.len() > 60_000 || body.starts_with(b"%PDF") {
        return false;
    }
    let text = String::from_utf8_lossy(body).to_lowercase();
    MARKS.iter().any(|m| text.contains(m))
}
/// The rules of a robots.txt that apply to us.
#[derive(Clone, Debug, Default, PartialEq)]
struct Robots {
    /// (allow, pattern)
    rules: Vec<(bool, String)>,
    delay: Option<Duration>,
}

impl Robots {
    fn parse(text: &str, token: &str) -> Robots {
        let (mut ours, mut any) = (None::<Robots>, Robots::default());
        let mut agents: Vec<String> = Vec::new();
        let mut in_rules = false;
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or_default();
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let (key, value) = (key.trim().to_lowercase(), value.trim());
            if key == "user-agent" {
                if in_rules {
                    agents.clear();
                    in_rules = false;
                }
                agents.push(value.to_lowercase());
                if token.starts_with(&value.to_lowercase()) && !value.is_empty() {
                    ours.get_or_insert_with(Robots::default);
                }
                continue;
            }
            in_rules = true;
            let add = |r: &mut Robots| match key.as_str() {
                "allow" | "disallow" if !value.is_empty() => {
                    r.rules.push((key == "allow", value.to_owned()));
                }
                "crawl-delay" => {
                    r.delay = value
                        .parse::<f64>()
                        .ok()
                        .map(|s| Duration::from_secs_f64(s.clamp(0.0, 1e6)));
                }
                _ => {}
            };
            for a in &agents {
                if a == "*" {
                    add(&mut any);
                } else if !a.is_empty() && token.starts_with(a.as_str()) {
                    add(ours.get_or_insert_with(Robots::default));
                }
            }
        }
        ours.unwrap_or(any)
    }

    /// The longest matching rule decides, `Allow` on a tie (RFC 9309).
    fn allows(&self, path: &str) -> bool {
        self.rules
            .iter()
            .filter(|(_, p)| matches(p, path))
            .max_by_key(|(allow, p)| (p.len(), *allow))
            .is_none_or(|(allow, _)| *allow)
    }
}

#[derive(Default)]
struct Host {
    robots: Option<Robots>,
    /// The file as served, for what it says beyond our rules.
    robots_text: Option<String>,
    last: Option<Instant>,
    /// Why nothing is asked of this host any more.
    dead: Option<String>,
    /// Failures in a row that look like the host's and not the file's.
    failures: u32,
}

enum Answer {
    Body(u16, Vec<u8>),
    Redirect(String),
}

trait Status {
    fn status(&self) -> u16;
}

impl Status for Answer {
    fn status(&self) -> u16 {
        match self {
            Answer::Body(s, _) => *s,
            Answer::Redirect(_) => 302,
        }
    }
}

impl Status for Hop {
    fn status(&self) -> u16 {
        self.status
    }
}

pub struct Polite {
    agent: ureq::Agent,
    hosts: Mutex<HashMap<String, Arc<Mutex<Host>>>>,
}

impl Default for Polite {
    fn default() -> Polite {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(40)))
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent(AGENT)
            .build();
        Polite {
            agent: config.into(),
            hosts: Mutex::default(),
        }
    }
}

impl Polite {
    /// A document by URL, following redirects under the rules of each host on the way. The error is a
    /// short reason, equal for equal causes, so a run can count them.
    pub fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        let mut url = url.replace(' ', "%20");
        for _ in 0..6 {
            match self.step(&url)? {
                Answer::Redirect(to) => url = to,
                Answer::Body(200, b) => return Ok(b),
                Answer::Body(s, _) => return Err(format!("HTTP {s}")),
            }
        }
        Err("too many redirects".into())
    }

    fn host(&self, name: &str) -> Arc<Mutex<Host>> {
        let mut hosts = self.hosts.lock().expect("hosts lock");
        hosts.entry(name.to_owned()).or_default().clone()
    }

    /// The answers on the way to a document: their headers only, the bodies are not read.
    pub fn look(&self, url: &str) -> Result<Vec<Hop>, String> {
        let mut url = url.replace(' ', "%20");
        let mut hops = Vec::new();
        for _ in 0..6 {
            let hop = self.ask(&url, |h, delay| {
                let r = self.call(&url, h, delay)?;
                Ok(Hop {
                    url: url.clone(),
                    status: r.status().as_u16(),
                    headers: r
                        .headers()
                        .iter()
                        .map(|(k, v)| {
                            let v = String::from_utf8_lossy(v.as_bytes()).into_owned();
                            (k.as_str().to_owned(), v)
                        })
                        .collect(),
                })
            })?;
            let to = hop
                .headers
                .iter()
                .find(|(k, _)| k == "location" && (300..400).contains(&hop.status))
                .map(|(_, v)| join(&url, v));
            hops.push(hop);
            match to {
                Some(t) => url = t,
                None => return Ok(hops),
            }
        }
        Err("too many redirects".into())
    }

    /// The robots.txt of a host that was asked for something before.
    pub fn robots_text(&self, name: &str) -> Option<String> {
        let host = self.host(name);
        let h = host.lock().expect("host lock");
        h.robots_text.clone()
    }

    /// Whether a host may be asked over plain HTTP after HTTPS found nobody there. A refusal stays one.
    pub fn without_tls(&self, name: &str) -> bool {
        let host = self.host(name);
        let mut h = host.lock().expect("host lock");
        let nobody = h
            .dead
            .as_deref()
            .is_some_and(|d| matches!(d, "connection refused or reset" | "TLS error"));
        if nobody {
            *h = Host {
                last: h.last,
                ..Host::default()
            };
        }
        nobody
    }
    /// Why nothing is asked of a host any more.
    pub fn given_up(&self, name: &str) -> Option<String> {
        let host = self.host(name);
        let h = host.lock().expect("host lock");
        h.dead.clone()
    }

    /// One request, no redirect followed.
    pub fn once(&self, url: &str) -> Result<Reply, String> {
        self.ask(url, |h, delay| {
            let mut r = self.call(url, h, delay)?;
            let status = r.status().as_u16();
            let headers: Vec<(String, String)> = r
                .headers()
                .iter()
                .map(|(k, v)| {
                    let v = String::from_utf8_lossy(v.as_bytes()).into_owned();
                    (k.as_str().to_owned(), v)
                })
                .collect();
            let to = headers
                .iter()
                .find(|(k, _)| k == "location" && (300..400).contains(&status))
                .map(|(_, v)| join(url, v));
            let body = if to.is_some() { Vec::new() } else { read(&mut r)? };
            h.last = Some(Instant::now());
            if challenge(&headers, &body) {
                h.dead = Some("CAPTCHA".into());
                return Err("CAPTCHA".into());
            }
            Ok(Reply {
                status,
                headers,
                body,
                to,
            })
        })
    }

    fn step(&self, url: &str) -> Result<Answer, String> {
        self.ask(url, |h, delay| self.request(url, h, delay))
    }

    /// One request under the rules of its host.
    fn ask<T: Status>(
        &self,
        url: &str,
        send: impl FnOnce(&mut Host, Option<Duration>) -> Result<T, String>,
    ) -> Result<T, String> {
        let name = host(url).ok_or("not a URL")?;
        if zs_connect::http::paused(url).is_some() {
            return Err("source paused".into());
        }
        let host = self.host(&name);
        // Held over the request: requests to one host never overlap.
        let mut h = host.lock().expect("host lock");
        if let Some(d) = &h.dead {
            return Err(format!("host given up: {d}"));
        }
        let scheme = url.split("://").next().unwrap_or("https");
        if h.robots.is_none() {
            let r = self.robots(&format!("{scheme}://{name}"), &mut h);
            h.robots = Some(r);
            if let Some(d) = &h.dead {
                return Err(format!("host given up: {d}"));
            }
        }
        let robots = h.robots.clone().unwrap_or_default();
        if !robots.allows(&path(url)) {
            return Err("robots.txt disallows".into());
        }
        let got = send(&mut h, robots.delay);
        match got.as_ref().map(Status::status) {
            Ok(s @ (401 | 403 | 407 | 429 | 451)) => {
                h.dead = Some(format!("HTTP {s}"));
            }
            Ok(500..) | Err(_) => {
                h.failures += 1;
                if h.failures >= 3 {
                    h.dead = Some(match &got {
                        Err(e) => e.clone(),
                        _ => "HTTP 5xx".into(),
                    });
                }
            }
            Ok(_) => h.failures = 0,
        }
        got
    }

    /// RFC 9309: a missing robots.txt allows everything, one the server fails to give nothing.
    fn robots(&self, origin: &str, h: &mut Host) -> Robots {
        let mut url = format!("{origin}/robots.txt");
        for _ in 0..5 {
            match self.request(&url, h, None) {
                Ok(Answer::Redirect(to)) => url = to,
                Ok(Answer::Body(200, b)) => {
                    let text = String::from_utf8_lossy(&b).into_owned();
                    let r = Robots::parse(&text, TOKEN);
                    h.robots_text = Some(text);
                    if r.delay.is_some_and(|d| d > MAX_DELAY) {
                        h.dead = Some("crawl delay above 30 s".into());
                    }
                    return r;
                }
                Ok(Answer::Body(s @ (401 | 403 | 429), _)) => {
                    h.dead = Some(format!("HTTP {s}"));
                    return Robots::default();
                }
                Ok(Answer::Body(400..=499, _)) => return Robots::default(),
                Ok(Answer::Body(..)) => {
                    h.dead = Some("robots.txt: HTTP 5xx".into());
                    return Robots::default();
                }
                Err(e) => {
                    h.dead = Some(e);
                    return Robots::default();
                }
            }
        }
        Robots::default()
    }

    /// The answer with its body unread.
    fn call(
        &self,
        url: &str,
        h: &mut Host,
        delay: Option<Duration>,
    ) -> Result<ureq::http::Response<ureq::Body>, String> {
        let delay = delay.unwrap_or(MIN_DELAY).max(MIN_DELAY);
        if let Some(t) = h.last {
            std::thread::sleep(delay.saturating_sub(t.elapsed()));
        }
        let got = self.agent.get(url).call();
        h.last = Some(Instant::now());
        got.map_err(|e| reason(&e))
    }

    fn request(&self, url: &str, h: &mut Host, delay: Option<Duration>) -> Result<Answer, String> {
        let out = self.call(url, h, delay).and_then(|mut r| {
            let status = r.status().as_u16();
            if (300..400).contains(&status)
                && let Some(to) = r.headers().get("location").and_then(|l| l.to_str().ok())
            {
                return Ok(Answer::Redirect(join(url, to)));
            }
            let body = read(&mut r)?;
            Ok(Answer::Body(status, body))
        });
        h.last = Some(Instant::now());
        out
    }
}

fn read(r: &mut ureq::http::Response<ureq::Body>) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    r.body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .reader()
        .read_to_end(&mut body)
        .map_err(|e| {
            if e.to_string().contains("limit") {
                "larger than 64 MB".to_owned()
            } else {
                "connection broke".to_owned()
            }
        })?;
    Ok(body)
}

fn reason(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "timeout".into(),
        ureq::Error::HostNotFound => "host not found".into(),
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => "TLS error".into(),
        ureq::Error::BadUri(_) => "bad URL".into(),
        _ => "connection refused or reset".into(),
    }
}

/// The address a redirect leads to. A query may hold a whole address of its own, so it is not enough to look
/// for `://`.
fn join(base: &str, to: &str) -> String {
    url::Url::parse(base)
        .and_then(|b| b.join(to))
        .map_or_else(|_| to.to_owned(), String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn robots_groups_and_longest_match() {
        let r = Robots::parse(
            "User-agent: Googlebot\nDisallow:\n\nUser-agent: a\nUser-agent: *\nCrawl-delay: 2\nDisallow: /\nAllow: /pdf/*.pdf$\n",
            TOKEN,
        );
        assert_eq!(r.delay, Some(Duration::from_secs(2)));
        assert!(r.allows("/pdf/x.pdf"));
        assert!(!r.allows("/pdf/x.pdf?y"));
        assert!(!r.allows("/other"));
        assert!(Robots::parse("", TOKEN).allows("/x"));
        let own = Robots::parse(
            "User-agent: *\nDisallow: /\nUser-agent: zapsourcing-eval\nDisallow: /b\n",
            TOKEN,
        );
        assert!(own.allows("/a") && !own.allows("/b"));
    }

    #[test]
    fn urls() {
        assert_eq!(host("https://WWW.x.com/a?b").as_deref(), Some("www.x.com"));
        assert_eq!(join("https://x.com/a/b.pdf", "c.pdf"), "https://x.com/a/c.pdf");
        assert_eq!(join("https://x.com/a/b.pdf", "/c.pdf"), "https://x.com/c.pdf");
        assert_eq!(join("https://x.com/a", "//y.com/c"), "https://y.com/c");
        assert_eq!(
            join("https://x.com", "/en?back=https://y.com/"),
            "https://x.com/en?back=https://y.com/"
        );
    }

    /// A server that answers each path with a status and counts the requests.
    fn server(answer: fn(&str) -> (u16, &'static str)) -> (String, Arc<AtomicU32>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let count = Arc::new(AtomicU32::new(0));
        let c = count.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                c.fetch_add(1, Ordering::SeqCst);
                let mut r = BufReader::new(s);
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                let mut line = String::new();
                while r.read_line(&mut line).unwrap() > 2 {
                    line.clear();
                }
                let (status, body) = answer(first.split(' ').nth(1).unwrap_or("/"));
                write!(
                    r.get_mut(),
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (base, count)
    }

    #[test]
    fn a_refusal_ends_all_requests_to_the_host() {
        let (base, count) = server(|p| match p {
            "/robots.txt" => (404, ""),
            _ => (403, "no"),
        });
        let net = Polite::default();
        assert_eq!(net.get(&format!("{base}/a.pdf")), Err("HTTP 403".into()));
        assert_eq!(
            net.get(&format!("{base}/b.pdf")),
            Err("host given up: HTTP 403".into())
        );
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_disallowed_path_is_never_requested() {
        let (base, count) = server(|p| match p {
            "/robots.txt" => (200, "User-agent: *\nDisallow: /private/\n"),
            _ => (200, "%PDF"),
        });
        let net = Polite::default();
        assert_eq!(
            net.get(&format!("{base}/private/a.pdf")),
            Err("robots.txt disallows".into())
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(net.get(&format!("{base}/a.pdf")).unwrap(), b"%PDF");
    }

    #[test]
    fn a_challenge_ends_all_requests_to_the_host() {
        let (base, count) = server(|p| match p {
            "/robots.txt" => (404, ""),
            _ => (200, "<title>Pardon Our Interruption</title>"),
        });
        let net = Polite::default();
        let got = |p: &str| net.once(&format!("{base}{p}")).map(|r| r.status);
        assert_eq!(got("/a"), Err("CAPTCHA".into()));
        assert_eq!(got("/b"), Err("host given up: CAPTCHA".into()));
        assert_eq!(count.load(Ordering::SeqCst), 2);
        assert!(!challenge(&[], b"<form><div class=g-recaptcha></div></form>"));
    }
}
