//! `zap`: the Zap command line.

#[cfg(not(any(target_family = "wasm", target_env = "msvc")))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

#[cfg(not(target_family = "wasm"))]
fn main() -> std::process::ExitCode {
    use std::io::Write as _;
    use std::process::ExitCode;

    let env = match zap::cli::Env::from_process() {
        Ok(env) => env,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "zap: {error}");
            return ExitCode::from(2);
        }
    };
    let code = zap::cli::run(
        std::env::args_os(),
        &env,
        // Not locked for the whole run: `zap mcp` hands standard output to the MCP transport.
        &mut std::io::stdout(),
        &mut std::io::stderr().lock(),
    );
    ExitCode::from(code)
}

// The command line is native only; the package is built for WebAssembly for its `golden` test.
#[cfg(target_family = "wasm")]
fn main() {}
