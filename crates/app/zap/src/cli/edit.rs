//! `zap edit`: the editor server on a project (`docs/12-sessions.typ`, "Editor server"), headless, until
//! Ctrl-C. Clients attach over WebSocket at the printed address; agents use the HTTP API and MCP endpoint
//! on the same address, or `zap mcp` on stdio. With `--web` it also serves the web client and opens it in
//! the browser through a one-time link (`crate::api::login`).

use std::io::Write;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::api::login::{self, Logins};
use crate::api::web::{Assets, LINKS_PATH, Web};
use crate::api::{Access, Config};
use crate::cli::Env;
use crate::cli::args::{BatchArgs, BatchStep, EditArgs, McpArgs};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::write_all;
use crate::server::watch::HOLD;
use crate::server::{Running, state};

pub fn edit(args: &EditArgs, env: &Env, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.path.as_deref())?;
    not_in_a_tree(&project.dir)?;
    if args.web
        && let Some(running) = crate::server::running(&project.dir)
    {
        let links =
            new_links(&running).ok_or_else(|| CliError::no_web_server(running.address.to_string()))?;
        write_all(
            err,
            &format!("{} is being edited already\n", project.dir.display()),
        )?;
        announce(&links, &project.dir, args.no_open, err)?;
        return Ok(0);
    }
    let assets = if args.web { Some(assets(args, env)?) } else { None };
    // Always one: other users of this machine reach the port too, and so does an agent that leaves its own token out.
    let token = match &args.token {
        Some(token) => token.clone(),
        None if args.token_stdin => token_from(std::io::stdin().lock())?,
        None => login::secret().map_err(|e| CliError::server(e))?,
    };
    let chosen = args.token.is_some() || args.token_stdin;
    let files = crate::server::project_files(&project, project::zap_std(env).as_deref())
        .map_err(|e| CliError::server(e))?;
    let serve = crate::server::Serve {
        dir: project.dir.clone(),
        project: files,
        listen: args.listen,
        watch: !args.no_watch,
        token: token.clone(),
        secret: args.token_stdin,
    };
    let mut announced = Ok(());
    let served = crate::server::run(serve, |handle, address| {
        let mut allowed_hosts = args.allow_hosts.clone();
        // A token the user chose without naming hosts opens every host name (`Access::any_host`). A generated
        // one does not: naming the listening address keeps the list from being empty.
        if !(chosen && allowed_hosts.is_empty()) {
            allowed_hosts.push(address.to_string());
        }
        let web = assets.map(|assets| {
            Arc::new(Web {
                assets,
                logins: Logins::kept(address, &args.allow_hosts, &project.dir),
            })
        });
        // Whoever gives the token makes the links itself (`POST /api/login-links`): what is printed ends in a log.
        let links = match &web {
            Some(_) if args.token_stdin => Some(Vec::new()),
            web => web.as_ref().map(|web| web.logins.links()).transpose()?,
        };
        let config = Config {
            access: Access {
                allowed_hosts,
                token: Some(token),
            },
            limits: crate::server::Limits::default(),
            web,
            simulation: crate::sim::Settings::from_process().in_project(&project.dir),
            trees: Some(Arc::new(crate::server::trees::Trees::open(
                &project.dir,
                handle.clone(),
                address,
            ))),
        };
        announced = started(&project.dir, address, links.as_deref(), args.no_open, err);
        Ok(crate::api::router_with(handle, &config))
    });
    let _ = state::file(&project.dir, OPEN_PAGE).and_then(|page| state::remove(&page));
    served.map_err(|e| CliError::server(e))?;
    announced?;
    Ok(0)
}

/// The shortest token taken from standard input: fewer characters are no secret but a mistake of the caller.
const SHORTEST: usize = 32;

/// The owner token in the first line of `input`.
fn token_from(input: impl std::io::BufRead) -> Result<String, CliError> {
    use std::io::BufRead as _;
    let mut line = String::new();
    std::io::BufReader::new(input.take(4096))
        .read_line(&mut line)
        .map_err(|e| CliError::token_input(e.to_string()))?;
    let token = line.trim();
    if token.len() < SHORTEST || !token.chars().all(|c| c.is_ascii_graphic()) {
        return Err(CliError::token_input(format!(
            "the first line is not a token of at least {SHORTEST} printable characters"
        )));
    }
    Ok(token.to_owned())
}

/// The owner's work is not done in the worktree of an agent: a server there would be one nobody decides in, and an
/// export would be of what nobody accepted.
pub(crate) fn not_in_a_tree(dir: &Path) -> Result<(), CliError> {
    match crate::server::trees::agent_of(dir) {
        Some(agent) => Err(CliError::agent_worktree(agent)),
        None => Ok(()),
    }
}

/// The web client to serve: `--ui DIR`, else the one compiled in.
fn assets(args: &EditArgs, env: &Env) -> Result<Assets, CliError> {
    match &args.ui {
        Some(dir) => {
            let dir = env.resolve(Some(dir));
            Assets::dir(&dir).ok_or_else(|| CliError::ui_dir(dir.display().to_string()))
        }
        None => Assets::embedded().ok_or_else(CliError::no_web_client),
    }
}

fn started(
    dir: &Path,
    address: SocketAddr,
    links: Option<&[String]>,
    no_open: bool,
    err: &mut dyn Write,
) -> Result<(), CliError> {
    let Some(links) = links else {
        return write_all(
            err,
            &format!(
                "editing {} at ws://{address}{} (HTTP API at http://{address}/api, MCP at http://{address}{})\n\
                 the owner token is in {}; `zap agent start --name NAME` makes an agent its own\n",
                dir.display(),
                crate::server::ws::SESSION_PATH,
                crate::api::mcp::MCP_PATH,
                crate::server::server_file(dir).unwrap_or_default().display(),
            ),
        );
    };
    write_all(err, &format!("editing {}\n", dir.display()))?;
    if !links.is_empty() {
        announce(links, dir, no_open, err)?;
    }
    write_all(
        err,
        &format!(
            "agents: `zap agent start --name NAME`, or `zap mcp`; HTTP at http://{address}/api, MCP at http://{address}{}\n",
            crate::api::mcp::MCP_PATH,
        ),
    )
}

/// Prints the login links and opens the first, this machine's, in the browser.
fn announce(links: &[String], dir: &Path, no_open: bool, err: &mut dyn Write) -> Result<(), CliError> {
    let opened = !no_open && links.first().is_some_and(|link| open(link, dir));
    for (i, link) in links.iter().enumerate() {
        let label = if i == 0 { "editor:" } else { "       " };
        let note = if i == 0 && opened {
            "   (opened in the default browser)"
        } else {
            ""
        };
        write_all(err, &format!("{label} {link}{note}\n"))?;
    }
    write_all(
        err,
        "each link logs one browser in; run `zap edit --web` here again for new links\n",
    )
}

/// The page [`open`] hands to the browser, in the project's [`state`].
const OPEN_PAGE: &str = "open.html";

/// Opens `link` in the default browser; `false` when there is none to open. The browser gets a private file
/// that leads to the link: a command line is visible to every user of the machine, and would hand them the
/// token before the browser spends it.
fn open(link: &str, dir: &Path) -> bool {
    let headless = cfg!(target_os = "linux")
        && ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .all(|name| std::env::var_os(name).is_none_or(|v| v.is_empty()));
    if headless {
        return false;
    }
    let html = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>ZapDesigner</title>\
         <meta http-equiv=\"refresh\" content=\"0;url={link}\">\n"
    );
    state::write(dir, OPEN_PAGE, &html).is_ok_and(|page| open::that_detached(page).is_ok())
}

/// New login links from the project's running server; `None` when it does not serve the web client.
fn new_links(running: &Running) -> Option<Vec<String>> {
    let token = running.token.as_ref()?;
    // The token must not travel to a proxy from the environment.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    let mut answer = agent
        .post(format!("http://{}{LINKS_PATH}", running.address))
        .header("authorization", format!("Bearer {token}"))
        .send_empty()
        .ok()?;
    serde_json::from_str(&answer.body_mut().read_to_string().ok()?).ok()
}

/// `zap batch`: holds the changes on disk back from the editor server until the last one is made.
pub fn batch(args: &BatchArgs, env: &Env) -> Result<u8, CliError> {
    let project = project::open(env, args.path.as_deref())?;
    let done = match args.step {
        BatchStep::Begin => state::write(&project.dir, HOLD, "").map(drop),
        BatchStep::End => crate::server::watch::hold_file(&project.dir).and_then(|file| state::remove(&file)),
    };
    done.map_err(|e| CliError::server(crate::server::ServerError::at(&project.dir, e)))?;
    Ok(0)
}
/// `zap mcp`: MCP on standard input and output, attached to the project's running editor server or to
/// one of its own. Standard output belongs to the protocol, so messages go to `err`.
pub fn mcp(args: &McpArgs, env: &Env, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.path.as_deref())?;
    let running = match args.attach {
        Some(address) => Some(Running { address, token: None }),
        None => crate::server::running(&project.dir),
    };
    let target = match running {
        Some(Running { address, token }) => crate::api::McpTarget::Attach {
            address,
            token: args.token.clone().or(token),
        },
        None if crate::server::trees::agent_of(&project.dir).is_some() => {
            return Err(CliError::no_server(project.dir.display().to_string()));
        }
        None => crate::api::McpTarget::Open {
            dir: project.dir.clone(),
            project: Box::new(
                crate::server::project_files(&project, project::zap_std(env).as_deref())
                    .map_err(|e| CliError::server(e))?,
            ),
            watch: !args.no_watch,
            listen: args.listen,
            token: login::secret().map_err(|e| CliError::server(e))?,
        },
    };
    if matches!(target, crate::api::McpTarget::Open { .. }) {
        write_all(
            err,
            "no editor is running for the project: what the agent proposes waits for a person only as long as this \
             runs; start `zap edit` first to decide on it there\n",
        )?;
    }
    let mut announced = Ok(());
    crate::api::run_mcp_stdio(target, |session| {
        announced = write_all(
            err,
            &format!("serving MCP on stdio for {} ({session})\n", project.dir.display()),
        );
    })
    .map_err(|e| CliError::api(e))?;
    announced?;
    Ok(0)
}
