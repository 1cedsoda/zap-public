//! `zap.toml`: the package, where std comes from, the lint levels and the spelling policy.
//!
//! ```toml
//! default_context = "Proto" # the context a plain `zap build` uses; a key of its own, so above every table
//!
//! [package]
//! name = "divider"
//! main = "src/main.zap"   # the root file, relative to the project directory
//! kind = "library"        # what it brings to the projects that depend on it, one or a list
//! version = "0.1.0"       # for people; nothing reads it
//!
//! [dependencies]
//! shared = { path = "../shared-blocks" }   # `use shared::psu::Buck` reads `src/psu.zap` there
//! radio = { git = "https://example.org/radio", tag = "v1.4" }   # or `rev = "4f2c9e1"`: one commit, no ranges
//!
//! [std]
//! path = "../std"         # a directory of std files instead of the embedded ones
//!
//! [style]
//! spelling = "ascii"      # "keep" | "ascii" | "unicode"
//!
//! [lints]
//! unused_let = "deny"     # a lint name, a group (`style`), or `all`
//! "assert.undecided" = { level = "allow", reason = "selection decides" }   # an elaboration warning
//! "drc.unrouted" = "deny"  # a design rule finding of `zap drc` (any `drc.*` or `assembly.*` code)
//!
//! [editor]
//! open = "code"           # what a click on a file opens: "preview" | "code", or a table with a renderer per
//!                         # kind of file: `[editor.open] zap = "schematic", toml = "code"` (`zap_base::files`)
//! [editor.grid]             # what the editor's canvases start with; a window may choose otherwise
//! schematic = { step = "2.54mm", snap = "1.27mm" }
//! board = { step = "0.1mm", snap = "0.1mm", style = "lines", unit = "mil", visible = true }
//!
//! [limits]                  # what the build may use; part of its inputs
//! steps = 1_000_000         # of the design, and of each check over it (spec 8.7)
//! wasm_fuel = 1_000_000_000 # of one call of a WebAssembly module: units of work, about one per instruction
//! wasm_memory = 268_435_456 # bytes
//!
//! [trust]                   # the WebAssembly modules that may run: the file, and the SHA-256 that people accepted
//! "src/lib/antenna.wasm" = "9f2c.."
//!
//! [supply]
//! commit = ["mouser"]       # sources whose data may be in the repository although their terms restrict it
//!
//! [i18n]
//! source = "de"             # the language the texts of the project are written in
//! ```
//!
//! Parsed with the `toml` crate, so every TOML form (escapes, literal strings, dotted keys, inline tables)
//! means what TOML says. A syntax error and an unknown key or table are errors; a known key with a wrong value and an
//! unknown lint are warnings. Each is at the offending text and changes nothing.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::code::CodeLimits;
use crate::lint::registry::LEVELED;
use crate::lint::{Group, Level, LintConfig, parse_spelling};
use crate::query::eval::Steps;
use toml::Spanned;
use toml::de::{DeTable, DeValue};
use zap_base::diag::{Code, Diagnostic, FileId, Span};
use zap_base::files::{FileKind, Preference, Preferences};
use zap_base::grid::{GridChoice, GridStyle, LengthUnit, SHEET_RASTER, ViewGrids, parse_step};
use zap_base::world::{ContentHash, GitRequest, GitUrl, VPath, World};
use zap_syntax::spelling::Spelling;

#[cfg(test)]
mod tests;

/// The root file of a project whose manifest names none.
pub const DEFAULT_MAIN: &str = "src/main.zap";

/// `zap.toml` is not valid TOML (error); nothing after the error is read reliably.
pub const MANIFEST_SYNTAX: Code = Code("project.manifest_syntax");
/// A key with a value that is not understood (warning).
pub const MANIFEST_PROBLEM: Code = Code("project.manifest");
/// A key or a table that nothing reads.
pub const UNKNOWN_KEY: Code = Code("project.unknown_key");

/// The level of one elaboration finding in `[lints]`. An `allow` always has a reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLevel {
    pub level: Level,
    pub reason: Option<String>,
    /// The key in `zap.toml`, where `allow.unused` points.
    pub span: Span,
}

/// Where a dependency comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DependencySource {
    /// A project on disk, relative to the directory of the manifest.
    Path(String),
    /// A Git repository at one commit.
    Git { url: GitUrl, request: GitRequest },
}

impl DependencySource {
    /// The path or URL as written.
    pub fn shown(&self) -> &str {
        match self {
            DependencySource::Path(text) => text,
            DependencySource::Git { url, .. } => url.as_str(),
        }
    }
}

/// An entry of `[dependencies]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    pub source: DependencySource,
    /// The value, where a problem with the dependency is reported.
    pub span: Span,
}

/// What a package brings to the projects that depend on it (docs/19, "Dependency management"); one may be several.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PackageKind {
    /// Modules, footprints, symbols, checks and contexts in Zap.
    Library,
    /// Compiled code modules with their signatures.
    Wasm,
    /// `translations` modules, which apply without a `use`.
    Translations,
    /// Part data and snapshots of offers.
    Parts,
}

impl PackageKind {
    pub const ALL: [PackageKind; 4] = [
        PackageKind::Library,
        PackageKind::Wasm,
        PackageKind::Translations,
        PackageKind::Parts,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PackageKind::Library => "library",
            PackageKind::Wasm => "wasm",
            PackageKind::Translations => "translations",
            PackageKind::Parts => "parts",
        }
    }
}
/// The typed manifest. Problems in `[style]` and `[lints]` carry `zap_lang::lint`'s `lint.config` code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    /// `[package] name`.
    pub name: Option<String>,
    /// `[package] kind`: what the package is for; empty for one that says nothing.
    pub kinds: Vec<PackageKind>,
    /// `[package] main`: the root file, relative to the project directory (a valid project path).
    pub main: Option<String>,
    /// `[std] path`: a directory of std files (`units.zap`, ..), relative to the project directory.
    pub std_path: Option<String>,
    /// `[dependencies]` by the name `use` writes: the key with `_` for `-`.
    pub dependencies: BTreeMap<String, Dependency>,
    /// `[lints]` levels and `[style] spelling` (the scope is the analysis's to set).
    pub lints: LintConfig,
    /// `[lints]` levels of elaboration findings (`"assert.undecided" = { level = "allow", reason = ".." }`), by
    /// code; only codes of [`LEVELED`].
    pub codes: BTreeMap<String, CodeLevel>,
    /// `[lints]` levels of design rule findings (`"drc.unrouted" = "deny"`), by code; any `drc.*` or `assembly.*` key, the
    /// front end that runs the check knows which exist.
    pub drc: BTreeMap<String, CodeLevel>,
    /// `default_context`: the context a build without another choice uses, and the span of its value.
    pub default_context: Option<(String, Span)>,
    /// `[editor] open`.
    pub open: Preferences,
    /// `[editor.grid]`: grid and snap steps of the editor's views.
    pub grids: ViewGrids,
    /// `[limits] wasm_fuel` and `wasm_memory`, clamped by the toolchain.
    pub limits: CodeLimits,
    /// `[limits] steps`, clamped by the toolchain.
    pub steps: Steps,
    /// `[trust]`: the checksums of WebAssembly modules that may run, by the file they are in.
    pub trust: BTreeMap<String, ContentHash>,
    /// `[approvers]`: who has to approve a release, by role; the public SSH keys (`ssh-ed25519 AAAA..`) that may sign for it.
    pub approvers: BTreeMap<String, Vec<String>>,
    /// `[supply] commit`: the sources of offers whose snapshots may be committed although their terms restrict it.
    pub supply_commit: Vec<String>,
    /// `[i18n] source`: the language the texts of the project are written in.
    pub source_language: Option<String>,
}

impl Manifest {
    /// Reads the manifest text of the file `file`; the problems are diagnostics in that file.
    pub fn parse(file: FileId, text: &str) -> (Manifest, Vec<Diagnostic>) {
        let mut reader = Reader {
            file,
            manifest: Manifest::default(),
            problems: Vec::new(),
        };
        let (document, errors) = DeTable::parse_recoverable(text);
        for error in &errors {
            let span = error.span().unwrap_or(0..0);
            reader.problems.push(Diagnostic::error(
                MANIFEST_SYNTAX,
                reader.span(span),
                format!("`zap.toml` is not valid TOML: {}", error.message()),
            ));
        }
        reader.document(document.get_ref());
        zap_base::diag::sort(&mut reader.problems);
        (reader.manifest, reader.problems)
    }

    /// The manifest of `world` (`zap.toml` at the project root); the default without one. A manifest that
    /// cannot be read as text is an error diagnostic.
    pub fn of(world: &dyn World) -> (Manifest, Vec<Diagnostic>) {
        let Some(id) = world.manifest() else {
            return (Manifest::default(), Vec::new());
        };
        match world.source(id) {
            Ok(source) => Manifest::parse(id, source.text()),
            Err(error) => (
                Manifest::default(),
                vec![Diagnostic::error(
                    MANIFEST_SYNTAX,
                    Span::new(id, 0, 0),
                    format!("`zap.toml` cannot be read: {error}"),
                )],
            ),
        }
    }

    /// The root file relative to the project directory.
    pub fn main(&self) -> &str {
        self.main.as_deref().unwrap_or(DEFAULT_MAIN)
    }

    /// `[style] spelling`.
    pub fn spelling(&self) -> Spelling {
        self.lints.spelling
    }

    /// `[package] name`, else `fallback` (the directory name).
    pub fn name_or<'a>(&'a self, fallback: &'a str) -> &'a str {
        self.name.as_deref().unwrap_or(fallback)
    }
}

type Item<'i> = (&'i Spanned<std::borrow::Cow<'i, str>>, &'i Spanned<DeValue<'i>>);

struct Reader {
    file: FileId,
    manifest: Manifest,
    problems: Vec<Diagnostic>,
}

impl Reader {
    fn span(&self, range: Range<usize>) -> Span {
        let to_u32 = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Span::new(self.file, to_u32(range.start), to_u32(range.end))
    }

    fn warn(&mut self, code: Code, range: Range<usize>, message: String) -> &mut Diagnostic {
        let span = self.span(range);
        self.problems.push(Diagnostic::warning(code, span, message));
        let last = self.problems.len() - 1;
        &mut self.problems[last]
    }

    /// Reports a key that nothing reads; `table` is empty for one outside of every table.
    fn unknown(&mut self, key: &Spanned<std::borrow::Cow<'_, str>>, table: &str, known: &str) {
        let place = match table {
            "" => "`zap.toml`".to_owned(),
            _ => format!("`[{table}]`"),
        };
        let message = format!("unknown key `{}` in {place}", key.get_ref());
        let span = self.span(key.span());
        self.problems
            .push(Diagnostic::error(UNKNOWN_KEY, span, message).with_hint(format!("known: {known}")));
    }

    fn document(&mut self, root: &DeTable<'_>) {
        for (key, value) in root.iter() {
            let name = key.get_ref().as_ref();
            if name == "default_context" {
                match value.get_ref() {
                    DeValue::String(context) => {
                        let span = self.span(value.span());
                        self.manifest.default_context = Some((context.as_ref().to_owned(), span));
                    }
                    _ => {
                        let message = "`default_context` must be a string: the name of a context".to_owned();
                        self.warn(MANIFEST_PROBLEM, value.span(), message);
                    }
                }
                continue;
            }
            const TABLES: [&str; 11] = [
                "package",
                "dependencies",
                "std",
                "style",
                "lints",
                "editor",
                "limits",
                "trust",
                "approvers",
                "supply",
                "i18n",
            ];
            if !TABLES.contains(&name) {
                self.unknown(key, "", &format!("default_context, {}", TABLES.join(", ")));
                continue;
            }
            let DeValue::Table(table) = value.get_ref() else {
                let code = if matches!(name, "style" | "lints") {
                    crate::lint::CONFIG
                } else {
                    MANIFEST_PROBLEM
                };
                self.warn(
                    code,
                    value.span(),
                    format!("`{name}` must be a table: `[{name}]`"),
                );
                continue;
            };
            for item in table.iter() {
                match name {
                    "package" => self.package(item),
                    "dependencies" => self.dependency(item),
                    "std" => self.std(item),
                    "i18n" => self.i18n(item),
                    "style" => self.style(item),
                    "editor" => self.editor(item),
                    "limits" => self.limit(item),
                    "trust" => self.trust(item),
                    "approvers" => self.approver(item),
                    "supply" => self.supply(item),
                    _ => self.lint(item),
                }
            }
        }
    }

    /// The string value of `item`, or a warning with `code` and `None`.
    fn string(&mut self, code: Code, table: &str, (key, value): Item<'_>) -> Option<String> {
        match value.get_ref() {
            DeValue::String(text) => Some(text.as_ref().to_owned()),
            _ => {
                let key = key.get_ref().as_ref();
                self.warn(
                    code,
                    value.span(),
                    format!("the value of `{key}` in `[{table}]` must be a string"),
                );
                None
            }
        }
    }

    fn package(&mut self, item: Item<'_>) {
        match item.0.get_ref().as_ref() {
            "name" => {
                if let Some(name) = self.string(MANIFEST_PROBLEM, "package", item) {
                    self.manifest.name = Some(name);
                }
            }
            "default_context" => {
                let span = self.span(item.0.span());
                let message = "unknown key `default_context` in `[package]`";
                self.problems.push(
                    Diagnostic::error(UNKNOWN_KEY, span, message)
                        .with_hint("write it above the first table of `zap.toml`"),
                );
            }
            "kind" => self.kinds(item.1),
            "main" => {
                let Some(main) = self.string(MANIFEST_PROBLEM, "package", item) else {
                    return;
                };
                if VPath::new(&main).is_ok() {
                    self.manifest.main = Some(main);
                } else {
                    self.warn(
                        MANIFEST_PROBLEM,
                        item.1.span(),
                        format!("`{main}` is not a path inside the project"),
                    )
                    .hints
                    .push("a relative path with `/` separators, such as `src/main.zap`".to_owned());
                }
            }
            "version" => {
                self.string(MANIFEST_PROBLEM, "package", item);
            }
            _ => self.unknown(item.0, "package", "name, main, kind, version"),
        }
    }

    /// `[package] kind`: one or a list.
    fn kinds(&mut self, value: &Spanned<DeValue<'_>>) {
        let one = std::slice::from_ref(value);
        let items: Vec<&Spanned<DeValue<'_>>> = match value.get_ref() {
            DeValue::Array(items) => items.iter().collect(),
            _ => one.iter().collect(),
        };
        for item in items {
            let kind = match item.get_ref() {
                DeValue::String(text) => PackageKind::ALL.into_iter().find(|k| k.name() == text.as_ref()),
                _ => None,
            };
            match kind {
                Some(kind) if self.manifest.kinds.contains(&kind) => {}
                Some(kind) => self.manifest.kinds.push(kind),
                None => {
                    let known = PackageKind::ALL.map(PackageKind::name).join(", ");
                    self.warn(
                        MANIFEST_PROBLEM,
                        item.span(),
                        "this is no kind of package".to_owned(),
                    )
                    .hints
                    .push(format!("one or several of {known}"));
                }
            }
        }
    }

    /// The repository and the one commit of a Git dependency; what is wrong is reported and gives `None`.
    fn git(
        &mut self,
        written: &str,
        at: Range<usize>,
        (git, rev, tag): (&str, Option<String>, Option<String>),
    ) -> Option<DependencySource> {
        let url = match GitUrl::parse(git) {
            Ok(url) => url,
            Err(why) => {
                self.warn(
                    MANIFEST_PROBLEM,
                    at,
                    format!("`{written}` cannot be fetched: {why}"),
                );
                return None;
            }
        };
        let (request, hint) = match (rev, tag) {
            (Some(rev), None) => (
                GitRequest::rev(&rev),
                "`rev` is seven or more digits of a commit; a name such as `v1.4` is a `tag`",
            ),
            (None, Some(tag)) => (GitRequest::tag(&tag), "`tag` is the name of a tag"),
            _ => (
                None,
                "add either `rev = \"4f2c9e1\"` or `tag = \"v1.4\"`: every dependency is pinned to one commit",
            ),
        };
        match request {
            Some(request) => Some(DependencySource::Git { url, request }),
            None => {
                self.warn(
                    MANIFEST_PROBLEM,
                    at,
                    format!("`{written}` does not say which commit it is"),
                )
                .hints
                .push(hint.to_owned());
                None
            }
        }
    }

    fn dependency(&mut self, (key, value): Item<'_>) {
        let written = key.get_ref().as_ref();
        let name = written.replace('-', "_");
        let mut chars = name.chars();
        let is_name = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !is_name || matches!(name.as_str(), "std" | "project") {
            self.warn(
                MANIFEST_PROBLEM,
                key.span(),
                format!("`{written}` cannot name a dependency"),
            )
            .hints
            .push(
                "a name `use` can write, other than `std` and `project`; `-` is written `_` there".to_owned(),
            );
            return;
        }
        if self.manifest.dependencies.contains_key(&name) {
            self.warn(
                MANIFEST_PROBLEM,
                key.span(),
                format!("two dependencies are `{name}` in a `use`"),
            );
            return;
        }
        let mut path = None;
        let mut git = None;
        let (mut rev, mut tag) = (None, None);
        if let DeValue::Table(table) = value.get_ref() {
            for item in table.iter() {
                match item.0.get_ref().as_ref() {
                    "path" => path = self.string(MANIFEST_PROBLEM, "dependencies", item),
                    "git" => git = self.string(MANIFEST_PROBLEM, "dependencies", item),
                    "rev" => rev = self.string(MANIFEST_PROBLEM, "dependencies", item),
                    "tag" => tag = self.string(MANIFEST_PROBLEM, "dependencies", item),
                    _ => {
                        self.unknown(item.0, &format!("dependencies.{written}"), "path, git, rev, tag");
                    }
                }
            }
        }
        let source = match (path, git) {
            (Some(path), None) => DependencySource::Path(path),
            (None, Some(git)) => match self.git(written, value.span(), (&git, rev, tag)) {
                Some(source) => source,
                None => return,
            },
            _ => {
                self.warn(
                    MANIFEST_PROBLEM,
                    value.span(),
                    format!("the dependency `{written}` needs a `path` or a `git`, not both"),
                )
                .hints
                .push(format!("`{written} = {{ path = \"../{written}\" }}`"));
                return;
            }
        };
        let span = self.span(value.span());
        self.manifest
            .dependencies
            .insert(name, Dependency { source, span });
    }

    fn limit(&mut self, (key, value): Item<'_>) {
        let limits = self.manifest.limits;
        let name = key.get_ref().as_ref();
        let most = match name {
            "steps" => Steps::MAX,
            "wasm_fuel" => CodeLimits::MAX_FUEL,
            "wasm_memory" => CodeLimits::MAX_MEMORY,
            _ => {
                self.unknown(key, "limits", "steps, wasm_fuel, wasm_memory");
                return;
            }
        };
        let number = match value.get_ref() {
            DeValue::Integer(n) => u64::from_str_radix(&n.as_str().replace('_', ""), n.radix()).ok(),
            _ => None,
        };
        let Some(number) = number.filter(|n| *n > 0) else {
            self.warn(
                MANIFEST_PROBLEM,
                value.span(),
                format!("`{name}` must be a whole number above zero"),
            );
            return;
        };
        if number > most {
            self.warn(
                MANIFEST_PROBLEM,
                value.span(),
                format!("`{name}` is at most {most}; that is what counts"),
            );
        }
        match name {
            "steps" => self.manifest.steps = Steps::new(Some(number)),
            "wasm_fuel" => self.manifest.limits = CodeLimits::new(Some(number), Some(limits.memory())),
            _ => self.manifest.limits = CodeLimits::new(Some(limits.fuel()), Some(number)),
        }
    }

    fn trust(&mut self, (key, value): Item<'_>) {
        let hash = match value.get_ref() {
            DeValue::String(text) => ContentHash::parse_hex(text).ok(),
            _ => None,
        };
        match hash {
            Some(hash) => {
                self.manifest.trust.insert(key.get_ref().to_string(), hash);
            }
            None => {
                self.warn(
                    MANIFEST_PROBLEM,
                    value.span(),
                    format!(
                        "the trust in `{}` must be the SHA-256 of the file, 64 hexadecimal digits",
                        key.get_ref()
                    ),
                );
            }
        }
    }

    fn approver(&mut self, (key, value): Item<'_>) {
        let all = match value.get_ref() {
            DeValue::String(_) => vec![value],
            DeValue::Array(items) => items.iter().collect(),
            _ => Vec::new(),
        };
        // The kind of the key and the key; what follows is a comment.
        let public = |item: &Spanned<DeValue<'_>>| {
            let DeValue::String(text) = item.get_ref() else {
                return None;
            };
            let mut words = text.split_whitespace();
            let (kind, key) = (words.next()?, words.next()?);
            let is_key = ["ssh-", "ecdsa-", "sk-"].iter().any(|k| kind.starts_with(k));
            is_key.then(|| format!("{kind} {key}"))
        };
        let keys: Vec<String> = all.iter().filter_map(|item| public(item)).collect();
        if keys.is_empty() || keys.len() < all.len() {
            let message = format!(
                "`{}` in `[approvers]` must be a list of public SSH keys, such as `ssh-ed25519 AAAA.. anna`",
                key.get_ref()
            );
            self.warn(MANIFEST_PROBLEM, value.span(), message);
        }
        // Also without a valid key: the role is asked for, and nobody can sign for it.
        self.manifest.approvers.insert(key.get_ref().to_string(), keys);
    }

    fn supply(&mut self, (key, value): Item<'_>) {
        if key.get_ref().as_ref() != "commit" {
            self.unknown(key, "supply", "commit");
            return;
        }
        let name = |item: &Spanned<DeValue<'_>>| match item.get_ref() {
            DeValue::String(name) => Some(name.as_ref().to_owned()),
            _ => None,
        };
        let names: Option<Vec<String>> = match value.get_ref() {
            DeValue::Array(items) => items.iter().map(name).collect(),
            _ => None,
        };
        match names {
            Some(names) => self.manifest.supply_commit = names,
            None => {
                let message = "`commit` in `[supply]` must be a list of sources, such as `[\"mouser\"]`";
                self.warn(MANIFEST_PROBLEM, value.span(), message.to_owned());
            }
        }
    }

    fn std(&mut self, item: Item<'_>) {
        let key = item.0.get_ref().as_ref();
        if key != "path" {
            self.unknown(item.0, "std", "path");
            return;
        }
        if let Some(path) = self.string(MANIFEST_PROBLEM, "std", item) {
            self.manifest.std_path = Some(path);
        }
    }

    fn i18n(&mut self, item: Item<'_>) {
        let key = item.0.get_ref().as_ref();
        if key != "source" {
            self.unknown(item.0, "i18n", "source");
            return;
        }
        let span = item.1.span();
        if let Some(language) = self.string(MANIFEST_PROBLEM, "i18n", item) {
            if language.len() == 2 && language.bytes().all(|b| b.is_ascii_lowercase()) {
                self.manifest.source_language = Some(language);
            } else {
                let message = format!("`{language}` is no language: write its two letters, as in `zh`");
                self.warn(MANIFEST_PROBLEM, span, message);
            }
        }
    }

    fn editor(&mut self, item: Item<'_>) {
        match item.0.get_ref().as_ref() {
            "open" => self.open(item.1),
            "grid" => self.grids(item.1),
            _ => self.unknown(item.0, "editor", "open, grid"),
        }
    }

    /// `[editor] open`: one preference for every file, or a table by kind of file.
    fn open(&mut self, value: &Spanned<DeValue<'_>>) {
        if let DeValue::Table(kinds) = value.get_ref() {
            for (kind, value) in kinds.iter() {
                self.open_kind(kind, value);
            }
            return;
        }
        let general = match value.get_ref() {
            DeValue::String(text) => {
                Preference::parse(text).filter(|p| !matches!(p, Preference::Renderer(_)))
            }
            _ => None,
        };
        match general {
            Some(preference) => self.manifest.open.all = Some(preference),
            None => self
                .warn(
                    MANIFEST_PROBLEM,
                    value.span(),
                    "`open` must be `\"preview\"`, `\"code\"` or a table by kind of file".to_owned(),
                )
                .hints
                .push("`[editor.open]` with `zap = \"schematic\"`, `toml = \"code\"`".to_owned()),
        }
    }

    /// An entry of `[editor.open]`: a kind of file and the renderer it opens in.
    fn open_kind(&mut self, key: &Spanned<std::borrow::Cow<'_, str>>, value: &Spanned<DeValue<'_>>) {
        let name = key.get_ref().as_ref();
        let kind = FileKind::ALL.into_iter().find(|k| k.key() == Some(name));
        if kind.is_none() && name != "default" {
            let known: Vec<&str> = FileKind::ALL.iter().filter_map(|k| k.key()).collect();
            self.warn(
                MANIFEST_PROBLEM,
                key.span(),
                format!("unknown kind of file `{name}`"),
            )
            .hints
            .push(format!("known: default, {}", known.join(", ")));
            return;
        }
        let preference = match value.get_ref() {
            DeValue::String(text) => Preference::parse(text),
            _ => None,
        };
        let fits = |p: &Preference| match (p, kind) {
            (Preference::Renderer(r), Some(kind)) => kind.renderers(true).contains(r),
            (Preference::Renderer(_), None) => false,
            _ => true,
        };
        let Some(preference) = preference.filter(fits) else {
            let mut known = vec!["preview"];
            match kind {
                Some(kind) => known.extend(kind.renderers(true).iter().map(|r| r.name())),
                None => known.push("code"),
            }
            self.warn(
                MANIFEST_PROBLEM,
                value.span(),
                format!("`{name}` files cannot open like this"),
            )
            .hints
            .push(format!("one of {}", known.join(", ")));
            return;
        };
        if kind.is_some() {
            self.manifest.open.kinds.insert(name.to_owned(), preference);
        } else {
            self.manifest.open.all = Some(preference);
        }
    }

    /// `[editor.grid]`: the grid of each kind of view.
    fn grids(&mut self, value: &Spanned<DeValue<'_>>) {
        let DeValue::Table(table) = value.get_ref() else {
            self.warn(
                MANIFEST_PROBLEM,
                value.span(),
                "`grid` in `[editor]` must be a table: `[editor.grid]`".to_owned(),
            );
            return;
        };
        for (view, choice) in table.iter() {
            let name = view.get_ref().as_ref();
            if !matches!(name, "schematic" | "board") {
                self.unknown(view, "editor.grid", "schematic, board");
                continue;
            }
            let DeValue::Table(choice) = choice.get_ref() else {
                self.warn(
                    MANIFEST_PROBLEM,
                    choice.span(),
                    format!("`{name}` in `[editor.grid]` must be a table"),
                )
                .hints
                .push(format!("`{name} = {{ step = \"2.54mm\", snap = \"1.27mm\" }}`"));
                continue;
            };
            let mut read = GridChoice::default();
            for item in choice.iter() {
                self.grid(&mut read, item, name == "schematic");
            }
            match name {
                "schematic" => self.manifest.grids.schematic = read,
                _ => self.manifest.grids.board = read,
            }
        }
    }

    /// One key of a view in `[editor.grid]`.
    fn grid(&mut self, choice: &mut GridChoice, item: Item<'_>, sheet: bool) {
        const TABLE: &str = "editor.grid";
        let (key, value) = item;
        let name = key.get_ref().as_ref();
        if name == "visible" {
            match value.get_ref() {
                DeValue::Boolean(visible) => choice.visible = Some(*visible),
                _ => {
                    self.warn(
                        MANIFEST_PROBLEM,
                        value.span(),
                        format!("the value of `visible` in `[{TABLE}]` must be `true` or `false`"),
                    );
                }
            }
            return;
        }
        if !matches!(name, "step" | "snap" | "style" | "unit") {
            self.unknown(key, TABLE, "step, snap, style, unit, visible");
            return;
        }
        let Some(text) = self.string(MANIFEST_PROBLEM, TABLE, item) else {
            return;
        };
        let hint = match name {
            "style" => {
                choice.style = GridStyle::from_name(&text);
                choice.style.is_none().then_some("one of `dots`, `lines`")
            }
            "unit" => {
                choice.unit = LengthUnit::from_name(&text);
                choice.unit.is_none().then_some("one of `mm`, `mil`, `inch`")
            }
            _ => match parse_step(&text) {
                None => Some("a length such as `0.1mm` or `50mil`, at most 1000mm"),
                Some(step) if sheet && name == "snap" && step.0 % SHEET_RASTER.0 != 0 => {
                    Some("symbols lie on a raster of 1.27mm: a multiple of it")
                }
                Some(step) => {
                    *(if name == "step" {
                        &mut choice.step
                    } else {
                        &mut choice.snap
                    }) = Some(step);
                    None
                }
            },
        };
        if let Some(hint) = hint {
            self.warn(
                MANIFEST_PROBLEM,
                value.span(),
                format!("`{text}` is no `{name}` for `[{TABLE}]`"),
            )
            .hints
            .push(hint.to_owned());
        }
    }

    fn style(&mut self, item: Item<'_>) {
        let key = item.0.get_ref().as_ref();
        if key != "spelling" {
            self.unknown(item.0, "style", "spelling");
            return;
        }
        let Some(value) = self.string(crate::lint::CONFIG, "style", item) else {
            return;
        };
        match parse_spelling(&value) {
            Some(spelling) => self.manifest.lints.spelling = spelling,
            None => self
                .warn(
                    crate::lint::CONFIG,
                    item.1.span(),
                    format!("unknown spelling `{value}`"),
                )
                .hints
                .push("one of `keep`, `ascii`, `unicode`".to_owned()),
        }
    }

    fn lint(&mut self, item: Item<'_>) {
        let key = item.0.get_ref().as_ref().to_owned();
        if self.code_lint(&key, item) {
            return;
        }
        let Some(value) = self.string(crate::lint::CONFIG, "lints", item) else {
            return;
        };
        let Some(level) = Level::parse(&value) else {
            self.warn(
                crate::lint::CONFIG,
                item.1.span(),
                format!("unknown lint level `{value}`"),
            )
            .hints
            .push("one of `allow`, `warn`, `deny`".to_owned());
            return;
        };
        if !self.manifest.lints.set(&key, level) {
            self.warn(
                crate::lint::CONFIG,
                item.0.span(),
                format!("unknown lint or group `{key}`"),
            )
            .hints
            .push(known_lints());
        }
    }

    /// `[lints]` for elaboration findings: `"assert.undecided" = "deny"` or
    /// `"assert.undecided" = { level = "allow", reason = ".." }`, also with the key unquoted (TOML reads
    /// `assert.undecided = ..` as the table `assert` with the key `undecided`). False when `key` is neither a
    /// leveled code nor the area of one.
    fn code_lint(&mut self, key: &str, (k, v): Item<'_>) -> bool {
        if is_board_rule(key) {
            self.code_level(key, k.span(), v);
            return true;
        }
        if let Some(code) = leveled(key) {
            self.code_level(code, k.span(), v);
            return true;
        }
        let is_area = LEVELED
            .iter()
            .any(|c| c.as_str().split_once('.').is_some_and(|(area, _)| area == key));
        let DeValue::Table(table) = v.get_ref() else {
            return false;
        };
        let of_the_board = BOARD_RULES.contains(&key);
        if !is_area && !of_the_board {
            return false;
        }
        for (sub, value) in table.iter() {
            let full = format!("{key}.{}", sub.get_ref());
            if of_the_board {
                self.code_level(&full, sub.span(), value);
                continue;
            }
            match leveled(&full) {
                Some(code) => self.code_level(code, sub.span(), value),
                None => self
                    .warn(
                        crate::lint::CONFIG,
                        sub.span(),
                        format!("unknown lint or group `{full}`"),
                    )
                    .hints
                    .push(known_lints()),
            }
        }
        true
    }

    fn code_level(&mut self, code: &str, key: Range<usize>, value: &Spanned<DeValue<'_>>) {
        let (level, reason) = match value.get_ref() {
            DeValue::String(text) => (text.as_ref().to_owned(), None),
            DeValue::Table(table) => {
                let mut level = None;
                let mut reason = None;
                for (k, v) in table.iter() {
                    let slot = match k.get_ref().as_ref() {
                        "level" => &mut level,
                        "reason" => &mut reason,
                        other => {
                            self.warn(
                                crate::lint::CONFIG,
                                k.span(),
                                format!("unknown key `{other}` in the level of `{code}`"),
                            )
                            .hints
                            .push("known: level, reason".to_owned());
                            continue;
                        }
                    };
                    match v.get_ref() {
                        DeValue::String(text) => *slot = Some(text.as_ref().to_owned()),
                        _ => {
                            self.warn(
                                crate::lint::CONFIG,
                                v.span(),
                                format!("`{}` of `{code}` must be a string", k.get_ref()),
                            );
                        }
                    }
                }
                let Some(level) = level else {
                    self.warn(
                        crate::lint::CONFIG,
                        value.span(),
                        format!("the level of `{code}` is missing"),
                    )
                    .hints
                    .push("`{ level = \"allow\", reason = \"..\" }`".to_owned());
                    return;
                };
                (level, reason)
            }
            _ => {
                self.warn(
                    crate::lint::CONFIG,
                    value.span(),
                    format!("the value of `{code}` in `[lints]` must be a level or a table"),
                )
                .hints
                .push("`\"deny\"`, or `{ level = \"allow\", reason = \"..\" }`".to_owned());
                return;
            }
        };
        let Some(level) = Level::parse(&level) else {
            self.warn(
                crate::lint::CONFIG,
                value.span(),
                format!("unknown lint level `{level}`"),
            )
            .hints
            .push("one of `allow`, `warn`, `deny`".to_owned());
            return;
        };
        let reason = reason.filter(|r| !r.trim().is_empty());
        if level == Level::Allow && reason.is_none() {
            self.warn(
                crate::lint::CONFIG,
                value.span(),
                format!("allowing `{code}` needs a reason; it stays a warning"),
            )
            .hints
            .push(format!(
                "`\"{code}\" = {{ level = \"allow\", reason = \"why it may stay open\" }}`"
            ));
            return;
        }
        let span = self.span(key);
        let levels = if is_board_rule(code) {
            &mut self.manifest.drc
        } else {
            &mut self.manifest.codes
        };
        levels.insert(code.to_owned(), CodeLevel { level, reason, span });
    }
}

/// Whether two manifest texts say the same under the top-level key `name`. What a text with syntax errors says is
/// not known: then only equal texts do.
pub fn same_entry(a: &str, b: &str, name: &str) -> bool {
    let entry = |text: &str| {
        let root = DeTable::parse(text).ok()?;
        let found = root.get_ref().iter().find(|(key, _)| key.get_ref() == name);
        Some(found.map(|(_, value)| canonical(value.get_ref())))
    };
    match (entry(a), entry(b)) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

/// The value as text that is the same however it is spelled and ordered.
fn canonical(value: &DeValue<'_>) -> String {
    match value {
        DeValue::String(text) => format!("{text:?}"),
        DeValue::Integer(number) => number.to_string(),
        DeValue::Float(number) => number.to_string(),
        DeValue::Boolean(value) => value.to_string(),
        DeValue::Datetime(time) => time.to_string(),
        DeValue::Array(items) => {
            let items: Vec<String> = items.iter().map(|v| canonical(v.get_ref())).collect();
            format!("[{}]", items.join(","))
        }
        DeValue::Table(table) => {
            let entries: BTreeMap<String, String> = table
                .iter()
                .map(|(k, v)| (format!("{:?}", k.get_ref()), canonical(v.get_ref())))
                .collect();
            format!("{entries:?}")
        }
    }
}

/// The areas of the rules about the laid-out board, whose names the engine knows and this crate does not.
const BOARD_RULES: [&str; 2] = ["drc", "assembly"];

fn is_board_rule(code: &str) -> bool {
    code.split_once('.')
        .is_some_and(|(area, _)| BOARD_RULES.contains(&area))
}
fn known_lints() -> String {
    let mut keys: Vec<&str> = vec!["all"];
    keys.extend(Group::ALL.iter().map(|g| g.as_str()));
    keys.extend(crate::lint::registry::ALL.iter().map(|l| l.name));
    keys.extend(LEVELED.iter().map(|c| c.as_str()));
    format!("known: {}", keys.join(", "))
}

/// The elaboration code `key` names, if `[lints]` may set its level.
fn leveled(key: &str) -> Option<&'static str> {
    LEVELED.iter().map(|c| c.as_str()).find(|c| *c == key)
}
