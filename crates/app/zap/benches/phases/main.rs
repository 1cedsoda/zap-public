//! `cargo bench -p zap --bench phases -- ..`: the performance baseline of ZapDesigner.

use std::process::ExitCode;

mod suite;

/// As in the programs.
#[cfg(not(any(target_family = "wasm", target_env = "msvc")))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

fn main() -> ExitCode {
    let code = suite::main_with(
        std::env::args().skip(1),
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    ExitCode::from(code)
}
