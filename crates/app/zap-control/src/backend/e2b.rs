//! Sessions in Firecracker microVMs, over the API of E2B: `e2b-minimal` on this host, or any other server of it.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use e2b::{
    CommandOptions, ConnectionConfig, NetworkOptions, OnTimeout, Sandbox, SandboxOptions, WriteOptions,
};
use futures_util::StreamExt as _;
use tokio::io::AsyncWriteExt as _;

use super::{Said, SessionBackend};
use crate::error::{ControlError, Result};
use crate::session::{SessionId, Upstream};

/// The port of the editor in every sandbox.
pub const PORT: u16 = 7878;
const HOME: &str = "/home/user";
const COMMAND: Duration = Duration::from_secs(120);
/// All addresses: with it denied, only what is allowed by name is reached.
const EVERYTHING: &str = "0.0.0.0/0";

#[derive(Debug)]
pub struct E2b {
    config: ConnectionConfig,
    template: String,
    /// The hosts a sandbox reaches; none of them means no network at all.
    outbound: Vec<String>,
    /// How long a new sandbox lives without [`SessionBackend::keep`].
    lasting: Duration,
    http: reqwest::Client,
    /// The sandboxes this process has talked to: each with its access tokens.
    known: Mutex<HashMap<String, Sandbox>>,
}

fn failed(e: e2b::Error) -> ControlError {
    ControlError::sandbox(e)
}

impl E2b {
    pub fn new(
        config: ConnectionConfig,
        template: String,
        outbound: Vec<String>,
        lasting: Duration,
        http: reqwest::Client,
    ) -> E2b {
        E2b {
            config,
            template,
            outbound,
            lasting,
            http,
            known: Mutex::default(),
        }
    }

    fn remember(&self, sandbox: Sandbox) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.insert(sandbox.sandbox_id().to_owned(), sandbox);
    }

    fn known(&self, place: &str) -> Option<Sandbox> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.get(place).cloned()
    }

    async fn sandbox(&self, place: &str) -> Result<Sandbox> {
        match self.known(place) {
            Some(sandbox) => Ok(sandbox),
            None => {
                let sandbox = Sandbox::connect(place, Some(self.lasting), &self.config)
                    .await
                    .map_err(failed)?;
                self.remember(sandbox.clone());
                Ok(sandbox)
            }
        }
    }

    /// The outbound rules: named hosts and nothing else.
    fn network(&self) -> NetworkOptions {
        NetworkOptions {
            allow_out: (!self.outbound.is_empty()).then(|| self.outbound.clone()),
            deny_out: Some(vec![EVERYTHING.to_owned()]),
            // Without the traffic token, which only the gateway sends, no port of the sandbox is reached.
            allow_public_traffic: Some(false),
            ..NetworkOptions::default()
        }
    }

    async fn is_editing(&self, sandbox: &Sandbox) -> Result<bool> {
        let processes = sandbox.commands.list().await.map_err(failed)?;
        Ok(processes
            .iter()
            .any(|p| p.args.iter().any(|a| a.contains(EDITOR))))
    }
}

/// How the editor's process is recognized.
const EDITOR: &str = "zap edit --web";

fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

impl SessionBackend for E2b {
    const NAME: &'static str = "e2b";

    async fn create(&self, id: &SessionId, whose: &str) -> Result<String> {
        let options = SandboxOptions::default()
            .template(&self.template)
            .timeout(self.lasting)
            .metadata("zap-session", id.as_str())
            .metadata("zap-owner", whose)
            .on_timeout(OnTimeout::Pause { keep_memory: true })
            .network(self.network())
            .config(self.config.clone());
        let sandbox = Sandbox::create(options).await.map_err(failed)?;
        let place = sandbox.sandbox_id().to_owned();
        let made = sandbox.files.make_dir(&format!("{HOME}/repo")).await;
        self.remember(sandbox);
        if let Err(e) = made {
            let _ = self.remove(&place).await;
            return Err(failed(e));
        }
        Ok(place)
    }

    async fn wake(&self, place: &str, lasting: Duration) -> Result<()> {
        let sandbox = Sandbox::connect(place, Some(lasting), &self.config)
            .await
            .map_err(failed)?;
        self.remember(sandbox);
        Ok(())
    }

    async fn start(&self, place: &str, dir: &str, token: &str) -> Result<()> {
        let sandbox = self.sandbox(place).await?;
        if self.is_editing(&sandbox).await? {
            return Ok(());
        }
        let project = quoted(&format!("{HOME}/repo/{dir}"));
        let command = format!(
            "umask 077; exec {EDITOR} --no-open --token-stdin --listen 0.0.0.0:{PORT} {project} > {HOME}/editor.log 2>&1"
        );
        let options = CommandOptions::default()
            .cwd(HOME)
            .stdin(true)
            .max_output(super::LONGEST_SAID)
            .timeout(Duration::ZERO);
        let editor = sandbox.commands.spawn(&command, options).await.map_err(failed)?;
        // The token is not in the command line or a file, where other processes of the sandbox would read it.
        editor.send_stdin(format!("{token}\n")).await.map_err(failed)
    }

    async fn upstream(&self, place: &str) -> Result<Option<Upstream>> {
        let sandbox = self.sandbox(place).await?;
        let mut headers = Vec::new();
        let base = match &self.config.sandbox_url {
            Some(url) => {
                headers.push(("e2b-sandbox-id".to_owned(), place.to_owned()));
                headers.push(("e2b-sandbox-port".to_owned(), PORT.to_string()));
                url.trim_end_matches('/').to_owned()
            }
            None => format!("https://{}", sandbox.get_host(PORT)),
        };
        if let Some(token) = sandbox.traffic_access_token() {
            headers.push(("e2b-traffic-access-token".to_owned(), token.to_owned()));
        }
        Ok(Some(Upstream {
            base,
            headers,
            port: PORT,
        }))
    }

    async fn run(&self, place: &str, command: &[&str]) -> Result<Said> {
        let sandbox = self.sandbox(place).await?;
        let line = command.iter().map(|w| quoted(w)).collect::<Vec<_>>().join(" ");
        let options = CommandOptions::default()
            .cwd(format!("{HOME}/repo"))
            .max_output(super::LONGEST_SAID)
            .timeout(COMMAND);
        let result = match sandbox.commands.run(&line, options).await {
            Ok(result) => result,
            Err(e2b::Error::CommandExit(result)) => *result,
            Err(e) => return Err(failed(e)),
        };
        Ok(Said {
            code: result.exit_code,
            stdout: result.stdout,
            stderr: result.stderr,
        })
    }

    async fn put(&self, place: &str, from: &Path, name: &str) -> Result<()> {
        let sandbox = self.sandbox(place).await?;
        let data = tokio::fs::read(from)
            .await
            .map_err(|e| ControlError::at(from, e))?;
        let options = WriteOptions {
            use_octet_stream: true,
            ..WriteOptions::default()
        };
        let written = sandbox
            .files
            .write_with(&format!("{HOME}/{name}"), data, options)
            .await;
        written.map(drop).map_err(failed)
    }

    /// Reads the file as it comes and stops at the limit: what the sandbox says about its size means nothing.
    async fn get(&self, place: &str, name: &str, to: &Path, limit: u64) -> Result<()> {
        let sandbox = Arc::new(self.sandbox(place).await?);
        let base = self.config.sandbox_base(place, sandbox.sandbox_domain());
        let mut request = self
            .http
            .get(format!("{base}/files?path={HOME}/{name}&username=user"))
            .header("e2b-sandbox-id", place)
            .header("e2b-sandbox-port", e2b::ENVD_PORT);
        if let Some(token) = sandbox.envd_access_token() {
            request = request.header("x-access-token", token);
        }
        let answer = request.send().await.and_then(reqwest::Response::error_for_status);
        let mut body = answer.map_err(|e| ControlError::request(e))?.bytes_stream();
        let at = |e| ControlError::at(to, e);
        let mut file = tokio::fs::File::create(to).await.map_err(at)?;
        let mut size = 0u64;
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|e| ControlError::request(e))?;
            size += chunk.len() as u64;
            if size > limit {
                return Err(ControlError::backend(format!(
                    "`{name}` has more than {limit} bytes"
                )));
            }
            file.write_all(&chunk).await.map_err(at)?;
        }
        file.flush().await.map_err(at)
    }

    async fn keep(&self, place: &str, lasting: Duration) -> Result<()> {
        Sandbox::set_timeout_by_id(place, lasting, &self.config)
            .await
            .map_err(failed)
    }

    async fn sleep(&self, place: &str) -> Result<()> {
        Sandbox::pause_by_id(place, true, &self.config)
            .await
            .map(drop)
            .map_err(failed)
    }

    async fn remove(&self, place: &str) -> Result<()> {
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(place);
        Sandbox::kill_by_id(place, &self.config)
            .await
            .map(drop)
            .map_err(failed)
    }
}
