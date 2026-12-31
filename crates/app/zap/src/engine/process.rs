//! One run of an engine program: input on standard input, both outputs collected, nothing left running.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[cfg(all(test, unix))]
mod tests;

/// The most bytes read from one output of an engine; more is an error, not a cut-off result.
const MAX_OUTPUT: u64 = 512 * 1024 * 1024;

/// Why a run has no outputs; each engine's adapter turns it into the error of its port.
#[inception::error]
pub enum ProcessError {
    #[code("engine.missing")]
    #[description("The engine program could not be started.")]
    Missing { reason: String },
    #[code("engine.timeout")]
    #[description("The engine took longer than allowed and was stopped.")]
    Timeout { milliseconds: u64 },
    #[code("engine.output")]
    #[description("The outputs of the engine could not be read.")]
    Output { detail: String },
    #[code("engine.lost")]
    #[description("The end of the engine could not be observed.")]
    Lost { detail: String },
}

#[derive(Debug)]
pub struct Finished {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Which output a reader thread collected.
enum Stream {
    Out,
    Err,
}

/// Runs `program` until it ends and has closed its outputs, or for `timeout`. Then it and everything it
/// started are killed, whatever the outcome. It sees the variables named in `environment`, no others: tokens and
/// keys stay here.
pub fn run(
    program: &Path,
    args: &[&str],
    environment: &[&str],
    input: Vec<u8>,
    timeout: Duration,
) -> Result<Finished, ProcessError> {
    let deadline = Instant::now() + timeout;
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .envs(environment.iter().filter_map(|v| Some((v, std::env::var_os(v)?))))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = command
        .spawn()
        .map_err(|e| ProcessError::missing(e.to_string()))?;
    let mut group = Group(child);

    if let Some(mut stdin) = group.0.stdin.take() {
        // An engine that stops early closes its input; its outputs say why.
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let (send, outputs) = mpsc::channel();
    if let Some(stdout) = group.0.stdout.take() {
        collect(stdout, Stream::Out, send.clone());
    }
    if let Some(stderr) = group.0.stderr.take() {
        collect(stderr, Stream::Err, send);
    }

    let timed_out = || ProcessError::timeout(u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX));
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    for _ in 0..2 {
        let left = deadline.saturating_duration_since(Instant::now());
        let (stream, bytes) = outputs.recv_timeout(left).map_err(|_| timed_out())?;
        let bytes = bytes.map_err(|e| ProcessError::output(e.to_string()))?;
        if bytes.len() as u64 > MAX_OUTPUT {
            return Err(ProcessError::output(format!(
                "the engine wrote more than {MAX_OUTPUT} bytes"
            )));
        }
        match stream {
            Stream::Out => stdout = bytes,
            Stream::Err => stderr = bytes,
        }
    }
    // Both outputs are closed, so the end is normally there or a moment away.
    let status = loop {
        match group.0.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
            Ok(None) => return Err(timed_out()),
            Err(e) => return Err(ProcessError::lost(e.to_string())),
        }
    };
    Ok(Finished {
        status,
        stdout,
        stderr,
    })
}

fn collect(
    stream: impl Read + Send + 'static,
    name: Stream,
    done: mpsc::Sender<(Stream, std::io::Result<Vec<u8>>)>,
) {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stream.take(MAX_OUTPUT + 1).read_to_end(&mut bytes);
        let _ = done.send((name, read.map(|_| bytes)));
    });
}

/// The engine and its process group, killed when the run is over: a wrapper script's children would
/// otherwise live on.
struct Group(Child);

impl Drop for Group {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = i32::try_from(self.0.id())
            .ok()
            .and_then(rustix::process::Pid::from_raw)
        {
            // Fails when nothing of the group is left.
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
