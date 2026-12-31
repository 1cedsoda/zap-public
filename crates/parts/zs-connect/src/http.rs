//! The network seam. Providers take a [`Transport`] so tests run on recorded answers.

use std::collections::HashMap;
use std::io::Read;

pub use zap_distributors::{Method, Request, encoded as encode, paused};

pub struct Answer {
    pub status: u16,
    pub body: String,
}

pub trait Transport {
    fn post_json(&mut self, url: &str, body: &str) -> Result<String, String>;
    fn get(&mut self, url: &str) -> Result<Vec<u8>, String>;
    /// A call whose status the caller reads itself: distributors explain a refusal in the body.
    fn send(&mut self, request: &Request) -> Result<Answer, String>;
}

/// A transport chosen at run time (live, recording, replaying), as the shared providers need it.
pub type BoxedTransport = Box<dyn Transport + Send + Sync>;

impl Transport for BoxedTransport {
    fn post_json(&mut self, url: &str, body: &str) -> Result<String, String> {
        (**self).post_json(url, body)
    }
    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        (**self).get(url)
    }
    fn send(&mut self, request: &Request) -> Result<Answer, String> {
        (**self).send(request)
    }
}

fn allowed(url: &str) -> Result<(), String> {
    paused(url).map_or(Ok(()), |why| Err(why.to_owned()))
}

pub struct Https {
    agent: ureq::Agent,
}

impl Default for Https {
    fn default() -> Https {
        Https::with_timeout(std::time::Duration::from_secs(60))
    }
}

impl Https {
    pub fn with_timeout(timeout: std::time::Duration) -> Https {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .user_agent("zapsourcing/0.1 (+https://github.com/1cedsoda/zap)")
            .build();
        Https { agent: config.into() }
    }
}

impl Transport for Https {
    fn post_json(&mut self, url: &str, body: &str) -> Result<String, String> {
        allowed(url)?;
        let mut r = self
            .agent
            .post(url)
            .header("content-type", "application/json")
            .send(body)
            .map_err(|e| e.to_string())?;
        r.body_mut().read_to_string().map_err(|e| e.to_string())
    }

    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        allowed(url)?;
        let mut r = self.agent.get(url).call().map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        r.body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .reader()
            .read_to_end(&mut out)
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    fn send(&mut self, request: &Request) -> Result<Answer, String> {
        allowed(&request.url)?;
        let mut answer = match request.method {
            Method::Get => {
                let mut b = self.agent.get(&request.url);
                for (k, v) in &request.headers {
                    b = b.header(k, v);
                }
                b.config().http_status_as_error(false).build().call()
            }
            Method::Post => {
                let mut b = self.agent.post(&request.url);
                for (k, v) in &request.headers {
                    b = b.header(k, v);
                }
                b.config().http_status_as_error(false).build().send(&request.body)
            }
        }
        .map_err(|e| e.to_string())?;
        Ok(Answer {
            status: answer.status().as_u16(),
            body: answer.body_mut().read_to_string().map_err(|e| e.to_string())?,
        })
    }
}

/// Answers from a map, keyed by URL (and body for POST). Unknown requests fail, so a test notices.
#[derive(Default)]
pub struct Recorded {
    pub answers: HashMap<String, Vec<u8>>,
    /// Statuses other than 200, by the same key.
    pub statuses: HashMap<String, u16>,
    pub calls: Vec<String>,
    pub headers: Vec<Vec<(String, String)>>,
}

impl Recorded {
    pub fn post_key(url: &str, body: &str) -> String {
        format!("POST {url} {body}")
    }
}

impl Transport for Recorded {
    fn post_json(&mut self, url: &str, body: &str) -> Result<String, String> {
        let k = Recorded::post_key(url, body);
        self.calls.push(k.clone());
        self.answers
            .get(&k)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .ok_or_else(|| format!("no recorded answer for {k}"))
    }

    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        self.calls.push(format!("GET {url}"));
        self.answers
            .get(url)
            .cloned()
            .ok_or_else(|| format!("no recorded answer for GET {url}"))
    }

    fn send(&mut self, request: &Request) -> Result<Answer, String> {
        let k = match request.method {
            Method::Get => request.url.clone(),
            Method::Post => Recorded::post_key(&request.url, &request.body),
        };
        self.calls.push(k.clone());
        self.headers.push(request.headers.clone());
        let body = self
            .answers
            .get(&k)
            .ok_or_else(|| format!("no recorded answer for {k}"))?;
        Ok(Answer {
            status: self.statuses.get(&k).copied().unwrap_or(200),
            body: String::from_utf8_lossy(body).into_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paused_shop_is_never_asked() {
        for url in [
            crate::providers::jlcpcb::URL,
            "https://www.lcsc.com/datasheet/C1.pdf",
            "HTTPS://WWW.JLCPCB.COM:443/parts",
            "https://user@lcsc.com?x=1",
        ] {
            let why = paused(url).expect(url);
            assert_eq!(Https::default().get(url).unwrap_err(), why);
            assert_eq!(Https::default().post_json(url, "{}").unwrap_err(), why);
            assert!(Https::default().send(&Request::get(url)).is_err());
        }
        for url in [
            "https://api.jlcpcb.com/x",
            "https://open.jlcpcb.com/overseas/openapi/component/getComponentDetailByCode",
            "https://www.ti.com/lit/ds/symlink/ne555.pdf?from=lcsc.com",
            "https://notlcsc.com/a.pdf",
        ] {
            assert!(paused(url).is_none(), "{url}");
        }
    }
}
