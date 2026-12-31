//! Checks on the performance baseline (`benches/phases`): the measured phases do real work, and the design rule check
//! agrees with a brute-force oracle.
#![cfg(not(target_family = "wasm"))]
// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

#[path = "../../benches/phases/suite/mod.rs"]
#[allow(dead_code, reason = "its command line is used by the bench only")]
mod suite;

mod board_settle;
#[path = "../../benches/route/boards.rs"]
mod boards;
#[path = "../../benches/route/drags.rs"]
#[allow(dead_code, reason = "the times are read by the bench only")]
mod drags;
mod drc_oracle;
mod report;
mod route;
mod smoke;
