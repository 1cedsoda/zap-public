//! `zap-control api`, as the gateway asks it.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::api::{By, Create, Enter, Look, Problem};
use crate::control::{IssuedAgent, NewAgent, Route, Who};
use crate::error::{ControlError, Result};
use crate::session::{NewSession, Person, Session, SessionId, is_participant};

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

/// For requests without a body.
const NOTHING: Option<&()> = None;

impl Client {
    pub fn new(http: reqwest::Client, base: &str, token: String) -> Client {
        Client {
            http,
            base: base.trim_end_matches('/').to_owned(),
            token,
        }
    }

    async fn ask<T: DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        by: Option<By>,
        body: Option<&impl Serialize>,
    ) -> Result<T> {
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(&self.token);
        if let Some(by) = by {
            request = request.query(&[("person", by.person), ("force", by.force.to_string())]);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let answer = request.send().await.map_err(|e| ControlError::request(e))?;
        let status = answer.status().as_u16();
        if status == 200 {
            return answer.json().await.map_err(|e| ControlError::request(e));
        }
        let problem: Problem = answer.json().await.map_err(|e| ControlError::request(e))?;
        Err(ControlError::refused(status, problem.code, problem.message))
    }

    pub async fn sessions(&self, person: &str) -> Result<Vec<Session>> {
        self.ask(reqwest::Method::GET, "/sessions", Some(by(person)), NOTHING)
            .await
    }

    pub async fn create(&self, person: Person, session: NewSession) -> Result<Session> {
        self.ask(
            reqwest::Method::POST,
            "/sessions",
            None,
            Some(&Create { person, session }),
        )
        .await
    }

    pub async fn session(&self, id: &SessionId, person: &str) -> Result<Session> {
        self.ask(
            reqwest::Method::GET,
            &format!("/sessions/{id}"),
            Some(by(person)),
            NOTHING,
        )
        .await
    }

    pub async fn remove(&self, id: &SessionId, person: &str, force: bool) -> Result<()> {
        let by = By { force, ..by(person) };
        self.ask(
            reqwest::Method::DELETE,
            &format!("/sessions/{id}"),
            Some(by),
            NOTHING,
        )
        .await
    }

    pub async fn route(&self, id: &SessionId, who: &Who, doubt: bool) -> Result<Route> {
        let enter = Enter {
            who: who.clone(),
            doubt,
        };
        self.ask(
            reqwest::Method::POST,
            &format!("/sessions/{id}/route"),
            None,
            Some(&enter),
        )
        .await
    }

    /// Whether `who` may still be in the session.
    pub async fn look(&self, id: &SessionId, who: &Who, worked: bool) -> Result<()> {
        let look = Look {
            who: who.clone(),
            worked,
        };
        let path = format!("/sessions/{id}/look");
        self.ask(reqwest::Method::POST, &path, None, Some(&look)).await
    }

    /// Ends the tokens of a person this gateway does not know any more.
    pub async fn leave(&self, id: &SessionId, person: &str) -> Result<()> {
        let path = format!("/sessions/{id}/leave");
        self.ask(reqwest::Method::POST, &path, Some(by(person)), NOTHING)
            .await
    }

    /// Takes `name` out of the session: `what` is `members` or `agents`.
    pub async fn take_out(&self, id: &SessionId, person: &str, what: &str, name: &str) -> Result<()> {
        // It becomes a part of an address.
        if !is_participant(name) {
            return Err(ControlError::bad_request(format!("nobody is called `{name}`")));
        }
        let path = format!("/sessions/{id}/{what}/{name}");
        self.ask(reqwest::Method::DELETE, &path, Some(by(person)), NOTHING)
            .await
    }

    pub async fn pause(&self, id: &SessionId, person: &str) -> Result<Session> {
        self.ask(
            reqwest::Method::POST,
            &format!("/sessions/{id}/pause"),
            Some(by(person)),
            NOTHING,
        )
        .await
    }

    pub async fn invite(&self, id: &SessionId, person: &str, new: &Person) -> Result<()> {
        self.ask(
            reqwest::Method::POST,
            &format!("/sessions/{id}/members"),
            Some(by(person)),
            Some(new),
        )
        .await
    }

    pub async fn add_agent(&self, id: &SessionId, person: &str, new: &NewAgent) -> Result<IssuedAgent> {
        self.ask(
            reqwest::Method::POST,
            &format!("/sessions/{id}/agents"),
            Some(by(person)),
            Some(new),
        )
        .await
    }
}

fn by(person: &str) -> By {
    By {
        person: person.to_owned(),
        force: false,
    }
}
