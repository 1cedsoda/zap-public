//! Edits of source text by what they mean: an argument set, a statement added or removed, a name imported.

use std::collections::BTreeMap;

use zap_base::diag::Diagnostic;
use zap_base::diag::Span;
use zap_base::world::VPath;
use zap_lang::{Facet, FileIx, Found, Ref, Space};
use zap_syntax::TextEdit;
use zap_syntax::ast::{Arg, EntryKind, ModuleBody, Record, Stmt, StmtKind, UseNames, UseRoot};
use zap_syntax::format::Section;

use super::view::{Call, Home, ProjectView, Scope, canonical, error};
use crate::ops::codes;
use crate::ops::edits::TextEdits;
use crate::ops::text::{edit, end_with_trailing_comment, line_end, line_start};

pub(super) struct Draft<'v, 'a> {
    pub view: &'v ProjectView<'a>,
    edits: BTreeMap<FileIx, Vec<TextEdit>>,
    /// The lines of files that do not exist yet.
    created: BTreeMap<VPath, Vec<String>>,
    /// What the operation has to say besides what it writes.
    pub notes: Vec<Diagnostic>,
}

impl<'v, 'a> Draft<'v, 'a> {
    pub fn new(view: &'v ProjectView<'a>) -> Draft<'v, 'a> {
        Draft {
            view,
            edits: BTreeMap::new(),
            created: BTreeMap::new(),
            notes: Vec::new(),
        }
    }

    pub fn finish(self) -> Result<TextEdits, Diagnostic> {
        let mut out = TextEdits::new();
        for (file, mut edits) in self.edits {
            let text = self.view.text(file);
            edits.retain(|e| text.get(e.start as usize..e.end as usize) != Some(e.insert.as_str()));
            if !edits.is_empty() {
                out.push_edits(&self.view.writable(file)?, edits)?;
            }
        }
        for (path, lines) in self.created {
            out.push_create(&path, format!("{}\n", lines.join("\n")))?;
        }
        Ok(out)
    }

    fn push(&mut self, file: FileIx, start: usize, end: usize, insert: impl Into<String>) {
        let new = edit(start, end, insert);
        let edits = self.edits.entry(file).or_default();
        // Two lines behind one statement are one insertion, in the order they were asked for.
        let same = |e: &&mut TextEdit| e.start == e.end && (e.start, e.end) == (new.start, new.end);
        match edits.iter_mut().find(same) {
            Some(before) => before.insert.push_str(&new.insert),
            None => edits.push(new),
        }
    }

    pub fn insert(&mut self, file: FileIx, at: u32, text: impl Into<String>) {
        self.push(file, at as usize, at as usize, text);
    }

    pub fn delete(&mut self, file: FileIx, from: u32, to: u32) {
        self.push(file, from as usize, to as usize, "");
    }

    pub fn replace(&mut self, file: FileIx, span: Span, text: &str) {
        self.push(file, span.start as usize, span.end as usize, text);
    }

    // ---- lists -----------------------------------------------------------------------------------------------------------

    /// Removes the elements for which `gone` holds from a list of `spans` in source order.
    pub fn remove_elements(&mut self, file: FileIx, spans: &[Span], gone: impl Fn(usize) -> bool) {
        // Elements at the front take the comma behind them with them, all others the one before.
        let kept = (0..spans.len()).find(|i| !gone(*i));
        let mut last = kept.map(|i| spans[i].end);
        if let (Some(first), Some(kept)) = (spans.first(), kept)
            && kept > 0
        {
            self.delete(file, first.start, spans[kept].start);
        }
        for (i, span) in spans.iter().enumerate().skip(kept.map_or(spans.len(), |k| k + 1)) {
            if !gone(i) {
                last = Some(span.end);
                continue;
            }
            // A run of removed elements is one deletion.
            let runs_on = i + 1 < spans.len() && gone(i + 1);
            if !runs_on && let Some(from) = last {
                self.delete(file, from, span.end);
            }
        }
    }

    /// Sets the arguments of a call by parameter: `None` removes one.
    pub fn set_arguments(&mut self, call: &Call<'a>, changes: &[(&str, Option<String>)]) {
        let found: Vec<(Option<&'a Arg>, &str, &Option<String>)> = changes
            .iter()
            .map(|(param, value)| (call.arg(param), *param, value))
            .collect();
        let mut added = String::new();
        let mut gone: Vec<Span> = Vec::new();
        for (arg, param, value) in found {
            match (arg, value) {
                (Some(arg), Some(value)) => {
                    if self.view.canonical(&arg.value) != canonical(value) {
                        self.replace(call.file, arg.value.span, value);
                    }
                }
                (Some(arg), None) => gone.push(arg.span),
                (None, Some(value)) => added.push_str(&format!(", {param}: {value}")),
                (None, None) => {}
            }
        }
        let spans: Vec<Span> = call.args.iter().map(|a| a.span).collect();
        if !gone.is_empty() {
            self.remove_elements(call.file, &spans, |i| gone.contains(&spans[i]));
        }
        if added.is_empty() {
            return;
        }
        match spans.last() {
            Some(last) => self.insert(call.file, last.end, added),
            None => self.insert(
                call.file,
                call.expr.span.end.saturating_sub(1),
                added.trim_start_matches(", "),
            ),
        }
    }

    /// Sets the entry `name` of a record.
    pub fn set_entry(&mut self, file: FileIx, record: &Record, name: &str, value: &str) {
        for entry in &record.entries {
            match &entry.kind {
                EntryKind::Named { name: n, value: v } if n.name == name => {
                    if self.view.canonical(v) != canonical(value) {
                        self.replace(file, v.span, value);
                    }
                    return;
                }
                // The shorthand `a` for `a: a`.
                EntryKind::Value(e) if e.as_name().is_some_and(|n| n.name == name) => {
                    self.replace(file, entry.span, &format!("{name}: {value}"));
                    return;
                }
                EntryKind::Keyed { key, value: v } if self.view.canonical(key) == name => {
                    self.replace(file, v.span, value);
                    return;
                }
                _ => {}
            }
        }
        let line = format!("{name}: {value}");
        match record.entries.last() {
            // `_: nc` speaks about the rest and stands last.
            Some(last) if matches!(last.kind, EntryKind::Rest) => {
                self.insert(file, last.span.start, format!("{line}, "));
            }
            Some(last) => self.insert(file, last.span.end, format!(", {line}")),
            None => self.replace(file, record.span, &format!("{{ {line} }}")),
        }
    }

    // ---- statements -------------------------------------------------------------------------------------------------------

    /// Adds a line behind a statement, at its indentation; with a blank line above it where it starts a `group`.
    pub fn insert_after(&mut self, file: FileIx, stmt: &Stmt, line: &str, group: bool) {
        let text = self.view.text(file);
        let end = stmt.span.end as usize;
        let after = end_with_trailing_comment(text, end);
        let start = line_start(text, stmt.span.start as usize);
        let indent: String = text[start..]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        // Behind a statement of a block on one line stands its brace.
        let at = if text[after..line_end(text, after)].trim().is_empty() {
            after
        } else {
            end
        };
        let gap = if group { "\n\n" } else { "\n" };
        self.insert(file, at as u32, format!("{gap}{indent}{line}"));
    }

    /// Adds a line to the body of a module: behind the last statement for which `beside` holds, else as a group of its own
    /// at the end.
    pub fn add_to_body(
        &mut self,
        scope: &Scope<'a>,
        beside: impl Fn(&Stmt) -> bool,
        line: &str,
    ) -> Result<(), Diagnostic> {
        let ModuleBody::Block(stmts) = &scope.module.body else {
            let message = format!("module `{}` has no body of its own", scope.name());
            return Err(error(codes::NO_BODY, message).with_path(scope.name().to_owned()));
        };
        let found = stmts.iter().rfind(|s| beside(s));
        if let Some(stmt) = found.or(stmts.last()) {
            self.insert_after(scope.file, stmt, line, found.is_none());
            return Ok(());
        }
        let brace = self.view.program().stmt(scope.def).span.end.saturating_sub(1);
        let text = self.view.text(scope.file);
        let before = text.get(..brace as usize).unwrap_or("");
        let from = before.trim_end().len();
        self.push(scope.file, from, brace as usize, format!("\n  {line}\n"));
        Ok(())
    }

    /// Adds a fact to the body of a module: behind the last statement for which `beside` holds, else at the end, where facts
    /// make one group.
    pub fn add_fact_to_body(
        &mut self,
        scope: &Scope<'a>,
        beside: impl Fn(&Stmt) -> bool,
        line: &str,
    ) -> Result<(), Diagnostic> {
        let view = self.view;
        let stmts = scope.module.body.stmts();
        let states_fact = |s: &&'a Stmt| {
            let callee = view
                .call(scope.file, s)
                .and_then(|c| view.reference(c.file, c.callee));
            matches!(callee, Some(Ref::Def(def)) if view.stated_facet(*def).is_some())
        };
        let last = stmts.last().filter(states_fact);
        let any = stmts.iter().any(&beside);
        self.add_to_body(
            scope,
            |s| beside(s) || !any && last.is_some_and(|l| l.node == s.node),
            line,
        )
    }
    /// Adds a fact to the file of its facet: behind the last one of the same function, else at the end.
    pub fn add_fact(
        &mut self,
        scope: &Scope<'a>,
        facet: Facet,
        function: &str,
        line: &str,
    ) -> Result<(), Diagnostic> {
        let view = self.view;
        let same = |file: FileIx, stmt: &'a Stmt| {
            let call = view.call(file, stmt)?;
            let name = call.callee.as_name().or(match &call.callee.kind {
                zap_syntax::ast::ExprKind::Name(path) => path.last(),
                _ => None,
            })?;
            (name.name == function).then_some(())
        };
        match view.home(scope, facet)? {
            Home::Body => {
                let body = scope.module.body.stmts();
                let last = body.iter().rfind(|s| same(scope.file, s).is_some());
                self.add_fact_to_body(scope, |s| last.is_some_and(|l| l.node == s.node), line)
            }
            Home::File(file) => {
                let stmts = &view.program().file(file).ast.stmts;
                match stmts.iter().rfind(|s| same(file, s).is_some()).or(stmts.last()) {
                    Some(stmt) => self.insert_after(file, stmt, line, matches!(stmt.kind, StmtKind::Use(_))),
                    None => {
                        let text = view.text(file);
                        let gap = if text.is_empty() || text.ends_with('\n') {
                            ""
                        } else {
                            "\n"
                        };
                        self.insert(file, text.len() as u32, format!("{gap}{line}\n"));
                    }
                }
                Ok(())
            }
            Home::New(path) => {
                self.created.entry(path).or_default().push(line.to_owned());
                Ok(())
            }
        }
    }

    /// Removes a statement with the comments directly above it, and its lines where it stands alone on them.
    pub fn remove_statement(&mut self, file: FileIx, stmt: &Stmt) {
        let text = self.view.text(file);
        let (start, end) = (stmt.node.start as usize, stmt.span.end as usize);
        let after = end_with_trailing_comment(text, end);
        // The heading of a section stays for what is left of it.
        let heading = text[start..].lines().next().unwrap_or_default();
        let next = text[line_end(text, after)..]
            .lines()
            .nth(1)
            .unwrap_or_default()
            .trim();
        let is_heading = |line: &str| Section::of_comment(line.trim()).is_some();
        let heads_more = is_heading(heading) && !is_heading(next) && !["", "}"].contains(&next);
        let start = if heads_more {
            stmt.span.start as usize
        } else {
            start
        };
        let from = line_start(text, start);
        let to = line_end(text, after);
        let alone = text[from..start].trim().is_empty() && text[after..to].trim().is_empty();
        if !alone {
            self.push(file, stmt.span.start as usize, end, "");
            return;
        }
        let mut to = (to + 1).min(text.len());
        // Two blank lines, or one at the start of the file, do not stay behind.
        let blank_before = text[..from].trim_end_matches([' ', '\t']).ends_with("\n\n") || from == 0;
        let next = line_end(text, to);
        if blank_before && to < text.len() && text[to..next].trim().is_empty() {
            to = (next + 1).min(text.len());
        }
        self.push(file, from, to, "");
    }

    // ---- imports ------------------------------------------------------------------------------------------------------------

    /// Takes `name` out of the `use` that brings it, and the `use` with its last name.
    pub fn remove_import(&mut self, file: FileIx, name: &str) {
        let stmts = &self.view.program().file(file).ast.stmts;
        for stmt in stmts {
            let StmtKind::Use(u) = &stmt.kind else { continue };
            let UseNames::List(names) = &u.names else { continue };
            if !names.iter().any(|n| n.name == name) {
                continue;
            }
            let left: Vec<&str> = names
                .iter()
                .map(|n| n.name.as_str())
                .filter(|n| *n != name)
                .collect();
            let text = self.view.text(file);
            match (left.as_slice(), text[stmt.span.start as usize..].find('{')) {
                // The comment above stays: at the top of a file it is about the file.
                ([], _) => {
                    let (start, end) = (stmt.span.start as usize, stmt.span.end as usize);
                    let end = line_end(text, end_with_trailing_comment(text, end));
                    self.push(file, line_start(text, start), (end + 1).min(text.len()), "");
                }
                ([one], Some(brace)) => {
                    let start = stmt.span.start as usize + brace;
                    self.push(file, start, stmt.span.end as usize, *one);
                }
                _ => {
                    let spans: Vec<Span> = names.iter().map(|n| n.span).collect();
                    self.remove_elements(file, &spans, |i| names[i].name == name);
                }
            }
            return;
        }
    }

    /// Lets the body of a module write lengths and angles.
    pub fn import_lengths(&mut self, scope: &Scope<'a>) {
        let program = self.view.program();
        let facets = Facet::ALL.into_iter().filter(|f| scope.sig.has_facet(f.name()));
        let implied = if scope.sig.single_file() {
            program.implied(facets)
        } else {
            Vec::new()
        };
        // `mm` is a prefix and a unit.
        let known = |unit| program.lookup(scope.file, &implied, Space::Unit, unit) != Found::None;
        if !["m", "deg"].into_iter().all(known) {
            self.add_use(scope.file, "use std::units::*");
        }
    }

    /// Lets `file` see `std::<module>::<name>`.
    pub fn import_std(&mut self, file: FileIx, module: &str, name: &str) -> Result<(), Diagnostic> {
        self.import(file, &["std".to_owned(), module.to_owned()], name)
            .map(|_| ())
    }

    /// Adds `use <path>::<name>` unless the file sees that declaration already; whether it did.
    pub fn import(&mut self, file: FileIx, path: &[String], name: &str) -> Result<bool, Diagnostic> {
        let program = self.view.program();
        let wanted = match path {
            [std, module] if std == "std" => program.std_def(module, Space::Value, name),
            _ => None,
        };
        match program.lookup(file, &[], Space::Value, name) {
            Found::Def(def) if wanted.is_none_or(|w| w == def) => return Ok(false),
            Found::None => {}
            _ => {
                let message = format!(
                    "`{name}` means something else in this file; `{}::{name}` cannot be imported",
                    path.join("::")
                );
                return Err(error(codes::NAME_TAKEN, message));
            }
        }
        let stmts = &program.file(file).ast.stmts;
        let uses = || stmts.iter().filter(|s| matches!(s.kind, StmtKind::Use(_)));
        // One `use` per path: the name joins the ones that are there.
        for stmt in uses() {
            if let StmtKind::Use(u) = &stmt.kind
                && u.root == UseRoot::Named
                && u.path
                    .iter()
                    .map(|p| p.name.as_str())
                    .eq(path.iter().map(String::as_str))
                && let UseNames::List(names) = &u.names
                && let (Some(first), Some(last)) = (names.first(), names.last())
            {
                if self.view.slice(stmt.span).contains('{') {
                    self.insert(file, last.span.end, format!(", {name}"));
                } else {
                    self.replace(file, first.span, &format!("{{{}, {name}}}", first.name));
                }
                return Ok(true);
            }
        }
        self.add_use(file, &format!("use {}::{name}", path.join("::")));
        Ok(true)
    }

    /// Adds a `use` line behind the last one, else as the first line.
    pub fn add_use(&mut self, file: FileIx, line: &str) {
        let stmts = &self.view.program().file(file).ast.stmts;
        match (
            stmts.iter().rfind(|s| matches!(s.kind, StmtKind::Use(_))),
            stmts.first(),
        ) {
            (Some(last), _) => self.insert_after(file, last, line, false),
            (None, Some(first)) => {
                let at = line_start(self.view.text(file), first.node.start as usize);
                self.insert(file, at as u32, format!("{line}\n\n"));
            }
            (None, None) => self.insert(file, 0, format!("{line}\n")),
        }
    }
}
