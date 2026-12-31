use std::path::Path;
use std::time::{Duration, Instant};

use crate::engine::process::{ProcessError, ProcessErrorKind, run};

fn sh(script: &str, input: &[u8], timeout: Duration) -> Result<super::Finished, ProcessError> {
    run(
        Path::new("/bin/sh"),
        &["-c", script],
        &["PATH"],
        input.to_vec(),
        timeout,
    )
}

const LONG: Duration = Duration::from_secs(30);

#[test]
fn both_outputs_and_the_status_come_back_whatever_their_size() {
    // Larger than a pipe's buffer in every direction, so reading and writing must overlap.
    let input = vec![b'x'; 1 << 20];
    let done = sh("tee /dev/stderr; exit 3", &input, LONG).unwrap();
    assert_eq!(done.status.code(), Some(3));
    assert_eq!(done.stdout.len(), input.len());
    assert_eq!(done.stderr.len(), input.len());
}

#[test]
fn a_program_that_ignores_its_input_is_no_error() {
    let done = sh("echo done", &vec![b'x'; 1 << 20], LONG).unwrap();
    assert_eq!(done.stdout, b"done\n");
}

#[test]
fn the_engine_does_not_see_our_environment() {
    // Cargo sets this one for every test.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let done = sh("echo \"[$CARGO_MANIFEST_DIR]\"", b"", LONG).unwrap();
    assert_eq!(done.stdout, b"[]\n");
}

#[test]
fn a_hung_process_and_its_children_are_killed_on_timeout() {
    let pids = std::env::temp_dir().join(format!("zap-engine-hang-{}", std::process::id()));
    let script = format!("sleep 600 & echo $$ $! > '{}'; wait", pids.display());
    let start = Instant::now();
    let error = sh(&script, b"", Duration::from_millis(500)).unwrap_err();
    assert_eq!(error.code(), "engine.timeout");
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());

    let text = std::fs::read_to_string(&pids).unwrap();
    let _ = std::fs::remove_file(&pids);
    let pids: Vec<i32> = text.split_whitespace().map(|p| p.parse().unwrap()).collect();
    assert_eq!(pids.len(), 2);
    for pid in pids {
        assert!(gone(pid), "process {pid} still runs");
    }
}

/// Whether a process ended; an orphan is a zombie until init collects it.
fn gone(pid: i32) -> bool {
    let Some(pid) = rustix::process::Pid::from_raw(pid) else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let zombie = std::fs::read_to_string(format!("/proc/{}/stat", pid.as_raw_nonzero()))
            .is_ok_and(|s| s.rsplit(')').next().is_some_and(|rest| rest.starts_with(" Z")));
        if zombie || rustix::process::test_kill_process(pid).is_err() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn a_background_child_that_keeps_the_output_open_counts_as_running() {
    let error = sh("sleep 600 & exit 0", b"", Duration::from_millis(300)).unwrap_err();
    assert_eq!(error.code(), "engine.timeout");
}

#[test]
fn a_program_that_is_not_there_is_missing() {
    let error = run(Path::new("/nowhere/engine"), &[], &[], Vec::new(), LONG).unwrap_err();
    assert!(
        matches!(error.kind(), ProcessErrorKind::Missing { .. }),
        "{error:?}"
    );
}
