//! The commands of `zap-control`. Everything that is set per server can come from the environment, for compose; secrets
//! come from files only, because an environment is shown by too many tools.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use e2b::{BuildOptions, ConnectionConfig, Template};

use crate::backend::SessionBackend;
use crate::backend::e2b::E2b;
use crate::backend::local::LocalProcess;
use crate::control::{Control, Options, say};
use crate::error::{ControlError, Result};
use crate::gateway::client::Client;
use crate::gateway::people::{Logins, User, Users};
use crate::gateway::{Address, Auth, Gateway};
use crate::git::Git;
use crate::secret::{self, Hash};
use crate::session::Person;
use crate::store::Store;

/// Hosted sessions of ZapDesigner: an editor per session in a sandbox, and the gateway in front of them.
#[derive(Debug, Parser)]
#[command(name = "zap-control", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Owns the sessions. For the gateway only: listens on loopback.
    Api(Box<Api>),
    /// What browsers and agents reach.
    Gateway(Box<Front>),
    /// The template of the sandboxes.
    Template {
        #[command(subcommand)]
        command: TemplateCommand,
    },
    /// Makes a token for a person: prints the line for the file of `gateway --users`, and the token to standard error.
    User(NewUser),
    /// Git's credential helper for one repository; Git runs it.
    #[command(hide = true)]
    Credential {
        #[arg(long)]
        repo: String,
        #[arg(long)]
        file: PathBuf,
        /// Git appends `get`, `store` or `erase`.
        operation: String,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum BackendName {
    /// Firecracker microVMs over the E2B API.
    E2b,
    /// Child processes, with nothing between the sessions.
    Local,
}

#[derive(Debug, Args)]
struct Api {
    #[arg(long, value_enum, default_value = "e2b", env = "ZAP_BACKEND")]
    backend: BackendName,
    #[arg(long, default_value = "127.0.0.1:8081", env = "ZAP_CONTROL_LISTEN")]
    listen: SocketAddr,
    /// The token the gateway shows, in a file.
    #[arg(long, env = "ZAP_CONTROL_TOKEN_FILE")]
    token_file: PathBuf,
    /// The database and the repositories.
    #[arg(long, default_value = "/var/lib/zap-control", env = "ZAP_DATA")]
    data: PathBuf,
    /// A repository sessions are made from, or all below an address that ends with `/`. Several separated by commas.
    #[arg(long = "repo", required = true, value_delimiter = ',', env = "ZAP_REPOS")]
    repos: Vec<String>,
    /// Lines of `https://user:token@host/path`: the credentials for the repositories.
    #[arg(long, env = "ZAP_GIT_TOKEN_FILE")]
    git_token_file: Option<PathBuf>,
    /// Seconds without a request before a session is committed, pushed and paused.
    #[arg(long, default_value_t = 1800, env = "ZAP_IDLE", value_parser = clap::value_parser!(u64).range(5..))]
    idle: u64,
    /// Days a paused session is kept.
    #[arg(long, default_value_t = 14, env = "ZAP_RETENTION_DAYS")]
    retention_days: u64,
    #[arg(long, default_value_t = 50, env = "ZAP_MAX_SESSIONS")]
    max_sessions: usize,
    #[command(flatten)]
    e2b: Service,
    #[arg(long, default_value = "zap-editor", env = "ZAP_TEMPLATE")]
    template: String,
    /// A host sandboxes may reach. Several separated by commas; without one they have no network.
    #[arg(long, value_delimiter = ',', env = "ZAP_OUTBOUND")]
    outbound: Vec<String>,
    /// The program `zap` (backend `local`).
    #[arg(long, default_value = "zap", env = "ZAP_PROGRAM")]
    zap: PathBuf,
    /// The built web client, for a `zap` without one (backend `local`).
    #[arg(long)]
    ui: Option<PathBuf>,
    /// The working trees (backend `local`).
    #[arg(long, default_value = "/var/lib/zap-sessions", env = "ZAP_SESSIONS")]
    sessions: PathBuf,
}

/// The sandbox service. Its addresses come from `E2B_API_URL` and `E2B_SANDBOX_URL`, as its SDKs read them.
#[derive(Debug, Args)]
struct Service {
    /// The key of the sandbox service, in a file; else `E2B_API_KEY`.
    #[arg(long, env = "E2B_API_KEY_FILE")]
    e2b_key_file: Option<PathBuf>,
}

impl Service {
    fn config(&self) -> Result<ConnectionConfig> {
        let config = ConnectionConfig::from_env();
        match &self.e2b_key_file {
            Some(file) => Ok(config.with_api_key(secret::read(file)?)),
            None => Ok(config),
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum AuthName {
    /// No login, for one person on their own machine.
    None,
    /// A token per person.
    Token,
}

#[derive(Debug, Args)]
struct Front {
    #[arg(long, default_value = "127.0.0.1:8080", env = "ZAP_GATEWAY_ADDR")]
    listen: SocketAddr,
    #[arg(long, value_enum, default_value = "none", env = "ZAP_AUTH")]
    auth: AuthName,
    /// The people, one line of `zap-control user` each (`--auth token`).
    #[arg(long, required_if_eq("auth", "token"), env = "ZAP_USERS_FILE")]
    users: Option<PathBuf>,
    /// Who works here, `Ada Lovelace <ada@example.com>`: the author of the commits (`--auth none`).
    #[arg(long, required_if_eq("auth", "none"), env = "ZAP_PERSON")]
    person: Option<String>,
    /// The address people open, `https://zap.example`; else that of `--listen`.
    #[arg(long, env = "ZAP_PUBLIC_URL")]
    public_url: Option<String>,
    /// Gives every session a host `<session>.<domain>` of its own; with the port if it is not the usual one.
    #[arg(long, required_if_eq("auth", "token"), env = "ZAP_SESSION_DOMAIN")]
    session_domain: Option<String>,
    #[arg(long, default_value = "http://127.0.0.1:8081", env = "ZAP_CONTROL_URL")]
    control: String,
    /// The token of `zap-control api`, in a file.
    #[arg(long, env = "ZAP_CONTROL_TOKEN_FILE")]
    token_file: PathBuf,
}

#[derive(Debug, Subcommand)]
enum TemplateCommand {
    /// Builds the template from the Dockerfile in a directory, under a name.
    Build {
        /// Has the Dockerfile and the static program `zap`.
        dir: PathBuf,
        #[arg(long, default_value = "zap-editor", env = "ZAP_TEMPLATE")]
        name: String,
        #[command(flatten)]
        e2b: Service,
        #[arg(long, default_value_t = 2)]
        cpus: u32,
        #[arg(long, default_value_t = 2048)]
        memory_mb: u32,
    },
}

#[derive(Debug, Args)]
struct NewUser {
    /// 1 to 32 of `a-z`, `0-9`, `-`, `_`.
    name: String,
    #[arg(long)]
    full_name: String,
    #[arg(long)]
    email: String,
}

/// How long a person who was taken out can still see something.
const LOOK: Duration = Duration::from_secs(15);

/// How long the sandbox service may take for one call.
const PATIENCE: Duration = Duration::from_secs(120);

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    // Whatever is made from here on, also by the programs this one starts, is for this user only.
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    let result = match cli.command {
        // Git runs this one within its own limit of memory, in which the threads of a runtime may not fit.
        Command::Credential {
            repo,
            file,
            operation,
        } => credential(&repo, &file, &operation),
        command => match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
            Ok(runtime) => runtime.block_on(run(command)),
            Err(e) => Err(ControlError::io("the runtime".to_owned(), e)),
        },
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let (code, message) = error.answer();
            say(&format!("{code}: {message}"));
            ExitCode::FAILURE
        }
    }
}

fn credential(repo: &str, file: &std::path::Path, operation: &str) -> Result<()> {
    if operation == "get" {
        crate::git::credential(repo, file, std::io::stdin().lock(), &mut std::io::stdout())?;
    }
    Ok(())
}
fn print(text: &str) -> Result<()> {
    use std::io::Write as _;
    writeln!(std::io::stdout(), "{text}").map_err(|e| ControlError::io("standard output".to_owned(), e))
}

async fn run(command: Command) -> Result<()> {
    match command {
        Command::Api(options) => api(*options).await,
        Command::Gateway(options) => gateway(*options).await,
        Command::Template {
            command:
                TemplateCommand::Build {
                    dir,
                    name,
                    e2b,
                    cpus,
                    memory_mb,
                },
        } => {
            let file = dir.join("Dockerfile");
            let text = std::fs::read_to_string(&file).map_err(|e| ControlError::at(&file, e))?;
            let template = Template::from_dockerfile(&text)
                .map_err(|e| ControlError::sandbox(e))?
                .context(dir);
            let options = BuildOptions {
                cpu_count: Some(cpus),
                memory_mb: Some(memory_mb),
                on_log: Some(Arc::new(|entry| say(&entry.message))),
                ..BuildOptions::default()
            };
            let built = template
                .build(&name, options, &e2b.config()?)
                .await
                .map_err(|e| ControlError::sandbox(e))?;
            print(&built.template_id)
        }
        Command::User(new) => {
            let person = Person {
                name: new.name,
                full_name: new.full_name,
                email: new.email,
            };
            if !person.is_valid() {
                return Err(ControlError::config(
                    "the name or the address cannot be used".to_owned(),
                ));
            }
            let token = secret::token()?;
            let user = User {
                person,
                token_sha256: Hash::of(&token).to_string(),
            };
            let line = serde_json::to_string(&user).map_err(|e| ControlError::config(e.to_string()))?;
            print(&line)?;
            say(&format!(
                "the token of {}, shown only now: {token}",
                user.person.name
            ));
            Ok(())
        }
        Command::Credential {
            repo,
            file,
            operation,
        } => credential(&repo, &file, &operation),
    }
}

/// A client that goes only where it is told: no proxy of the environment sees a token, no redirect takes one along.
fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .http1_only()
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| ControlError::request(e))
}

/// Ends with an interrupt, or with what `docker stop` and systemd send.
async fn stopped() {
    let mut term = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(term) => term,
        Err(_) => return std::future::pending().await,
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
}

async fn serve(listen: SocketAddr, name: &str, router: axum::Router) -> Result<()> {
    let at = |e| ControlError::io(listen.to_string(), e);
    let listener = tokio::net::TcpListener::bind(listen).await.map_err(at)?;
    let address = listener.local_addr().map_err(at)?;
    say(&format!("{name} listens at http://{address}"));
    // Not a graceful end: open WebSockets would keep the process.
    tokio::select! {
        served = axum::serve(listener, router).into_future() => served.map_err(at),
        () = stopped() => Ok(()),
    }
}

fn only_loopback(listen: SocketAddr, what: &str) -> Result<()> {
    if listen.ip().is_loopback() {
        Ok(())
    } else {
        Err(ControlError::config(format!(
            "{what} listens on loopback only, not on {listen}"
        )))
    }
}

/// Compose sets a variable without a value to nothing.
fn filled(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty())
}

async fn api(mut options: Api) -> Result<()> {
    options.repos.retain(|r| !r.trim().is_empty());
    options.outbound.retain(|h| !h.trim().is_empty());
    if options.repos.is_empty() {
        return Err(ControlError::config(
            "`--repo` (ZAP_REPOS) names no repository".to_owned(),
        ));
    }
    only_loopback(options.listen, "zap-control api")?;
    let token = secret::read(&options.token_file)?;
    secret::private_dir(&options.data)?;
    let http = client()?;
    match options.backend {
        BackendName::E2b => {
            // More than the idle time, so that a new sandbox is still there for the commit.
            let lasting = Duration::from_secs(options.idle) + Duration::from_secs(900);
            let outbound = options.outbound.clone();
            let config = options.e2b.config()?;
            if config.api_key.as_deref().is_none_or(|key| key.trim().is_empty()) {
                return Err(ControlError::config(
                    "E2B_API_KEY is not set: the sandbox service would serve everybody who reaches it, as root".to_owned(),
                ));
            }
            let backend = E2b::new(config, options.template.clone(), outbound, lasting, http.clone());
            run_api(backend, options, token, http).await
        }
        BackendName::Local => {
            let sessions =
                std::path::absolute(&options.sessions).map_err(|e| ControlError::at(&options.sessions, e))?;
            say("the backend `local` separates sessions neither from each other nor from this machine");
            let backend = LocalProcess::new(sessions, options.zap.clone(), options.ui.clone());
            run_api(backend, options, token, http).await
        }
    }
}

async fn run_api<B: SessionBackend>(
    backend: B,
    options: Api,
    token: String,
    http: reqwest::Client,
) -> Result<()> {
    let data = std::path::absolute(&options.data).map_err(|e| ControlError::at(&options.data, e))?;
    let store = Store::open(&data.join("sessions.db"), B::NAME)?;
    let git = Git {
        allowed: options.repos,
        credentials: options.git_token_file,
        program: std::env::current_exe().map_err(|e| ControlError::io("this program".to_owned(), e))?,
    };
    let limits = Options {
        data,
        idle: Duration::from_secs(options.idle),
        retention: Duration::from_secs(options.retention_days * 24 * 3600),
        max_sessions: options.max_sessions,
        patience: PATIENCE,
    };
    let control = Control::new(backend, store, git, limits, http).await?;
    let tending = tokio::spawn(Arc::clone(&control).tend());
    let served = serve(
        options.listen,
        "zap-control api",
        crate::api::router(Arc::clone(&control), &token),
    )
    .await;
    tending.abort();
    control.close().await;
    served
}

async fn gateway(options: Front) -> Result<()> {
    let missing = |what: &str| ControlError::config(format!("`{what}` is missing"));
    let sessions = filled(options.session_domain);
    let auth = match options.auth {
        AuthName::None => {
            only_loopback(options.listen, "the gateway without a login")?;
            let text = filled(options.person).ok_or_else(|| missing("--person"))?;
            Auth::None(person(&text)?)
        }
        AuthName::Token => {
            let users = Users {
                file: options.users.ok_or_else(|| missing("--users"))?,
            };
            // A mistake in the file shows at the start and not at the first login.
            users.all()?;
            if sessions.is_none() {
                return Err(missing("--session-domain"));
            }
            Auth::Token(users)
        }
    };
    let url = filled(options.public_url).unwrap_or_else(|| format!("http://{}", options.listen));
    let loopback = matches!(auth, Auth::None(_));
    let http = client()?;
    let gateway = Gateway {
        auth,
        address: Address::parse(&url, sessions.as_deref(), loopback)?,
        control: Client::new(http.clone(), &options.control, secret::read(&options.token_file)?),
        http,
        look: LOOK,
        logins: Logins::default(),
    };
    serve(
        options.listen,
        "the gateway",
        crate::gateway::router(Arc::new(gateway)),
    )
    .await
}

/// `Ada Lovelace <ada@example.com>`; the participant is called after the address.
fn person(text: &str) -> Result<Person> {
    let bad = || ControlError::config(format!("`{text}` is not like `Ada Lovelace <ada@example.com>`"));
    let (full_name, email) = text.split_once('<').ok_or_else(bad)?;
    let email = email.trim().strip_suffix('>').ok_or_else(bad)?;
    let local = email.split('@').next().unwrap_or_default().to_ascii_lowercase();
    let name: String = local
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let person = Person {
        name: name.trim_matches(['-', '_']).chars().take(32).collect(),
        full_name: full_name.trim().to_owned(),
        email: email.to_owned(),
    };
    if person.is_valid() { Ok(person) } else { Err(bad()) }
}
