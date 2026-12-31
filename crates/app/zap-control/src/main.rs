//! `zap-control`: see the library.

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    zap_control::cli::main()
}

/// The sandboxes and the processes of sessions run on Unix only.
#[cfg(not(unix))]
fn main() {}
