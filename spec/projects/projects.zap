// --- case: path
// Projects next to and inside each other (spec 4.1; docs/19, "Project root and dependency projects").
//
// The files of a case lie in one Git repository on a disk; the case is the project of its directory `board/`,
// analyzed from its root file as `zap check` does. The text of a case itself says what it shows.

// `d::a::b` is the declaration `b` in `src/a.zap` of the dependency `d`, relative to the manifest that names it.
// --- file: board/zap.toml
[dependencies]
shared = { path = "../shared-blocks" }
// --- file: board/src/main.zap
use shared::sizes::half
use shared::power::buck::width
let a = half
let b = width
// --- file: shared-blocks/zap.toml
[package]
name = "blocks"
// --- file: shared-blocks/src/sizes.zap
let half = 0.5
// --- file: shared-blocks/src/power/buck.zap
let width = 2

// --- case: own_names
// `project` and a relative path stay in the project of the file that writes them.
// --- file: board/zap.toml
[dependencies]
shared = { path = "../shared" }
// --- file: board/src/main.zap
use project::sizes::one
use shared::sizes::two
let a = one
let b = two
// --- file: board/src/sizes.zap
let one = 1
// --- file: shared/zap.toml
// --- file: shared/src/sizes.zap
use project::base::first
use ./more::three
let two = first + three
// --- file: shared/src/base.zap
let first = 1
// --- file: shared/src/more.zap
let three = 3

// --- case: dash
// A `-` in the name is `_` in a `use`.
// --- file: board/zap.toml
[dependencies]
acme-lib = { path = "../acme" }
// --- file: board/src/main.zap
use acme_lib::sizes::one
let a = one
// --- file: acme/zap.toml
// --- file: acme/src/sizes.zap
let one = 1

// --- case: transitive
// A dependency has dependencies of its own; the project does not see them unless it names them too.
// --- file: board/zap.toml
[dependencies]
outer = { path = "../outer" }
// --- file: board/src/main.zap
use outer::a::x
use inner::b::y //~ error name.unresolved
let p = x
// --- file: outer/zap.toml
[dependencies]
inner = { path = "../libs/inner" }
// --- file: outer/src/a.zap
use inner::b::y
let x = y
// --- file: libs/inner/zap.toml
// --- file: libs/inner/src/b.zap
let y = 1

// --- case: one_project_two_ways
// Two dependencies on one directory are one project: its file is read once, so its error is found once.
// --- file: board/zap.toml
[dependencies]
left = { path = "../left" }
right = { path = "../left/../right" }
// --- file: board/src/main.zap
use left::a::x
use right::a::y
let p = x
let q = y
// --- file: left/zap.toml
[dependencies]
base = { path = "../base" }
// --- file: left/src/a.zap
use base::b::z
let x = z
// --- file: right/zap.toml
[dependencies]
ground = { path = "../right/../base" }
// --- file: right/src/a.zap
use ground::b::z
let y = z
// --- file: base/zap.toml
// --- file: base/src/b.zap
let z = missing //~ error name.unresolved

// --- case: undeclared
// A project next to this one is nothing to it until it is declared.
// --- file: board/zap.toml
// --- file: board/src/main.zap
use shared::sizes::half //~ error name.unresolved "nor a dependency"
// --- file: shared/zap.toml
// --- file: shared/src/sizes.zap
let half = 0.5

// --- case: no_module
// --- file: board/zap.toml
[dependencies]
shared = { path = "../shared" }
// --- file: board/src/main.zap
use shared::nothing::half //~ error name.unresolved "not found"
use shared::half //~ error name.unresolved "name one of its modules"
// --- file: shared/zap.toml

// --- case: nested
// A folder with a `zap.toml` is a project of its own, reported once however many files it has; what is below it is
// not looked at. Its files are not modules here.
// --- file: board/zap.toml
# //~ warning project.nested "`src/psu`"
// --- file: board/src/main.zap
use project::psu::buck::width //~ error name.unresolved "a project of its own"
use project::plain::one
let a = one
// --- file: board/src/plain.zap
let one = 1
// --- file: board/src/psu/zap.toml
// --- file: board/src/psu/buck.zap
let width = 2
// --- file: board/src/psu/boost.zap
let width = broken
// --- file: board/src/psu/deeper/zap.toml

// --- case: vendored
// A folder that is a project of its own may be a dependency; then there is nothing to report.
// --- file: board/zap.toml
[dependencies]
psu = { path = "vendor/psu" }
// --- file: board/src/main.zap
use psu::buck::width
let a = width
// --- file: board/vendor/psu/zap.toml
// --- file: board/vendor/psu/src/buck.zap
let width = 2

// --- case: not_there
// A dependency without a project is one finding, at its line in the manifest; a `use` of it adds none.
// --- file: board/zap.toml
[dependencies]
gone = { path = "../gone" } # //~ error project.dependency "no directory"
plain = { path = "../plain" } # //~ error project.dependency "not a project"
radio = { git = "https://example.org/radio.git", tag = "v1.4" } # //~ error deps.unlocked "not in the lock"
// --- file: board/src/main.zap
use gone::a::x
use plain::a::y
use radio::a::z
// --- file: plain/src/a.zap
let y = 1

// --- case: not_there_below
// The manifest of a dependency is checked like the project's own.
// --- file: board/zap.toml
[dependencies]
shared = { path = "../shared" }
// --- file: board/src/main.zap
use shared::a::x
let p = x
// --- file: shared/zap.toml
[dependencies]
gone = { path = "../gone" } # //~ error project.dependency
// --- file: shared/src/a.zap
let x = 1

// --- case: cycle
// --- file: board/zap.toml
[dependencies]
shared = { path = "../shared" }
// --- file: board/src/main.zap
use shared::a::x
let p = x
// --- file: shared/zap.toml
[dependencies]
board = { path = "../board" } # //~ error project.dependency_cycle
// --- file: shared/src/a.zap
use board::main::p
let x = 1

// --- case: bad_entry
// --- file: board/zap.toml
[dependencies]
std = { path = "../std" } # //~ warning project.manifest "cannot name a dependency"
both = { path = "../a", git = "https://example.org/a.git" } # //~ warning project.manifest "not both"
word = "../word" # //~ warning project.manifest "needs a `path`"
// --- file: board/src/main.zap
let a = 1

// --- case: unknown_key
// What nothing reads is a mistake and not a wish without effect.
// --- file: board/zap.toml
colour = "red" # //~ error project.unknown_key "unknown key `colour` in `zap.toml`"
[package]
name = "board"
nam = "board" # //~ error project.unknown_key "unknown key `nam` in `[package]`"
// --- file: board/src/main.zap
let a = 1
// --- case: locked_not_here
// A build never fetches: a locked package that is neither in `vendor/` nor in the cache is a finding.
// --- file: board/zap.toml
[dependencies]
radio = { git = "https://example.org/radio", tag = "v1" } # //~ error deps.missing "radio"
// --- file: board/zap.lock/packages.toml
version = 1
[packages]
"https://example.org/radio" = { name = "radio", commit = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", requests = ["tag v1"], sha256 = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc" }
// --- file: board/src/main.zap
let a = 1

// --- case: locked_other_files
// Files without the locked hash are not read: the error in this copy is not reported, its hash is.
// --- file: board/zap.toml
[dependencies]
radio = { git = "https://example.org/radio", tag = "v1" } # //~ error deps.checksum "radio"
// --- file: board/zap.lock/packages.toml
version = 1
[packages]
"https://example.org/radio" = { name = "radio", commit = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", requests = ["tag v1"], sha256 = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc" }
// --- file: board/src/main.zap
use radio::a::x
let a = 1
// --- file: board/vendor/radio@cccccccccccc/zap.toml
// --- file: board/vendor/radio@cccccccccccc/src/a.zap
let x = broken

// --- case: locked_conflict
// One repository is one package. The hash is that of the two files in `vendor/`, so the first to ask gets it.
// --- file: board/zap.toml
[dependencies]
lib = { git = "https://example.org/lib", tag = "v1" }
shared = { path = "../shared" }
// --- file: board/zap.lock/packages.toml
version = 1
[packages]
"https://example.org/lib" = { name = "lib", commit = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", requests = ["tag v1"], sha256 = "0906d10dce44b79580435bda9988007235fcc4012dd1be1f25cf8de25391398a" }
// --- file: board/vendor/lib@0906d10dce44/zap.toml
// --- file: board/vendor/lib@0906d10dce44/src/a.zap
let x = 1
// --- file: board/src/main.zap
use lib::a::x
let a = x
// --- file: shared/zap.toml
[dependencies]
lib = { git = "https://example.org/lib.git", tag = "v2" } # //~ error deps.conflict "tag v1"

// --- case: locked_changed
// A project on disk is read as it is, also when it was locked as another.
// --- file: board/zap.toml
[dependencies]
shared = { path = "../shared" } # //~ warning deps.changed "shared"
// --- file: board/zap.lock/packages.toml
version = 1
[packages]
"../shared" = { name = "shared", sha256 = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc" }
// --- file: board/src/main.zap
use shared::a::x
let a = x
// --- file: shared/zap.toml
// --- file: shared/src/a.zap
let x = 1

// --- case: lock_unreadable
// --- file: board/zap.toml
# //~ error deps.lock "packages.toml"
// --- file: board/zap.lock/packages.toml
version = 99
// --- file: board/src/main.zap
let a = 1

// --- case: lock_other_std
// --- file: board/zap.toml
# //~ info deps.std "0.0.1"
// --- file: board/zap.lock/packages.toml
version = 1
std = { version = "0.0.1", sha256 = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc" }
// --- file: board/src/main.zap
let a = 1
