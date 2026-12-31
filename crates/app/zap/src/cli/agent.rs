//! `zap agent start|stop|list`: agents that edit files in a Git worktree of their own, through the project's running
//! editor server (`crate::server::trees`). The owner token this uses is read from the state of the project (`crate::server::state`);
//! the agent gets another one.

use std::io::Write;
use std::time::Duration;

use zap_protocol::{Level, ParticipantKind, Rights};

use crate::api::Failure;
use crate::api::participants::AGENTS_PATH;
use crate::cli::Env;
use crate::cli::args::{AgentCommand, AgentStartArgs};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::write_all;
use crate::server::Running;
use crate::server::trees::{Issued, Known, Order};

pub fn agent(command: &AgentCommand, env: &Env, out: &mut dyn Write) -> Result<u8, CliError> {
    match command {
        AgentCommand::Start(args) => {
            let server = running(env, args.path.as_deref())?;
            let order = serde_json::to_string(&order(args)).map_err(|e| CliError::json(e))?;
            let issued: Issued = ask(&server, "POST", AGENTS_PATH, Some(&order))?;
            let dir = issued.dir.map(|d| d.display().to_string()).unwrap_or_default();
            write_all(out, &format!("worktree {dir}\ntoken    {}\n", issued.token))?;
        }
        AgentCommand::Stop(args) => {
            let server = running(env, args.path.as_deref())?;
            let force = if args.force { "?force=true" } else { "" };
            // The server checks names; one with other characters must not change the address asked.
            if !zap_session::rights::is_name(&args.name) {
                return Err(CliError::agent(
                    "agent.unknown".to_owned(),
                    format!("no agent `{}`", args.name),
                ));
            }
            let path = format!("{AGENTS_PATH}/{}{force}", args.name);
            ask::<Option<()>>(&server, "DELETE", &path, None)?;
        }
        AgentCommand::List(args) => {
            let server = running(env, args.path.as_deref())?;
            let all: Vec<Known> = ask(&server, "GET", "/api/participants", None)?;
            for known in all {
                let dir = known
                    .dir
                    .map(|d| format!("  {}", d.display()))
                    .unwrap_or_default();
                write_all(out, &format!("{}  {}{dir}\n", known.name, summary(&known.rights)))?;
            }
        }
    }
    Ok(0)
}

fn order(args: &AgentStartArgs) -> Order {
    let limited = |empty: bool| (!empty).then_some(());
    Order {
        name: args.name.clone(),
        kind: ParticipantKind::Agent,
        rights: Rights {
            level: if args.read_only {
                Level::Read
            } else {
                Level::Propose
            },
            paths: limited(args.paths.is_empty()).map(|()| {
                let paths = args.paths.iter();
                paths.map(|p| p.trim_end_matches('/').to_owned()).collect()
            }),
            groups: limited(args.groups.is_empty()).map(|()| args.groups.iter().map(|g| g.group()).collect()),
            expires: None,
        },
        expires_in: args.expires,
    }
}

/// `propose in src/power: text, facts`.
fn summary(rights: &Rights) -> String {
    let mut out = rights.level.name().to_owned();
    if let Some(paths) = &rights.paths {
        out.push_str(" in ");
        out.push_str(&paths.iter().cloned().collect::<Vec<_>>().join(", "));
    }
    if let Some(groups) = &rights.groups {
        out.push_str(": ");
        out.push_str(&groups.iter().map(|g| g.name()).collect::<Vec<_>>().join(", "));
    }
    out
}

fn running(env: &Env, path: Option<&std::path::Path>) -> Result<Running, CliError> {
    let project = project::open(env, path)?;
    crate::server::running(&project.dir).ok_or_else(|| CliError::no_server(project.dir.display().to_string()))
}

/// Asks the server with the token of its file.
fn ask<T: serde::de::DeserializeOwned>(
    server: &Running,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<T, CliError> {
    let failed = |message: String| CliError::agent("api.closed".to_owned(), message);
    // The token must not travel to a proxy from the environment.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into();
    let request = ureq::http::Request::builder()
        .method(method)
        .uri(format!("http://{}{path}", server.address))
        .header(
            "authorization",
            format!("Bearer {}", server.token.as_deref().unwrap_or_default()),
        )
        .header("content-type", "application/json")
        .body(body.unwrap_or_default().to_owned())
        .map_err(|e| failed(e.to_string()))?;
    let mut answer = agent.run(request).map_err(|e| failed(e.to_string()))?;
    let text = answer
        .body_mut()
        .read_to_string()
        .map_err(|e| failed(e.to_string()))?;
    if answer.status().is_success() {
        return serde_json::from_str(&text).map_err(|e| CliError::json(e));
    }
    Err(match serde_json::from_str::<Failure>(&text) {
        Ok(failure) => CliError::agent(failure.code, failure.message),
        Err(_) => failed(text.trim().to_owned()),
    })
}
