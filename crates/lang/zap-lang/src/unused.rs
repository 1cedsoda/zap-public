//! Imports and `let`s that nothing reads, for `lint.unused_import` and `lint.unused_let`.
//!
//! A name is used where the checker found its declaration for it ([`super::tokens::read`]). What the checker notes no
//! declaration for counts as used when its text stands outside of the imports: no finding is better than a false one,
//! since a fix deletes what is reported. The files of a module are read together, as a facet file sees the names of the
//! file it belongs to.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Fix, Span};
use zap_syntax::SyntaxKind;
use zap_syntax::ast::{ModuleBody, PatternKind, Stmt, StmtKind, UseNames};

use super::{Checked, DefId, DefKind, FileIx, Import, Program, Ref, Ty, tokens};
use crate::lint::registry::{UNUSED_IMPORT, UNUSED_LET};

#[cfg(test)]
mod tests;

/// What a file says about its names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names {
    /// `lint.unused_import`.
    pub imports: Vec<Diagnostic>,
    /// The `let`s that nothing in the files of the module reads, by name. Another file can still name one as a member.
    pub lets: Vec<(String, Diagnostic)>,
    /// Every name that stands outside of the imports.
    pub words: BTreeSet<String>,
}

/// The names of `file`. Only of a file without errors: what an error hides looks unused.
pub fn names(checked: &Checked, file: FileIx) -> Names {
    let program = &checked.program;
    let mut group = vec![file];
    group.extend(program.facet_files(file).map(|(_, facet)| facet));
    // Imports of a facet file are seen by it alone, a `let` by every file of its module.
    let mut whole = group.clone();
    whole.extend(program.file(file).facet.map(|(_, owner)| owner));
    if let Some((_, owner)) = program.file(file).facet {
        whole.extend(program.facet_files(owner).map(|(_, facet)| facet));
    }
    let words = words(program, file);
    let used = Used::of(checked, &group);
    let seen: BTreeSet<Span> = whole.iter().flat_map(|ix| read_places(checked, *ix)).collect();
    Names {
        imports: imports(checked, file, &used),
        lets: lets(checked, file, &seen),
        words,
    }
}

/// The names of a file outside of its imports, by their text.
fn words(program: &Program, file: FileIx) -> BTreeSet<String> {
    let source = program.file(file);
    let tree = zap_syntax::parse(source.id, &source.text).syntax();
    tree.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .filter(|t| !t.parent_ancestors().any(|n| n.kind() == SyntaxKind::USE))
        .map(|t| t.text().to_owned())
        .collect()
}

/// The declarations that are read somewhere in a file, by the place of their names.
fn read_places(checked: &Checked, file: FileIx) -> Vec<Span> {
    let types = &checked.types[file.0 as usize];
    let locals = types.refs.values().filter_map(|r| match r {
        Ref::Local(at) | Ref::OwnPin(at) => Some(*at),
        _ => None,
    });
    let links = tokens::read(checked, file).links;
    let links = links.into_iter().filter(|(at, link)| *at != link.to);
    links.map(|(_, link)| link.to).chain(locals).collect()
}

/// What the files that see an import use.
struct Used {
    defs: BTreeSet<DefId>,
    words: BTreeSet<String>,
}

impl Used {
    fn of(checked: &Checked, files: &[FileIx]) -> Used {
        let program = &checked.program;
        let places: BTreeMap<Span, DefId> = program.def_ids().map(|d| (program.def(d).span, d)).collect();
        let mut defs = BTreeSet::new();
        for file in files {
            let types = &checked.types[file.0 as usize];
            defs.extend(types.refs.values().filter_map(|r| match r {
                Ref::Def(def) | Ref::Variant(def, _) | Ref::Meaning(def, _) => Some(*def),
                Ref::Unit(suffix) => Some(suffix.unit),
                Ref::Local(_) | Ref::OwnPin(_) | Ref::Element | Ref::Builtin(_) => None,
            }));
            defs.extend(types.variants.values().map(|(def, _)| *def));
            // The names in a `use` have a declaration too.
            let imported = imported_at(program, *file);
            let links = tokens::read(checked, *file).links;
            let links = links.iter().filter(|(at, _)| !imported.contains(at));
            defs.extend(links.filter_map(|(_, link)| places.get(&link.to)));
        }
        Used {
            defs,
            words: files.iter().flat_map(|f| words(program, *f)).collect(),
        }
    }

    fn has(&self, program: &Program, import: &Import) -> bool {
        match import {
            Import::Name { name, defs } => {
                self.words.contains(&name.name) || defs.iter().any(|d| self.defs.contains(d))
            }
            Import::Space { name, file } => self.words.contains(&name.name) || acts(program, *file),
            Import::All(file) => {
                self.defs.iter().any(|d| d.file == *file)
                    || program
                        .defs_of(*file)
                        .filter(|d| {
                            matches!(
                                program.def(*d).kind,
                                DefKind::Kind | DefKind::Dim | DefKind::Prefixes
                            )
                        })
                        .any(|d| self.words.contains(&program.def(d).name))
                    || acts(program, *file)
            }
        }
    }
}

fn imported_at(program: &Program, file: FileIx) -> BTreeSet<Span> {
    let stmts = program.file(file).ast.stmts.iter();
    let names = stmts.filter_map(|s| match &s.kind {
        StmtKind::Use(u) => match &u.names {
            UseNames::List(names) => Some(names),
            UseNames::All(_) => None,
        },
        _ => None,
    });
    names.flatten().map(|n| n.span).collect()
}

/// Whether a file of a project does something by being part of the program, like one with checks or translations: such a
/// file is imported to be there. Files of std that act are always loaded.
fn acts(program: &Program, file: FileIx) -> bool {
    let mut open = vec![file];
    let mut seen = BTreeSet::new();
    while let Some(ix) = open.pop() {
        if program.is_std(ix) || !seen.insert(ix) {
            continue;
        }
        let source = program.file(ix);
        let acting = source.ast.stmts.iter().any(|s| match &s.kind {
            StmtKind::Exclusive(_) | StmtKind::Pairs(_) => true,
            // It can be bought for a part that somebody else names.
            StmtKind::Module(m) if m.kind.name == "component" && m.subject.is_some() => true,
            StmtKind::Module(m) => matches!(
                m.kind.name.as_str(),
                "check" | "test" | "quote" | "translations" | "context"
            ),
            _ => false,
        });
        if acting {
            return true;
        }
        open.extend(source.imports.iter().flat_map(|i| match i {
            Import::All(file) | Import::Space { file, .. } => vec![*file],
            Import::Name { defs, .. } => defs.iter().map(|d| d.file).collect(),
        }));
    }
    false
}

fn imports(checked: &Checked, file: FileIx, used: &Used) -> Vec<Diagnostic> {
    let program = &checked.program;
    let source = program.file(file);
    let mut left = source.imports.iter();
    let mut out = Vec::new();
    for stmt in source.ast.stmts.iter().filter(|s| !s.broken) {
        let StmtKind::Use(u) = &stmt.kind else { continue };
        let whole = |what: String| {
            let (start, end) = removal(&source.text, stmt.span.start, stmt.span.end);
            Diagnostic::warning(UNUSED_IMPORT.code, stmt.span, what).with_fix(Fix::replace(
                "remove the `use`",
                Span::new(source.id, start, end),
                "",
            ))
        };
        let names = match &u.names {
            UseNames::All(_) => {
                let Some(import) = left.next() else { break };
                if !used.has(program, import) {
                    let path: Vec<&str> = u.path.iter().map(|i| i.name.as_str()).collect();
                    out.push(whole(format!("unused import `{}::*`", path.join("::"))));
                }
                continue;
            }
            UseNames::List(names) => names,
        };
        let found: Vec<&Import> = left.by_ref().take(names.len()).collect();
        if found.len() < names.len() {
            break;
        }
        let unused: Vec<bool> = found.iter().map(|i| !used.has(program, i)).collect();
        if unused.iter().all(|u| *u) {
            // Without the statement its file may no longer be there.
            let target = |i: &&Import| match i {
                Import::Name { defs, .. } => defs.iter().any(|d| acts(program, d.file)),
                Import::All(file) | Import::Space { file, .. } => acts(program, *file),
            };
            if found.iter().any(target) {
                continue;
            }
            let list: Vec<String> = names.iter().map(|n| format!("`{}`", n.name)).collect();
            let import = if list.len() == 1 { "import" } else { "imports" };
            out.push(whole(format!("unused {import} {}", list.join(", "))));
            continue;
        }
        // From the last used name on each takes the comma before it, the others the one after: no two fixes overlap.
        let last = unused.iter().rposition(|u| !*u).unwrap_or(0);
        for (i, name) in names.iter().enumerate().filter(|(i, _)| unused[*i]) {
            let (start, end) = match (names.get(i + 1), i.checked_sub(1).and_then(|b| names.get(b))) {
                (Some(next), _) if i < last => (name.span.start, next.span.start),
                (_, Some(before)) => (before.span.end, name.span.end),
                _ => (name.span.start, name.span.end),
            };
            let message = format!("unused import `{}`", name.name);
            out.push(
                Diagnostic::warning(UNUSED_IMPORT.code, name.span, message).with_fix(Fix::replace(
                    format!("remove `{}`", name.name),
                    Span::new(source.id, start, end),
                    "",
                )),
            );
        }
    }
    out
}

/// The `let`s of modules and functions with a plain value that no place in `seen` reads. One of a file is there for others.
fn lets(checked: &Checked, file: FileIx, seen: &BTreeSet<Span>) -> Vec<(String, Diagnostic)> {
    let source = checked.program.file(file);
    let mut open: Vec<&Stmt> = Vec::new();
    for stmt in &source.ast.stmts {
        match &stmt.kind {
            StmtKind::Module(m) => {
                if let ModuleBody::Block(body) = &m.body {
                    open.extend(body);
                }
            }
            StmtKind::Fn(f) => open.extend(f.body.iter().flatten()),
            _ => {}
        }
    }
    let mut out = Vec::new();
    while let Some(stmt) = open.pop() {
        match &stmt.kind {
            StmtKind::When { body, .. } | StmtKind::Gen(body) | StmtKind::For { body, .. } => {
                open.extend(body)
            }
            StmtKind::With { body, .. } => open.extend(body.iter().flatten()),
            StmtKind::If { then, otherwise, .. } => open.extend(then.iter().chain(otherwise)),
            StmtKind::Let(l) if !stmt.broken => {
                let PatternKind::Name(path) = &l.pattern.kind else {
                    continue;
                };
                let [name] = path.as_slice() else { continue };
                let ty = checked.types[file.0 as usize].ty(l.value.id);
                if name.name.starts_with('_')
                    || seen.contains(&name.span)
                    || !ty.is_some_and(|t| is_value(&checked.program, t))
                {
                    continue;
                }
                let (start, end) = removal(&source.text, stmt.span.start, stmt.span.end);
                let found = Diagnostic::warning(
                    UNUSED_LET.code,
                    name.span,
                    format!("`{}` is never used", name.name),
                )
                .with_hint(format!("prefix it with `_` (`_{}`) to keep it", name.name))
                .with_fix(Fix::replace(
                    format!("remove the `let {}`", name.name),
                    Span::new(source.id, start, end),
                    "",
                ));
                out.push((name.name.clone(), found));
            }
            _ => {}
        }
    }
    out.sort_by_key(|(_, d)| d.span);
    out
}

/// A value that only reading makes good for something. Instances, nets and facts are part of the design.
fn is_value(program: &Program, ty: &Ty) -> bool {
    match ty {
        Ty::Bool | Ty::Int | Ty::String | Ty::Date | Ty::Quantity(_) => true,
        Ty::Enum(..) => true,
        Ty::Struct(def, _) => !matches!(&program.stmt(*def).kind, StmtKind::Struct(s) if s.fact.is_some()),
        Ty::Choice(t) | Ty::Option(t) | Ty::List(t) | Ty::Set(t) | Ty::Map(_, t) => is_value(program, t),
        Ty::Tuple(items) => items.iter().all(|t| is_value(program, t)),
        _ => false,
    }
}

/// The range to delete for removing `[start, end)` from `text`: the whole line, line break included, when
/// nothing else stands on it; otherwise the range itself.
fn removal(text: &str, start: u32, end: u32) -> (u32, u32) {
    let (s, e) = (start as usize, end as usize);
    let (Some(before), Some(after)) = (text.get(..s), text.get(e..)) else {
        return (start, end);
    };
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let rest_len = after.find('\n').map_or(after.len(), |i| i + 1);
    let lead = before.get(line_start..).unwrap_or("");
    let tail = after.get(..rest_len).unwrap_or("");
    if lead.trim().is_empty() && tail.trim().is_empty() {
        let to_u32 = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        (to_u32(line_start), to_u32(e + rest_len))
    } else {
        (start, end)
    }
}
