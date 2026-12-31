//! Sessions as child processes of this one, where there is no KVM. *Nothing separates them* from each other, from this
//! service and its secrets, or from the machine: for one person's own repositories only.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process_group};
use serde::Deserialize;
use tokio::io::AsyncWriteExt as _;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

use super::{Said, SessionBackend};
use crate::error::{ControlError, Result};
use crate::process::{self, Limits};
use crate::secret::private_dir;
use crate::session::{SessionId, Upstream};

/// How long an editor has to end by itself: it closes its connections and writes what is open.
const GRACE: Duration = Duration::from_secs(5);
const COMMAND: Limits = Limits {
    time: Duration::from_secs(120),
    output: super::LONGEST_SAID,
    memory: Some(4 << 30),
    file: Some(2 << 30),
};

#[derive(Debug)]
pub struct LocalProcess {
    /// A directory per session.
    root: PathBuf,
    /// The program `zap`.
    zap: PathBuf,
    /// Its web client, where it has none built in.
    ui: Option<PathBuf>,
    editors: Mutex<HashMap<String, Arc<Mutex<Editor>>>>,
}

#[derive(Debug)]
struct Editor {
    child: Child,
}

/// The part of the editor's `server.json` that matters here.
#[derive(Deserialize)]
struct ServerInfo {
    address: SocketAddr,
    pid: u32,
}

/// Where the editor of the place `home` keeps what it remembers (`ZAP_STATE_DIR`): never in the repository.
fn state(home: &Path) -> PathBuf {
    home.join("state")
}

impl LocalProcess {
    pub fn new(root: PathBuf, zap: PathBuf, ui: Option<PathBuf>) -> LocalProcess {
        LocalProcess {
            root,
            zap,
            ui,
            editors: Mutex::default(),
        }
    }

    fn dir(&self, place: &str) -> Result<PathBuf> {
        // Places come from the database; still, the name becomes a path that is deleted.
        let id =
            SessionId::parse(place).ok_or_else(|| ControlError::backend(format!("`{place}` is no place")))?;
        Ok(self.root.join(id.as_str()))
    }

    fn command(&self, program: &Path, place: &Path) -> Command {
        let mut command = Command::new(program);
        // Nothing of this service's environment: it may name secrets.
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", place.join("home"))
            .env("ZAP_STATE_DIR", state(place))
            .env("LANG", "C.UTF-8")
            .kill_on_drop(true);
        command
    }

    async fn running(&self, place: &str) -> Option<u32> {
        let editor = self.editors.lock().await.get(place).cloned()?;
        let mut editor = editor.lock().await;
        match editor.child.try_wait() {
            Ok(None) => editor.child.id(),
            _ => None,
        }
    }

    async fn stop(&self, place: &str) {
        let Some(editor) = self.editors.lock().await.remove(place) else {
            return;
        };
        let mut editor = editor.lock().await;
        let group = editor.child.id().and_then(|id| Pid::from_raw(id.cast_signed()));
        if let Some(group) = group {
            let _ = kill_process_group(group, Signal::TERM);
            if tokio::time::timeout(GRACE, editor.child.wait()).await.is_err() {
                let _ = kill_process_group(group, Signal::KILL);
            }
        }
        let _ = editor.child.wait().await;
    }

    /// Ends an editor that a killed `zap-control` left behind: two editors would write the same files.
    async fn end_orphan(&self, home: &Path) {
        let Ok(text) = std::fs::read_to_string(home.join("pid")) else {
            return;
        };
        let Ok(pid) = text.trim().parse::<i32>() else {
            return;
        };
        // The number may belong to another program by now. Without /proc (macOS) nothing is ended.
        let command = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        if !String::from_utf8_lossy(&command).contains(home.to_string_lossy().as_ref()) {
            return;
        }
        if let Some(group) = Pid::from_raw(pid) {
            let _ = kill_process_group(group, Signal::TERM);
            tokio::time::sleep(Duration::from_secs(1)).await;
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

impl SessionBackend for LocalProcess {
    const NAME: &'static str = "local";

    async fn create(&self, id: &SessionId, _whose: &str) -> Result<String> {
        let dir = self.root.join(id.as_str());
        private_dir(&self.root)?;
        private_dir(&dir)?;
        for name in ["repo", "home", "state"] {
            private_dir(&dir.join(name))?;
        }
        Ok(id.to_string())
    }

    async fn wake(&self, _place: &str, _lasting: Duration) -> Result<()> {
        Ok(())
    }

    async fn start(&self, place: &str, dir: &str, token: &str) -> Result<()> {
        if self.running(place).await.is_some() {
            return Ok(());
        }
        self.stop(place).await;
        let home = self.dir(place)?;
        self.end_orphan(&home).await;
        let project = home.join("repo").join(dir);
        let at = |e| ControlError::at(&home, e);
        // The same port as last time if it is free: the browser's cookie has it in its name.
        let last = home.join("port");
        let port: u16 = std::fs::read_to_string(&last)
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0);
        let free = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.is_ok();
        let port = if free { port } else { 0 };
        // Places of an older version were open to others.
        private_dir(&home)?;
        let log = home.join("editor.log");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let log = options.open(log).map_err(at)?;
        let mut command = self.command(&self.zap, &home);
        command.args(["edit", "--web", "--no-open", "--token-stdin", "--listen"]);
        command.arg(format!("127.0.0.1:{port}"));
        if let Some(ui) = &self.ui {
            command.arg("--ui").arg(ui);
        }
        let mut child = command
            .arg(&project)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(log)
            .process_group(0)
            .spawn()
            .map_err(|e| ControlError::at(&self.zap, e))?;
        if let Some(pid) = child.id() {
            std::fs::write(home.join("pid"), pid.to_string()).map_err(at)?;
        }
        if let Some(mut input) = child.stdin.take() {
            input
                .write_all(format!("{token}\n").as_bytes())
                .await
                .map_err(at)?;
        }
        let editor = Arc::new(Mutex::new(Editor { child }));
        self.editors.lock().await.insert(place.to_owned(), editor);
        Ok(())
    }

    async fn upstream(&self, place: &str) -> Result<Option<Upstream>> {
        let Some(pid) = self.running(place).await else {
            return Ok(None);
        };
        let home = self.dir(place)?;
        // One directory per project: that of the session, and those of its agents' working trees, which name the same
        // server.
        let projects = std::fs::read_dir(state(&home)).into_iter().flatten().flatten();
        let infos = projects.filter_map(|project| {
            let text = std::fs::read_to_string(project.path().join("server.json")).ok()?;
            serde_json::from_str::<ServerInfo>(&text).ok()
        });
        // The file of an earlier run may still be there. Only loopback: the gateway sends tokens there.
        Ok(infos
            .into_iter()
            .find(|i| i.pid == pid && i.address.ip().is_loopback())
            .map(|info| {
                let port = info.address.port();
                let _ = std::fs::write(home.join("port"), port.to_string());
                Upstream {
                    base: format!("http://{}", info.address),
                    headers: Vec::new(),
                    port,
                }
            }))
    }

    async fn run(&self, place: &str, command: &[&str]) -> Result<Said> {
        let home = self.dir(place)?;
        let (program, args) = command
            .split_first()
            .ok_or_else(|| ControlError::backend("no command".to_owned()))?;
        let mut command = self.command(Path::new(program), &home);
        command.args(args).current_dir(home.join("repo"));
        let output = process::run(program, &mut command, COMMAND).await?;
        Ok(Said {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    async fn put(&self, place: &str, from: &Path, name: &str) -> Result<()> {
        let to = self.dir(place)?.join(name);
        std::fs::copy(from, &to)
            .map(drop)
            .map_err(|e| ControlError::at(&to, e))
    }

    async fn get(&self, place: &str, name: &str, to: &Path, limit: u64) -> Result<()> {
        let from = self.dir(place)?.join(name);
        let meta = std::fs::symlink_metadata(&from).map_err(|e| ControlError::at(&from, e))?;
        if !meta.is_file() {
            return Err(ControlError::backend(format!("`{name}` is no regular file")));
        }
        let size = meta.len();
        if size > limit {
            return Err(ControlError::backend(format!(
                "`{name}` has {size} bytes, more than {limit}"
            )));
        }
        std::fs::copy(&from, to)
            .map(drop)
            .map_err(|e| ControlError::at(to, e))
    }

    async fn keep(&self, _place: &str, _lasting: Duration) -> Result<()> {
        Ok(())
    }

    async fn sleep(&self, place: &str) -> Result<()> {
        self.stop(place).await;
        Ok(())
    }

    async fn close(&self) {
        let places: Vec<String> = self.editors.lock().await.keys().cloned().collect();
        for place in places {
            self.stop(&place).await;
        }
    }
    async fn remove(&self, place: &str) -> Result<()> {
        self.stop(place).await;
        let dir = self.dir(place)?;
        match std::fs::remove_dir_all(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(ControlError::at(&dir, e)),
            _ => Ok(()),
        }
    }
}
