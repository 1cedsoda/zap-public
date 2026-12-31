//! Child processes that work on what strangers wrote. Each has an end in time, in output and in memory, and ends with
//! everything it started: whoever stops waiting for one (a timeout, a session that is removed) kills it.

use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process_group};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::Command;

use crate::error::{ControlError, Result};

/// What one process may use.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub time: Duration,
    /// Of standard output and standard error together.
    pub output: usize,
    /// Address space, in bytes. Linux only, like `file`.
    pub memory: Option<u64>,
    /// The largest file it writes, in bytes.
    pub file: Option<u64>,
}

#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Kills a process group unless its leader was waited for: after that the number may be somebody else's.
struct Group(Option<Pid>);

impl Drop for Group {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

/// Runs `command`, called `name` in errors, within `limits`.
pub async fn run(name: &str, command: &mut Command, limits: Limits) -> Result<Output> {
    let failed = |e| ControlError::io(name.to_owned(), e);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(failed)?;
    let mut group = Group(child.id().and_then(|id| Pid::from_raw(id.cast_signed())));
    // After the start, because doing it before the program runs needs unsafe code. What the program allocates in its
    // first moments does not depend on what it reads.
    restrict(group.0, limits);
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let work = async {
        let left = AtomicUsize::new(limits.output);
        let read = tokio::try_join!(
            collect(name, out.as_mut(), &left),
            collect(name, err.as_mut(), &left)
        )?;
        let status = child.wait().await.map_err(failed)?;
        Ok((status, read))
    };
    let done = tokio::time::timeout(limits.time, work).await;
    let (status, (stdout, stderr)) = done.map_err(|_| {
        ControlError::limit(format!("`{name}` took longer than {} s", limits.time.as_secs()))
    })??;
    group.0 = None;
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Reads to the end, or until `left` is used up.
async fn collect(
    name: &str,
    from: Option<&mut (impl AsyncRead + Unpin)>,
    left: &AtomicUsize,
) -> Result<Vec<u8>> {
    let mut all = Vec::new();
    let Some(from) = from else {
        return Ok(all);
    };
    let mut buffer = vec![0u8; 16 << 10];
    loop {
        let n = from
            .read(&mut buffer)
            .await
            .map_err(|e| ControlError::io(name.to_owned(), e))?;
        if n == 0 {
            return Ok(all);
        }
        let rest = left.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(n));
        rest.map_err(|_| ControlError::limit(format!("`{name}` says more than it may")))?;
        all.extend_from_slice(buffer.get(..n).unwrap_or_default());
    }
}

#[cfg(target_os = "linux")]
fn restrict(process: Option<Pid>, limits: Limits) {
    use rustix::process::{Resource, Rlimit, prlimit};
    // Without a process the call would be about this one.
    let Some(process) = process else { return };
    let of = |most: u64| Rlimit {
        current: Some(most),
        maximum: Some(most),
    };
    for (resource, most) in [(Resource::As, limits.memory), (Resource::Fsize, limits.file)] {
        if let Some(most) = most {
            let _ = prlimit(Some(process), resource, of(most));
        }
    }
    let _ = prlimit(Some(process), Resource::Core, of(0));
}

#[cfg(not(target_os = "linux"))]
fn restrict(_process: Option<Pid>, _limits: Limits) {}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        time: Duration::from_secs(2),
        output: 1 << 20,
        memory: Some(1 << 30),
        file: Some(1 << 20),
    };

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[tokio::test]
    async fn a_process_ends_at_its_limits() {
        let said = run("sh", &mut sh("echo out; echo err >&2; exit 3"), LIMITS)
            .await
            .unwrap();
        assert_eq!(
            (said.status.code(), &said.stdout[..], &said.stderr[..]),
            (Some(3), &b"out\n"[..], &b"err\n"[..])
        );
        let endless = run(
            "sh",
            &mut sh("while :; do echo aaaaaaaaaaaaaaaaaaaaaaaaaaaa; done"),
            LIMITS,
        )
        .await;
        assert_eq!(endless.unwrap_err().code(), "control.limit");
        // The shell's child has the pipes too: waiting for them to close would be waiting for it.
        let begun = std::time::Instant::now();
        let silent = run("sh", &mut sh("sleep 60 & wait"), LIMITS).await;
        assert_eq!(silent.unwrap_err().code(), "control.limit");
        assert!(begun.elapsed() < Duration::from_secs(10));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_process_does_not_fill_the_disk() {
        let file = std::env::temp_dir().join(format!("zap-control-fill-{}", std::process::id()));
        let script = format!("sleep 0.2; head -c 5000000 /dev/zero > '{}'", file.display());
        let filled = run("sh", &mut sh(&script), LIMITS).await.unwrap();
        assert!(!filled.status.success());
        assert!(std::fs::metadata(&file).unwrap().len() <= 1 << 20);
        std::fs::remove_file(file).unwrap();
    }
}
