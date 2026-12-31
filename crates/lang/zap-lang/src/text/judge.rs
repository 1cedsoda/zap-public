//! What is wrong with the texts of a program: keys nobody knows, placeholders nobody fills, translations that are
//! missing. A key twice in one table is found with the table.

use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::diag::{Diagnostic, Severity, Span};

use super::super::program::{FileIx, Program};
use super::super::{FileTypes, codes};
use super::{Home, STD_LANGUAGES, Table, Text, Texts, Written, home, placeholders};

pub(in super::super) fn judge(program: &Program, types: &[Arc<FileTypes>]) -> Vec<Diagnostic> {
    let texts = Texts::of(program, types);
    let mut judge = Judge {
        texts: &texts,
        used: BTreeSet::new(),
        out: Vec::new(),
    };
    for (file, of) in program.file_ixs().zip(types) {
        for written in &of.texts {
            judge.written(file, written);
        }
    }
    for (file, table) in &texts.tables {
        judge.placeholders_of(*file, table);
    }
    judge.entries();
    judge.out
}

struct Judge<'t, 'a> {
    texts: &'t Texts<'a>,
    /// The keys that calls name.
    used: BTreeSet<&'a str>,
    out: Vec<Diagnostic>,
}

impl<'a> Judge<'_, 'a> {
    /// The languages every text of `of` should have: those it has a table of its own for, with the source language.
    fn wanted(&self, of: &Home) -> BTreeSet<&'a str> {
        let program = self.texts.program;
        let tables = self.texts.tables.iter();
        let own = tables.filter(|(ix, t)| t.own && home(program, *ix) == *of);
        let mut out = BTreeSet::new();
        for (ix, table) in own {
            if *of != Home::Std || STD_LANGUAGES.contains(&table.language.as_str()) {
                out.insert(table.language.as_str());
                out.insert(self.texts.source_language(*ix));
            }
        }
        out
    }

    fn missing(&mut self, span: Span, what: &str, languages: &[&str]) {
        if languages.is_empty() {
            return;
        }
        let message = format!("`{what}` has no text in {}", languages.join(", "));
        let hint = if what.contains('{') {
            // A key in quotes cannot hold an expression.
            "add the translation to `text(..)`, or give the text a key: `tr(\"some.key\", name: value)`"
        } else {
            "add an entry to the `translations` module of that language"
        };
        let mut finding = Diagnostic::warning(codes::I18N_UNTRANSLATED, span, message).with_hint(hint);
        finding.severity = Severity::Info;
        self.out.push(finding);
    }

    fn written(&mut self, file: FileIx, written: &'a Written) {
        let text = &written.text;
        if let Some(key) = &text.key {
            self.used.insert(key);
            if text.inline.is_empty() && !self.texts.knows(key) {
                let message = format!("no `translations` module has a text for the key `{key}`");
                self.out.push(Diagnostic::warning(
                    codes::I18N_UNKNOWN_KEY,
                    written.span,
                    message,
                ));
                return;
            }
            if let Some(entry) = self.texts.entry(self.texts.source_language(file), key) {
                for name in placeholders(&entry.text) {
                    if !written.args.contains(name) {
                        let message =
                            format!("the text of `{key}` needs `{name}`, which this call does not give");
                        let finding = Diagnostic::error(codes::I18N_PLACEHOLDER, written.span, message);
                        self.out.push(finding.with_label(entry.span, "the text"));
                    }
                }
            }
        }
        let missing: Vec<&str> = self
            .wanted(&home(self.texts.program, file))
            .into_iter()
            .filter(|l| self.texts.in_language(text, file, l).is_none())
            .collect();
        let what = text.key.as_deref().or(text.source.as_deref()).unwrap_or("");
        self.missing(written.span, what, &missing);
    }

    /// A translation names only the placeholders of the source text.
    fn placeholders_of(&mut self, file: FileIx, table: &Table) {
        let home = self.texts.source_language(file);
        if table.language == home {
            return;
        }
        for (name, entry) in &table.entries {
            let source = self.texts.entry(home, name);
            let known = match source {
                Some(source) => placeholders(&source.text),
                None if entry.quoted => placeholders(name),
                None => continue,
            };
            for extra in placeholders(&entry.text).difference(&known) {
                let message = format!("the source text has no placeholder `{extra}`");
                let mut finding = Diagnostic::error(codes::I18N_PLACEHOLDER, entry.span, message);
                if let Some(source) = source {
                    finding = finding.with_label(source.span, "the source text");
                }
                self.out.push(finding);
            }
        }
    }

    /// Entries that a table of another language lacks. A key that a call names is judged there.
    fn entries(&mut self) {
        let program = self.texts.program;
        let mut seen: BTreeSet<(Home, &str)> = BTreeSet::new();
        for (file, table) in self.texts.tables.iter().filter(|(_, t)| t.own) {
            let of = home(program, *file);
            let wanted = self.wanted(&of);
            if !wanted.contains(table.language.as_str()) {
                continue;
            }
            let source = self.texts.source_language(*file);
            for (name, entry) in &table.entries {
                if self.used.contains(name.as_str()) || !seen.insert((of.clone(), name)) {
                    continue;
                }
                let text = Text {
                    key: Some(name.clone()),
                    ..Text::default()
                };
                let missing: Vec<&str> = wanted
                    .iter()
                    .copied()
                    // A source text is its own text there.
                    .filter(|l| !(entry.quoted && *l == source))
                    .filter(|l| self.texts.in_language(&text, *file, l).is_none())
                    .collect();
                self.missing(entry.span, name, &missing);
            }
        }
    }
}
