//! `zap-lsp`: the Zap language server over standard input and output.

#[cfg(not(target_family = "wasm"))]
fn main() -> std::process::ExitCode {
    use std::io::Write as _;
    use std::process::ExitCode;

    match zap::lsp::serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Standard output is the protocol channel; problems go to standard error.
            let _ = writeln!(std::io::stderr(), "zap-lsp: {error}");
            ExitCode::FAILURE
        }
    }
}

// The language server is native only; the package is built for WebAssembly for its `golden` test.
#[cfg(target_family = "wasm")]
fn main() {}
