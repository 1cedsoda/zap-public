//! What the adapters share that ask a distributor's service: the way there, the user's keys, and how a refusal or a used
//! up quota ends the questions instead of being repeated for every part.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::{Duration, Instant};

use serde_json::Value as Json;
use zap_distributors::{Listing, Method, Refusal, Request, Status, encoded, paused};
use zap_solvers::supply::{Lifecycle, Offer, PriceBreak, SupplyError};

use crate::cli::error::CliError;

#[cfg(test)]
pub(super) mod tests;

/// How long a service rests before a failed request is sent once more.
const PAUSE: Duration = Duration::from_secs(2);
/// A longer wait is not worth it: the limit of a day is used up, not that of a minute.
const LONGEST_WAIT: u64 = 90;

#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub status: u16,
    /// By name in lower case.
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

/// How an adapter reaches its service.
pub trait Transport {
    fn send(&mut self, request: &Request) -> Result<Answer, String>;

    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// HTTPS through ureq.
#[derive(Debug)]
pub struct Https {
    agent: ureq::Agent,
}

impl Https {
    pub fn new() -> Https {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            // The keys of a request belong to the service they were made for.
            .max_redirects(0)
            .user_agent(concat!("zap/", env!("CARGO_PKG_VERSION")))
            .build();
        Https { agent: config.into() }
    }
}

impl Default for Https {
    fn default() -> Https {
        Https::new()
    }
}

impl Transport for Https {
    fn send(&mut self, request: &Request) -> Result<Answer, String> {
        if let Some(why) = paused(&request.url) {
            return Err(why.to_owned());
        }
        let sent = match request.method {
            Method::Get => {
                let mut get = self.agent.get(&request.url);
                for (name, value) in &request.headers {
                    get = get.header(name, value);
                }
                get.call()
            }
            Method::Post => {
                let mut post = self.agent.post(&request.url);
                for (name, value) in &request.headers {
                    post = post.header(name, value);
                }
                post.send(&request.body)
            }
        };
        let mut response = sent.map_err(|e| e.to_string())?;
        let headers = response.headers().iter().filter_map(|(name, value)| {
            let value = value.to_str().ok()?;
            Some((name.as_str().to_ascii_lowercase(), value.to_owned()))
        });
        Ok(Answer {
            status: response.status().as_u16(),
            headers: headers.collect(),
            body: response.body_mut().read_to_string().map_err(|e| e.to_string())?,
        })
    }
}

/// A value nobody may read in an output.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Secret {
        Secret(value.into())
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

/// The user's keys from `lookup` (the environment), in the order of `names`.
pub fn keys<const N: usize>(
    source: &str,
    names: [&str; N],
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<[Secret; N], CliError> {
    let found = names.map(|name| {
        lookup(name)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    });
    let missing: Vec<&str> = names
        .iter()
        .zip(&found)
        .filter(|(_, value)| value.is_none())
        .map(|(name, _)| *name)
        .collect();
    if !missing.is_empty() {
        return Err(CliError::supply_key(source.to_owned(), missing.join(", ")));
    }
    Ok(found.map(|value| Secret(value.unwrap_or_default())))
}

/// A service with what it has said about its limits.
pub struct Service<T> {
    name: &'static str,
    transport: T,
    /// The rest between two requests that its limit for a minute asks for.
    pace: Duration,
    secrets: Vec<Secret>,
    /// Why no further request is sent.
    refused: Option<String>,
    left: Option<u64>,
    most: Option<u64>,
    asked: u64,
}

impl<T> fmt::Debug for Service<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Service")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl<T: Transport> Service<T> {
    pub fn new(name: &'static str, transport: T, pace: Duration, secrets: &[&Secret]) -> Service<T> {
        Service {
            name,
            transport,
            pace,
            secrets: secrets.iter().map(|s| (*s).clone()).collect(),
            refused: None,
            left: None,
            most: None,
            asked: 0,
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    #[cfg(test)]
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// A value of an answer that is as secret as a key.
    pub fn keep_secret(&mut self, secret: &Secret) {
        self.secrets.push(secret.clone());
    }

    pub fn error(&self, detail: &str) -> SupplyError {
        SupplyError::source(self.name.to_owned(), self.shown(detail))
    }

    /// As [`Service::error`], and no further request is sent.
    pub fn refuse(&mut self, detail: &str) -> SupplyError {
        let detail = self.shown(detail);
        self.refused = Some(detail.clone());
        SupplyError::source(self.name.to_owned(), detail)
    }

    /// What an answer says in place of offers.
    pub fn refused(&mut self, refusal: &Refusal) -> SupplyError {
        match refusal.is_final {
            true => self.refuse(&refusal.message),
            false => self.error(&refusal.message),
        }
    }
    fn shown(&self, detail: &str) -> String {
        let mut text = detail.to_owned();
        for secret in &self.secrets {
            for form in [secret.0.clone(), encoded(&secret.0)] {
                text = text.replace(&form, "***");
            }
        }
        text
    }

    /// The body of the answer to `request`. A failure of the service or its line is tried once more, and so is a request
    /// beyond the limit of a minute after the time it names; a refused key or a used up day ends all questions.
    pub fn ask(&mut self, request: &Request) -> Result<String, SupplyError> {
        let mut again = true;
        loop {
            if let Some(why) = &self.refused {
                return Err(SupplyError::source(self.name.to_owned(), why.clone()));
            }
            if self.left == Some(0) {
                return Err(self.refuse("the quota of the day is used up"));
            }
            if self.asked > 0 && !self.pace.is_zero() {
                self.transport.pause(self.pace);
            }
            self.asked += 1;
            let answer = match self.transport.send(request) {
                Ok(answer) => answer,
                Err(_) if again => {
                    again = false;
                    self.transport.pause(PAUSE);
                    continue;
                }
                Err(detail) => return Err(self.error(&detail)),
            };
            let number = |name: &str| {
                answer
                    .headers
                    .get(name)
                    .and_then(|v| v.trim().parse::<u64>().ok())
            };
            self.left = number("x-ratelimit-remaining").or(self.left);
            self.most = number("x-ratelimit-limit").or(self.most);
            let said = message(&answer.body);
            let status = format!("{} {said}", answer.status);
            match answer.status {
                200..=299 => return Ok(answer.body),
                401 | 403 => return Err(self.refuse(&format!("the service refuses the key: {status}"))),
                429 => match number("retry-after") {
                    Some(wait) if again && wait <= LONGEST_WAIT => {
                        again = false;
                        // The counter is that of the minute that ends now.
                        self.left = None;
                        self.transport.pause(Duration::from_secs(wait));
                    }
                    wait => {
                        let when =
                            wait.map_or_else(String::new, |s| format!(", again in {} min", s.div_ceil(60)));
                        return Err(self.refuse(&format!("the quota is used up{when}: {status}")));
                    }
                },
                500.. if again => {
                    again = false;
                    self.transport.pause(PAUSE);
                }
                _ => return Err(self.error(&format!("HTTP {status}"))),
            }
        }
    }

    pub fn ask_json(&mut self, request: &Request) -> Result<Json, SupplyError> {
        let body = self.ask(request)?;
        serde_json::from_str(&body).map_err(|e| self.error(&format!("the answer is not JSON: {e}")))
    }

    /// What is left of the quota, where the service says so.
    pub fn quota(&self) -> Option<String> {
        let left = self.left?;
        let of = self.most.map_or_else(String::new, |most| format!(" of {most}"));
        Some(format!("{}: {left}{of} requests left today", self.name))
    }
}

/// What the body of a refusal says, short.
fn message(body: &str) -> String {
    let json: Json = serde_json::from_str(body).unwrap_or(Json::Null);
    let named = [
        "/message",
        "/msg",
        "/ErrorDetails",
        "/ErrorMessage",
        "/detail",
        "/error_description",
        "/error",
    ];
    let listed = ["/Errors/0/Message", "/errors/0/message"];
    let found = named
        .iter()
        .chain(&listed)
        .find_map(|at| json.pointer(at)?.as_str());
    found.unwrap_or("").chars().take(200).collect()
}

/// An access token that OAuth's client credentials give, kept until shortly before it ends.
#[derive(Debug)]
pub struct Token {
    url: &'static str,
    scope: Option<&'static str>,
    client: [Secret; 2],
    current: Option<(Secret, Instant)>,
}

impl Token {
    pub fn new(url: &'static str, scope: Option<&'static str>, client: [Secret; 2]) -> Token {
        Token {
            url,
            scope,
            client,
            current: None,
        }
    }

    /// The value of the header `Authorization`.
    pub fn bearer<T: Transport>(&mut self, service: &mut Service<T>) -> Result<String, SupplyError> {
        if let Some((token, end)) = &self.current
            && Instant::now() < *end
        {
            return Ok(format!("Bearer {}", token.0));
        }
        let [id, secret] = &self.client;
        let request = zap_distributors::token_request(self.url, &id.0, &secret.0, self.scope);
        let json = service.ask_json(&request)?;
        let Some((token, life)) = zap_distributors::token(&json) else {
            return Err(service.refuse("the service gives no access token"));
        };
        let token = Secret::new(token);
        service.keep_secret(&token);
        let end = Instant::now() + Duration::from_secs(life.saturating_sub(60));
        let bearer = format!("Bearer {}", token.0);
        self.current = Some((token, end));
        Ok(bearer)
    }
}

/// What `seller` lists, as an offer.
pub fn offer(seller: &str, listing: Listing) -> Offer {
    Offer {
        distributor: seller.to_owned(),
        layer: String::new(),
        sku: listing.sku,
        manufacturer: listing.manufacturer,
        mpn: listing.mpn,
        stock: listing.stock,
        moq: listing.moq,
        currency: listing.currency,
        price_breaks: listing
            .breaks
            .into_iter()
            .map(|b| PriceBreak {
                quantity: b.quantity,
                unit_price: b.unit_price,
            })
            .collect(),
        lifecycle: match listing.status {
            Status::Active => Lifecycle::Active,
            Status::NotForNewDesigns => Lifecycle::Nrnd,
            Status::EndOfLife => Lifecycle::LastTimeBuy,
            Status::Obsolete => Lifecycle::Obsolete,
            Status::Unknown => Lifecycle::Unknown,
        },
        package: listing.package,
        attributes: listing.notes.into_iter().collect(),
    }
}

/// The numbers a source will be asked for, so that one request asks for several.
#[derive(Clone, Debug, Default)]
pub struct Waiting(BTreeSet<String>);

impl Waiting {
    pub fn add(&mut self, numbers: impl IntoIterator<Item = String>) {
        self.0.extend(numbers);
    }

    /// `first`, and of the others as many as fit into a request for `most`.
    pub fn take_with(&mut self, first: impl IntoIterator<Item = String>, most: usize) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for number in first {
            self.0.remove(&number);
            if !out.contains(&number) {
                out.push(number);
            }
        }
        while out.len() < most
            && let Some(next) = self.0.pop_first()
        {
            out.push(next);
        }
        out
    }
}

/// What is searched for a part number: its longest stretch without a family wildcard. The services find a text anywhere
/// in a number.
pub fn keyword(mpn: &str) -> &str {
    let stretches = mpn.split(['?', '*']);
    stretches
        .reduce(|a, b| if b.len() > a.len() { b } else { a })
        .unwrap_or(mpn)
}
