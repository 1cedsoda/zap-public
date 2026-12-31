//! The rights record of a document: where it came from, what robots.txt
//! says and whether the owner reserved text and data mining in a machine-readable form.

use crate::docs::Cache;
use crate::net::{Polite, host};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub case: String,
    pub sha256: String,
    pub url: String,
    /// Where the redirects end.
    pub final_url: String,
    pub checked: String,
    /// Of the last answer; `None` when the host was not asked for the document.
    pub status: Option<u16>,
    /// A page instead of a PDF means that the document has moved.
    pub content_type: Option<String>,
    /// For our own user agent.
    pub robots: String,
    /// Crawlers for language models that robots.txt keeps from this path. A finding for counsel: it is
    /// addressed to others, but it says what the owner thinks of the use.
    pub robots_ai_agents_disallowed: Vec<String>,
    pub tdmrep: String,
    pub reservations: Vec<String>,
}

impl Record {
    pub fn reserved(&self) -> bool {
        !self.reservations.is_empty()
    }
}

const AI_AGENTS: &[&str] = &[
    "GPTBot",
    "ChatGPT-User",
    "CCBot",
    "ClaudeBot",
    "anthropic-ai",
    "Google-Extended",
    "PerplexityBot",
    "Bytespider",
    "Applebot-Extended",
    "meta-externalagent",
];

/// Which of those crawlers a robots.txt keeps from a path.
pub fn ai_agents_kept_out(robots: &str, path: &str) -> Vec<String> {
    AI_AGENTS
        .iter()
        .filter(|a| !crate::net::allows(robots, a, path))
        .map(|a| (*a).to_owned())
        .collect()
}

/// Reservations in the header fields of an answer: TDMRep and the robots tag.
pub fn in_headers(headers: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (k, v) in headers {
        let (key, low) = (k.to_lowercase(), v.to_lowercase());
        let hit = match key.as_str() {
            "tdm-reservation" => low.trim() == "1",
            // `noai`, `noimageai`, `DisallowAITraining`; `noindex` is about search only.
            "x-robots-tag" => low
                .split([',', ':', ';', ' '])
                .any(|t| matches!(t, "noai" | "noimageai" | "noml" | "disallowaitraining")),
            "content-signal" | "content-usage" => no_ai(&low),
            _ => false,
        };
        if hit {
            out.push(format!("header {key}: {}", v.trim()));
        }
    }
    out
}

/// Cloudflare's `ai-train=no` and the IETF draft's `train-ai=n`.
fn no_ai(low: &str) -> bool {
    low.split([',', ';']).any(|p| {
        let (k, v) = p.split_once('=').unwrap_or_default();
        let k = k.split_whitespace().last().unwrap_or_default();
        matches!(k, "ai-train" | "train-ai" | "ai-input" | "tdm") && matches!(v.trim(), "no" | "n")
    })
}

/// Content signals in robots.txt. They hold for the whole host here: which group they stand in is not
/// followed, on the side of the owner.
pub fn in_robots(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let l = l.split('#').next()?.trim();
            let (k, v) = l.split_once(':')?;
            let k = k.trim().to_lowercase();
            (matches!(k.as_str(), "content-signal" | "content-usage") && no_ai(&v.to_lowercase()))
                .then(|| format!("robots.txt {l}"))
        })
        .collect()
}

/// The rule of a `tdmrep.json` for a path: the first whose `location` matches decides.
pub fn in_tdmrep(json: &Value, path: &str) -> Option<bool> {
    json.as_array()?.iter().find_map(|r| {
        let location = r.get("location")?.as_str()?;
        crate::net::matches(location, path)
            .then(|| r.get("tdm-reservation").and_then(Value::as_i64) == Some(1))
    })
}

/// Reservations in a PDF's metadata, as XMP or as a field of the information dictionary.
pub fn in_metadata(text: &str) -> Vec<String> {
    let low = text.to_lowercase();
    [
        "tdm:reservation",
        "tdm-reservation",
        "noai",
        "dataminingprohibited",
        "dmi-prohibited",
    ]
    .iter()
    .filter(|k| {
        low.match_indices(**k).any(|(i, _)| {
            // `tdm:reservation>0<` allows.
            let after = &low[i + k.len()..];
            let value = after.trim_start_matches(|c: char| !c.is_alphanumeric());
            !k.contains("reservation") || value.starts_with('1')
        })
    })
    .map(|k| format!("PDF metadata: {k}"))
    .collect()
}

pub fn record(
    net: &Polite,
    cache: &Cache,
    case: &str,
    sha: &str,
    url: &str,
    today: &str,
) -> Result<Record, String> {
    let mut r = Record {
        case: case.to_owned(),
        sha256: sha.to_owned(),
        url: url.to_owned(),
        final_url: url.to_owned(),
        checked: today.to_owned(),
        status: None,
        content_type: None,
        robots: "allowed".into(),
        robots_ai_agents_disallowed: Vec::new(),
        tdmrep: "none".into(),
        reservations: in_metadata(&zs_extract::facts::raw_metadata(&cache.pdf(sha)?)?),
    };
    match net.look(url) {
        Ok(hops) => {
            for h in &hops {
                r.reservations.extend(in_headers(&h.headers));
                r.final_url.clone_from(&h.url);
                r.status = Some(h.status);
                r.content_type = h
                    .headers
                    .iter()
                    .find(|(k, _)| k == "content-type")
                    .map(|(_, v)| v.clone());
            }
        }
        Err(e) => r.robots = e,
    }
    let mut hosts: Vec<(String, String)> = Vec::new();
    for u in [url, r.final_url.as_str()] {
        if let Some(h) = host(u)
            && !hosts.iter().any(|(x, _)| *x == h)
        {
            hosts.push((h, u.to_owned()));
        }
    }
    let mut tdmrep = Vec::new();
    for (h, u) in hosts {
        let path = crate::net::path(&u);
        if let Some(text) = net.robots_text(&h) {
            r.reservations.extend(in_robots(&text));
            for a in ai_agents_kept_out(&text, &path) {
                if !r.robots_ai_agents_disallowed.contains(&a) {
                    r.robots_ai_agents_disallowed.push(a);
                }
            }
        }
        let scheme = u.split("://").next().unwrap_or("https");
        let at = format!("{scheme}://{h}/.well-known/tdmrep.json");
        tdmrep.push(match net.get(&at) {
            Ok(b) => match serde_json::from_slice::<Value>(&b) {
                Ok(v) => match in_tdmrep(&v, &path) {
                    Some(true) => {
                        r.reservations.push(format!("{at}: tdm-reservation 1"));
                        format!("{h}: reserved")
                    }
                    Some(false) => format!("{h}: not reserved"),
                    None => format!("{h}: no rule for the path"),
                },
                // Sites that answer every path with a page.
                Err(_) => format!("{h}: none (no JSON)"),
            },
            Err(e) if matches!(e.as_str(), "HTTP 404" | "HTTP 410") => format!("{h}: none ({e})"),
            // A refusal says nothing about a reservation either way.
            Err(e) => format!("{h}: not readable ({e})"),
        });
    }
    r.tdmrep = tdmrep.join("; ");
    r.reservations.sort();
    r.reservations.dedup();
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reservations_in_headers_robots_and_metadata() {
        let h = |k: &str, v: &str| in_headers(&[(k.to_owned(), v.to_owned())]).len();
        assert_eq!(h("TDM-Reservation", "1"), 1);
        assert_eq!(h("tdm-reservation", "0"), 0);
        assert_eq!(h("X-Robots-Tag", "noindex, noai"), 1);
        assert_eq!(h("x-robots-tag", "noindex"), 0);
        assert_eq!(h("content-signal", "search=yes,ai-train=no"), 1);
        assert_eq!(
            in_robots("User-agent: *\nContent-Signal: search=yes, ai-train=no\nAllow: /").len(),
            1
        );
        assert!(in_robots("Content-Signal: ai-train=yes").is_empty());
        assert_eq!(in_metadata("<tdm:reservation>1</tdm:reservation>").len(), 1);
        assert!(in_metadata("<tdm:reservation>0</tdm:reservation> Title: x").is_empty());
    }

    #[test]
    fn the_first_matching_rule_of_tdmrep_decides() {
        let v = json!([
            {"location": "/free/", "tdm-reservation": 0},
            {"location": "/*.pdf$", "tdm-reservation": 1},
        ]);
        assert_eq!(in_tdmrep(&v, "/free/a.pdf"), Some(false));
        assert_eq!(in_tdmrep(&v, "/x/a.pdf"), Some(true));
        assert_eq!(in_tdmrep(&v, "/x/a.html"), None);
        assert_eq!(in_tdmrep(&json!({}), "/"), None);
    }
}
