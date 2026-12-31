//! Texts for people in several languages (spec section 15): the tables of a program, the lookup, and what is wrong
//! with either. What a finished design adds, the arguments of a text and the titles of its objects, is in
//! [`super::query::title`].
//!
//! A reader is a list of languages by preference, `["zh", "en"]`. Every lookup answers with a [`Shown`], which says
//! whether the first language was found.

mod judge;
mod terms;
mod vocabulary;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::world::Root;
use zap_syntax::ast::{Arg, Expr, ExprId, ExprKind, StringPart};

use super::program::{FileIx, Program, Space};
use super::{Checked, FileTypes, Ref};

pub(super) use judge::judge;
pub use terms::Term;
pub use vocabulary::Vocabulary;

/// The language of a project's own texts where its `zap.toml` names none, and that of std.
pub const SOURCE_LANGUAGE: &str = "en";
/// The languages std promises for all it declares. Its other tables may lag behind.
pub const STD_LANGUAGES: [&str; 2] = ["en", "zh"];

/// A `Text` of std: what is said, before a language is chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub key: Option<String>,
    /// In the source language of the project it belongs to. `{name}` is a placeholder.
    pub source: Option<String>,
    /// By language.
    pub inline: BTreeMap<String, String>,
    /// What fills the placeholders.
    pub args: BTreeMap<String, String>,
}

/// A text as a reader gets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    /// Absent where only the key was left to show.
    pub language: Option<String>,
    /// It is in the language the reader asked for first.
    pub translated: bool,
}

/// A text as the source has it, with the names of its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub text: Text,
    pub args: BTreeSet<String>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub text: String,
    /// It stands for a source text in quotes, not for a key.
    pub quoted: bool,
    pub span: Span,
}

/// A `translations` module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub language: String,
    /// It is for the project, package or std it stands in, so it is meant to be complete.
    pub own: bool,
    /// By key or source text.
    pub entries: BTreeMap<String, Entry>,
}

/// Who a text belongs to: it decides the source language and the tables that must have it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Home {
    Root(Root),
    Std,
}

/// All tables of a program, in the order they are asked: the project's, those of packages, std's.
#[derive(Clone, Debug)]
pub struct Texts<'a> {
    program: &'a Program,
    types: &'a [Arc<FileTypes>],
    tables: Vec<(FileIx, &'a Table)>,
}

impl<'a> Texts<'a> {
    pub fn new(checked: &'a Checked) -> Texts<'a> {
        Texts::of(&checked.program, &checked.types)
    }

    pub(super) fn of(program: &'a Program, types: &'a [Arc<FileTypes>]) -> Texts<'a> {
        let mut tables: Vec<(FileIx, &Table)> = program
            .file_ixs()
            .zip(types)
            .flat_map(|(ix, t)| t.tables.iter().map(move |table| (ix, table)))
            .collect();
        tables.sort_by_key(|(ix, _)| match home(program, *ix) {
            Home::Root(Root::Project) => 0,
            Home::Root(_) => 1,
            Home::Std => 2,
        });
        Texts {
            program,
            types,
            tables,
        }
    }

    /// The languages some table has, sorted.
    pub fn languages(&self) -> BTreeSet<&'a str> {
        self.tables.iter().map(|(_, t)| t.language.as_str()).collect()
    }

    /// The entry of the first table of `language` that has `name`, a key or a source text.
    pub fn entry(&self, language: &str, name: &str) -> Option<&'a Entry> {
        let mut of = self.tables.iter().filter(|(_, t)| t.language == language);
        of.find_map(|(_, t)| t.entries.get(name))
    }

    /// Whether any table has the key.
    pub fn knows(&self, key: &str) -> bool {
        self.tables.iter().any(|(_, t)| t.entries.contains_key(key))
    }

    /// The language the texts of a file are written in.
    pub fn source_language(&self, file: FileIx) -> &'a str {
        source_language(self.program, file)
    }

    /// `text`, said in `file`, in one language; `None` where it has no translation. Placeholders are not filled.
    fn in_language<'t>(&'t self, text: &'t Text, file: FileIx, language: &str) -> Option<&'t str> {
        if let Some(found) = text.inline.get(language) {
            return Some(found);
        }
        let key = text.key.as_deref();
        if let Some(entry) = key.and_then(|k| self.entry(language, k)) {
            return Some(&entry.text);
        }
        let home = self.source_language(file);
        let source = text.source.as_deref();
        if language == home {
            return source;
        }
        let of_key = || Some(self.entry(home, key?)?.text.as_str());
        Some(&self.entry(language, source.or_else(of_key)?)?.text)
    }

    /// `text`, said in `file`, for a reader: in the first of the languages that has it, else in the source language,
    /// else in any, else its key.
    pub fn show(&self, text: &Text, file: FileIx, reader: &[&str]) -> Shown {
        let home = self.source_language(file);
        let known = text.inline.keys().map(String::as_str).chain(self.languages());
        let order = reader.iter().copied().chain([home]).chain(known);
        let found = order
            .into_iter()
            .find_map(|l| self.in_language(text, file, l).map(|t| (t, l)));
        match found {
            Some((found, language)) => Shown {
                text: fill(found, &text.args),
                language: Some(language.to_owned()),
                translated: reader.first() == Some(&language),
            },
            None => Shown {
                text: text.key.clone().unwrap_or_default(),
                language: None,
                translated: false,
            },
        }
    }

    /// The headline of a diagnostic code; `None` for one without an entry.
    pub fn code(&self, code: &str, reader: &[&str]) -> Option<Shown> {
        self.by_key(code, FileIx(0), reader)
    }

    fn by_key(&self, key: &str, file: FileIx, reader: &[&str]) -> Option<Shown> {
        self.knows(key).then(|| {
            let text = Text {
                key: Some(key.to_owned()),
                ..Text::default()
            };
            self.show(&text, file, reader)
        })
    }
}

fn home(program: &Program, file: FileIx) -> Home {
    if program.is_std(file) {
        Home::Std
    } else {
        Home::Root(program.file(file).path.root.clone())
    }
}

fn source_language(program: &Program, file: FileIx) -> &str {
    match home(program, file) {
        Home::Std => SOURCE_LANGUAGE,
        Home::Root(root) => program
            .languages
            .get(&root)
            .map_or(SOURCE_LANGUAGE, String::as_str),
    }
}

/// `pattern` with its placeholders replaced; one without an argument stays as it is.
fn fill(pattern: &str, args: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}').map(|e| start + e) else {
            break;
        };
        out.push_str(&rest[..start]);
        match args.get(&rest[start + 1..end]) {
            Some(value) => out.push_str(value),
            None => out.push_str(&rest[start..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// The names in the braces of a pattern.
pub(super) fn placeholders(pattern: &str) -> BTreeSet<&str> {
    let holes = pattern.split('{').skip(1);
    holes
        .filter_map(|h| h.split_once('}').map(|(name, _)| name))
        .collect()
}

/// A string as a pattern: what stands in its braces stays as written.
pub(super) fn pattern(parts: &[StringPart], file: &str) -> String {
    let mut out = String::new();
    for part in parts {
        match part {
            StringPart::Text(text) => out.push_str(text),
            StringPart::Expr(e) => {
                out.push('{');
                out.push_str(hole(e, file));
                out.push('}');
            }
        }
    }
    out
}

/// The name of a placeholder: what is written between the braces.
pub(super) fn hole<'f>(e: &Expr, file: &'f str) -> &'f str {
    file.get(e.span.start as usize..e.span.end as usize)
        .unwrap_or("")
        .trim()
}

/// The text an expression states without being evaluated: a string, `tr("key", ..)` or `text("source", ..)`.
pub(super) fn written(
    program: &Program,
    refs: &BTreeMap<ExprId, Ref>,
    file: FileIx,
    e: &Expr,
) -> Option<Written> {
    let source = &program.file(file).text;
    let literal = |e: &Expr| match &e.kind {
        ExprKind::String(parts) => Some(pattern(parts, source)),
        _ => None,
    };
    let mut out = Written {
        text: Text::default(),
        args: BTreeSet::new(),
        span: e.span,
    };
    if let Some(text) = literal(e) {
        out.args = placeholders(&text).into_iter().map(str::to_owned).collect();
        out.text.source = Some(text);
        return Some(out);
    }
    let ExprKind::Call { callee, args } = &e.kind else {
        return None;
    };
    let Some(Ref::Def(def)) = refs.get(&callee.id) else {
        return None;
    };
    let is = |name| program.std_def("i18n", Space::Value, name) == Some(*def);
    let is_key = is("tr");
    if !is_key && !is("text") {
        return None;
    }
    let first = if is_key { "key" } else { "source" };
    let named = |a: &&Arg| a.name.as_ref().is_none_or(|n| n.name == first);
    let of = literal(&args.iter().find(named)?.value)?;
    if is_key {
        out.text.key = Some(of);
    } else {
        out.args = placeholders(&of).into_iter().map(str::to_owned).collect();
        out.text.source = Some(of);
    }
    for arg in args {
        let Some(name) = arg.name.as_ref().map(|n| n.name.as_str()).filter(|n| *n != first) else {
            continue;
        };
        if is_language(program, name) {
            // One that only elaboration knows is a translation all the same.
            let text = literal(&arg.value).unwrap_or_default();
            out.text.inline.insert(name.to_owned(), text);
        } else {
            out.args.insert(name.to_owned());
        }
    }
    Some(out)
}

/// Whether `name` is a variant of `Lang`.
pub(super) fn is_language(program: &Program, name: &str) -> bool {
    use zap_syntax::ast::StmtKind;
    let lang = program.std_def("i18n", Space::Value, "Lang");
    lang.is_some_and(|def| match &program.stmt(def).kind {
        StmtKind::Enum(e) => e.variants.iter().any(|v| v.name.name == name),
        _ => false,
    })
}
