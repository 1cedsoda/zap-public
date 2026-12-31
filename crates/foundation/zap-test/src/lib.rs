//! Test harness for corpus tests: multi-case `.zap` files, inline expectations, text and hash references.
//! Used as a dev-dependency; depends on no compiler crate, the caller passes the compiler in as a closure.
//! Unlike the pure core crates it reads and writes files and reads `ZAP_BLESS`. It is the one corpus
//! runner of the workspace: every crate with a corpus calls [`main`] instead of walking files itself.
//!
//! # Corpus format
//!
//! - A line `// --- case: <name>` starts a case; the text before the first marker is the case `main`
//!   when it is not blank. Names use `[A-Za-z0-9_-]`.
//! - Inside a case, a line `// --- file: <path>` starts a further file of the case (an import, a library);
//!   the text before it is the case source, at [`CASE_PATH`]. [`Case::all_files`] lists them all.
//! - `//~ <severity> <code>` expects a diagnostic of that severity and code whose primary span starts on
//!   the same line; `//~^ …` on the line above, every further `^` one line more. Optional pins follow the
//!   code: `@<column>` (one-based, in chars) and `"<part of the message>"`. Several expectations may
//!   share a line (`//~ error a.b //~ warning c.d`). Every diagnostic must be expected, in every file of
//!   the case. A `//~` inside a Zap string literal is read as an expectation too.
//! - The compiler registers the case's files in its world and reports their ids with
//!   [`Outcome::with_file`]; without that, the case source is taken to be [`CASE_FILE`].
//! - Stage outputs are compared with `<file-stem>.<case>.<stage>.ref` next to the corpus file; a missing
//!   reference fails. A reference whose content starts with `hash:` holds the FNV-1a 64 hash of the
//!   output instead ([`hash_ref`]); on a mismatch the full output is written to `<ref>.actual`.
//! - `ZAP_BLESS=1` writes missing and differing references (keeping the hash form). A reference whose
//!   stage produced no output still fails; `ZAP_BLESS=prune` also deletes those.
//! - A corpus directory without a single case fails.
//!
//! # Running
//!
//! A `[[test]]` target with `harness = false` whose `main` calls [`main`]; every case is then a test of its
//! own (`<path>::<case>`) that can be filtered and runs in parallel. A runner that needs a world with the
//! standard library loads it once with [`read_files`] and registers it next to the case's files:
//!
//! ```ignore
//! fn main() {
//!     let std = crate::read_files(Path::new(STD_DIR), "std").expect("std");
//!     crate::main(CORPUS_DIR, move |case| {
//!         let files: Vec<(&str, &str)> = case.all_files().into_iter()
//!             .chain(std.iter().map(|(path, text)| (path.as_str(), text.as_str())))
//!             .collect();
//!         let world = build_world(&files);
//!         let id = |path: &str| world.resolve(&Root::Project, &VPath::new(path).unwrap()).unwrap();
//!         let result = compile(&world, id(crate::CASE_PATH));
//!         let mut outcome = crate::Outcome::new(result.diagnostics).with_stage("netlist", result.netlist);
//!         for (path, _) in case.all_files() {
//!             outcome = outcome.with_file(path, id(path));
//!         }
//!         outcome
//!     });
//! }
//! ```
//!
//! [`run_corpus`] runs all cases in one `#[test]` instead.

mod case;
mod check;
pub mod designs;
mod expect;
mod harness;
mod hash;
mod recorded;
mod report;
mod run;

pub use case::{CASE_PATH, Case, CaseFile, CorpusFile, FILE_MARKER, MARKER, split_cases};
pub use check::{CASE_FILE, check_diagnostics, check_outcome, compare_reference};
pub use expect::{Expectation, Problem, parse_expectations};
pub use harness::main;
pub use hash::{fnv1a64, hash_ref};
pub use recorded::Recorded;
pub use report::{Failure, Report};
pub use run::{Mode, Outcome, actual_path, discover, read_files, ref_path, run_corpus, run_dir};

/// Case and stage names: non-empty, ASCII letters, digits, `_` and `-` (they become parts of file names).
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}
