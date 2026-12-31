//! The three-way merge on syntax trees (docs 12, "Merging on the syntax tree"): a pure function of three versions of a
//! project's files. The live session, the file system as a participant, undo and `zap merge` all use it.
//!
//! - Statements are identified by their key ([`outline::Key`]): a declaration by its name, a fact by its function and
//!   subject, anything else by its content. Independent statements merge, and so do different properties of one
//!   statement (an argument, a field, a clause). The same property changed twice is a [`Conflict`]; [`Prefer`] says
//!   whose text stands in the result, and the conflict carries all three.
//! - A rename on one side is followed by the other side's edits ([`rename`]).
//! - The grammar comes in through one trait on trees ([`outline::Grammar`]).
//! - A file with syntax errors, and one that is no Zap source, merges by line.
//! - A merge of sources that parse always parses. Text one side alone changed is taken byte for byte.

mod cut;
mod describe;
mod judge;
mod lines;
pub mod outline;
pub mod rename;
mod tree;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub use describe::describe;
pub use judge::{Choice, Unsettled};
pub use lines::edits;

use zap_base::diag::{FileId, Severity};
use zap_syntax::kind::CONTEXTUAL;
use zap_syntax::{SyntaxKind, SyntaxKind::*, SyntaxNode};

use cut::{Cut, Mark};
use judge::Judge;
use outline::{Grammar, Key, Node, Role, outline};
use rename::Rename;
use tree::{Merger, Part};

/// Files by project-relative path; a missing entry is a file that does not exist.
pub type Files = BTreeMap<String, Arc<str>>;

/// Whose text a conflict leaves in the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prefer {
    Ours,
    Theirs,
    /// What the base has: neither side counts as merged there. Git asks for this when it makes one base out of
    /// several; a side's text there would make the other side's look like the only change.
    Base,
}

/// A property both sides changed in different ways, or a part one side removed and the other changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub file: String,
    /// The statement by the names around it: `Main.r1`; empty for the file itself.
    pub path: String,
    /// The property of the statement: `arguments.package`, `at`; empty for the statement as a whole.
    pub property: String,
    /// The text in each version; `None` where the part does not exist.
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
}

/// The property of a conflict in a file that merges by line.
const LINE: &str = "line ";

impl Conflict {
    /// Between lines of a file without a tree.
    pub(crate) fn is_lines(&self) -> bool {
        self.path.is_empty() && self.property.starts_with(LINE)
    }

    /// Between the versions of a file as a whole.
    pub(crate) fn is_file(&self) -> bool {
        self.path.is_empty() && self.property.is_empty()
    }

    /// Whether both texts can stand, one after the other: two statements can, two values of one argument cannot.
    pub fn takes_both(&self) -> bool {
        let statement = !self.path.is_empty() && self.property.is_empty();
        self.ours.is_some() && self.theirs.is_some() && (statement || self.is_lines())
    }
}

/// A part that differs between two versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub file: String,
    /// As in [`Conflict`].
    pub path: String,
    pub property: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl Change {
    /// Whether the two change the same property in different ways, or one the whole of what the other changes a part of.
    pub fn collides(&self, other: &Change) -> bool {
        let within = |a: &str, b: &str, separator: char| {
            a == b || a.is_empty() || b.strip_prefix(a).is_some_and(|rest| rest.starts_with(separator))
        };
        let same_place = self.path == other.path
            && (within(&self.property, &other.property, '.') || within(&other.property, &self.property, '.'));
        // A statement that is removed or new as a whole covers what is in it.
        let covers = |outer: &Change, inner: &Change| {
            outer.property.is_empty()
                && !outer.path.is_empty()
                && inner
                    .path
                    .strip_prefix(&outer.path)
                    .is_some_and(|r| r.starts_with('.'))
        };
        self.file == other.file
            && (same_place || covers(self, other) || covers(other, self))
            && (&self.path, &self.property, &self.after) != (&other.path, &other.property, &other.after)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    pub files: Files,
    /// In file order, within a file in the order of the text.
    pub conflicts: Vec<Conflict>,
}

/// Merges what changed from `base` to `ours` and from `base` to `theirs`. `root` is the root component's name: the
/// statements outside every block of a layout or schematic file are about it.
pub fn merge(root: &str, base: &Files, ours: &Files, theirs: &Files, prefer: Prefer) -> Merged {
    preferring(root, None, &[], [base, ours, theirs], prefer)
}

/// [`merge`] where the renames that led from `base` to `ours` are known, step by step: [`Rename::follow`]. By the
/// texts alone an object that was renamed and changed besides looks like another one.
pub fn merge_after(
    root: &str,
    renames: &[Rename],
    [base, ours, theirs]: [&Files; 3],
    prefer: Prefer,
) -> Merged {
    preferring(root, None, renames, [base, ours, theirs], prefer)
}

/// [`merge`] of the file `path` alone, as Git asks for it. The other files only tell of renames that reach it.
pub fn merge_file(root: &str, path: &str, [base, ours, theirs]: [&Files; 3], prefer: Prefer) -> Merged {
    preferring(root, Some(path), &[], [base, ours, theirs], prefer)
}

fn preferring(
    root: &str,
    only: Option<&str>,
    known: &[Rename],
    versions: [&Files; 3],
    prefer: Prefer,
) -> Merged {
    let mut judge = Judge::preferring(prefer);
    let files = merge_in::<Zap>(root, only, known, versions, &mut judge);
    Merged {
        files,
        conflicts: judge.conflicts,
    }
}

/// The conflicts of a merge that waits for a person (one Git left open). As those of [`merge`], but a statement both
/// sides added under one name is a conflict as a whole: they are two objects, of which the person may keep both.
pub fn conflicts(root: &str, base: &Files, ours: &Files, theirs: &Files) -> Vec<Conflict> {
    let mut judge = Judge::asking(None);
    judged(root, [base, ours, theirs], &mut judge);
    judge.conflicts
}

/// Merges with one choice for each of the [`conflicts`], in their order.
pub fn settle(
    root: &str,
    base: &Files,
    ours: &Files,
    theirs: &Files,
    choices: &[Choice],
) -> Result<Files, Unsettled> {
    let mut judge = Judge::asking(Some(choices));
    let files = judged(root, [base, ours, theirs], &mut judge);
    if judge.conflicts.len() != choices.len() {
        return Err(Unsettled::Count {
            conflicts: judge.conflicts.len(),
            choices: choices.len(),
        });
    }
    match judge.problem {
        Some(problem) => Err(problem),
        None if !judge.broken.is_empty() => Err(Unsettled::Syntax(judge.broken)),
        None => Ok(files),
    }
}

fn judged(root: &str, versions: [&Files; 3], judge: &mut Judge<'_>) -> Files {
    merge_in::<Zap>(root, None, &[], versions, judge)
}

/// [`merge`] of one source file.
pub fn merge_text(base: &str, ours: &str, theirs: &str, prefer: Prefer) -> (String, Vec<Conflict>) {
    const FILE: &str = "main.zap";
    let one = |text: &str| Files::from([(FILE.to_owned(), Arc::from(text))]);
    let merged = merge("Main", &one(base), &one(ours), &one(theirs), prefer);
    let text = merged.files.get(FILE).map(|t| t.to_string()).unwrap_or_default();
    (text, merged.conflicts)
}

/// What differs between two versions of a project, property by property.
pub fn changes(before: &Files, after: &Files) -> Vec<Change> {
    changes_as::<Zap>(before, after)
}

/// What differs between two versions of a project, with the renames told as such.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Difference {
    pub renames: Vec<Rename>,
    /// The changes besides, as if `before` had the new names.
    pub changes: Vec<Change>,
}

/// [`changes`] with the renames found first. `root` as in [`merge`].
pub fn difference(root: &str, before: &Files, after: &Files) -> Difference {
    fn of<G: Grammar>(root: &str, before: &Files, after: &Files) -> Difference {
        let renames = renamed::<G>(before, after);
        let changes = changes_as::<G>(&rewrite::<G>(before, &renames, root, None), after);
        Difference { renames, changes }
    }
    of::<Zap>(root, before, after)
}

/// `ours` and `theirs`, the two results of a merge ([`Prefer`]), as one text with conflict markers of `size`
/// characters around the lines they differ in. `names` stand behind the markers.
pub fn marked([ours, theirs]: [&str; 2], [our, their]: [&str; 2], size: usize) -> String {
    let (a, b) = (lines::split(ours), lines::split(theirs));
    let mut out = String::new();
    let mut at = 0;
    let line = |c: char, name: &str| {
        let mark = c.to_string().repeat(size);
        format!("{mark} {name}").trim_end().to_owned() + "\n"
    };
    let push = |out: &mut String, lines: &[&str]| {
        out.extend(lines.iter().copied());
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    };
    for (x, y) in lines::hunks(&a, &b) {
        push(&mut out, &a[at..x.start]);
        out.push_str(&line('<', our));
        push(&mut out, &a[x.clone()]);
        out.push_str(&line('=', ""));
        push(&mut out, &b[y]);
        out.push_str(&line('>', their));
        at = x.end;
    }
    out.extend(a[at..].iter().copied());
    out
}
/// Whether `text` has no syntax errors. Files that are no Zap source always count as whole.
pub fn parses(path: &str, text: &str) -> bool {
    syntax_errors(path, text) == 0
}

pub fn syntax_errors(path: &str, text: &str) -> usize {
    if is_source(path) { Zap::parse(text).1 } else { 0 }
}
fn is_source(path: &str) -> bool {
    path.ends_with(".zap")
}

/// Whether statements at the top level of the file belong to the root component.
fn is_companion(path: &str) -> bool {
    path.ends_with(".pcb.zap") || path.ends_with(".sch.zap")
}

/// The paths two versions differ in.
fn differing<'a>(a: &'a Files, b: &'a Files) -> BTreeSet<&'a String> {
    a.keys()
        .chain(b.keys())
        .filter(|p| a.get(*p) != b.get(*p))
        .collect()
}

/// Versions of one source file and their outlines.
struct Versions<'a, const N: usize> {
    texts: [&'a str; N],
    /// What the outlines are of when the versions share much.
    cut: Option<Cut<'a, N>>,
    nodes: Vec<Node>,
}

impl<'a, const N: usize> Versions<'a, N> {
    /// `None` when a version has syntax errors.
    fn whole<G: Grammar>(texts: [&'a str; N]) -> Option<Versions<'a, N>> {
        let nodes = texts.iter().map(|t| outline::<G>(t)).collect::<Option<_>>()?;
        Some(Versions {
            texts,
            cut: None,
            nodes,
        })
    }

    /// Without what the versions share; `None` also when that is little.
    fn short<G: Grammar>(texts: [&'a str; N]) -> Option<Versions<'a, N>> {
        let cut = Cut::new::<G>(texts)?;
        let nodes = cut
            .views()
            .iter()
            .map(|t| outline::<G>(t))
            .collect::<Option<_>>()?;
        Some(Versions {
            texts,
            cut: Some(cut),
            nodes,
        })
    }

    fn new<G: Grammar>(texts: [&'a str; N]) -> Option<Versions<'a, N>> {
        Self::short::<G>(texts).or_else(|| Self::whole::<G>(texts))
    }

    fn parts(&self) -> [Part<'_>; N] {
        let texts = self.cut.as_ref().map_or(self.texts, Cut::views);
        std::array::from_fn(|i| Part {
            source: texts[i],
            node: &self.nodes[i],
        })
    }

    /// `text`, a part of a version, as it is in the whole file.
    fn restore(&self, text: Option<String>) -> Option<String> {
        match &self.cut {
            Some(cut) => text.map(|t| cut.part(t)),
            None => text,
        }
    }
}

fn changes_as<G: Grammar>(before: &Files, after: &Files) -> Vec<Change> {
    let mut out = Vec::new();
    for path in differing(before, after) {
        let (Some(old), Some(new)) = (before.get(path), after.get(path)) else {
            out.push(Change {
                file: path.clone(),
                path: String::new(),
                property: String::new(),
                before: before.get(path).map(|t| t.to_string()),
                after: after.get(path).map(|t| t.to_string()),
            });
            continue;
        };
        let trees = is_source(path).then(|| Versions::new::<G>([old, new])).flatten();
        if let Some(trees) = trees {
            let [a, b] = trees.parts();
            out.extend(tree::changes(a, b).into_iter().map(|c| Change {
                file: path.clone(),
                before: trees.restore(c.before),
                after: trees.restore(c.after),
                ..c
            }));
            continue;
        }
        let (a, b) = (lines::split(old), lines::split(new));
        out.extend(lines::hunks(&a, &b).into_iter().map(|(x, y)| Change {
            file: path.clone(),
            path: String::new(),
            property: format!("{LINE}{}", x.start + 1),
            before: Some(a[x].concat()),
            after: Some(b[y].concat()),
        }));
    }
    out
}

/// The renames from `before` to `after`, in all their files.
pub fn renames(before: &Files, after: &Files) -> Vec<Rename> {
    renamed::<Zap>(before, after)
}

/// `files` with `renames` applied to every reference. `root` as in [`merge`].
pub fn with_renames(root: &str, files: &Files, renames: &[Rename]) -> Files {
    rewrite::<Zap>(files, renames, root, None)
}
/// The renames of one side over all files. A file with syntax errors tells of none.
fn renamed<G: Grammar>(base: &Files, side: &Files) -> Vec<Rename> {
    let mut out: Vec<Rename> = differing(base, side)
        .into_iter()
        .filter(|p| is_source(p) && !is_companion(p))
        .filter_map(|p| Versions::new::<G>([base.get(p)?, side.get(p)?]))
        .flat_map(|versions| {
            let [b, s] = versions.parts();
            rename::renames(b.node, s.node)
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// `files`, or the one at `only`, with `renames` applied.
fn rewrite<G: Grammar>(files: &Files, renames: &[Rename], root: &str, only: Option<&str>) -> Files {
    let reached = |path: &str, text: &str| {
        is_source(path) && renames.iter().any(|r| text.contains(&r.old)) && G::parse(text).1 == 0
    };
    files
        .iter()
        .filter(|(path, _)| only.is_none_or(|only| only == *path))
        .map(|(path, text)| {
            let text = if reached(path, text) {
                Arc::from(rename::apply::<G>(
                    text,
                    renames,
                    is_companion(path).then_some(root),
                ))
            } else {
                text.clone()
            };
            (path.clone(), text)
        })
        .collect()
}

fn merge_in<G: Grammar>(
    root: &str,
    only: Option<&str>,
    known: &[Rename],
    [base, ours, theirs]: [&Files; 3],
    judge: &mut Judge<'_>,
) -> Files {
    // Files one side alone changed need no comparison, unless the other side's renames reach them.
    let (mut by_ours, mut by_theirs) = (renamed::<G>(base, ours), renamed::<G>(base, theirs));
    let is_known = |r: &Rename| {
        let same = |k: &Rename| k.scope == r.scope && (k.old == r.old || k.new == r.new);
        known.iter().any(same)
    };
    by_ours.retain(|r| !is_known(r));
    by_ours.extend_from_slice(known);
    // One object under two new names: the chosen one stands, and the texts of both sides follow it.
    let (mut fix_ours, mut fix_theirs) = (Vec::new(), Vec::new());
    let mut in_base: Vec<Rename> = Vec::new();
    for a in &by_ours {
        for b in by_theirs
            .iter()
            .filter(|b| (&b.scope, &b.old) == (&a.scope, &a.old) && b.new != a.new)
        {
            let conflict = Conflict {
                file: String::new(),
                path: a
                    .scope
                    .iter()
                    .chain([&a.old])
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("."),
                property: "name".to_owned(),
                base: Some(a.old.clone()),
                ours: Some(a.new.clone()),
                theirs: Some(b.new.clone()),
            };
            let name = judge.name(conflict, &a.new);
            let to = |old: &str| Rename {
                scope: a.scope.clone(),
                old: old.to_owned(),
                new: name.clone(),
            };
            in_base.push(to(&a.old));
            if a.new != name {
                fix_ours.push(to(&a.new));
            }
            if b.new != name {
                fix_theirs.push(to(&b.new));
            }
        }
    }
    let clashing = in_base.clone();
    let settled = |r: &Rename| clashing.iter().any(|c| c.scope == r.scope && c.old == r.old);
    // The name of the base may be the one that stands.
    in_base.retain(|r| r.old != r.new);
    by_ours.retain(|r| !settled(r));
    by_theirs.retain(|r| !settled(r));
    in_base.extend(by_ours.iter().chain(&by_theirs).cloned());
    in_base.sort();
    in_base.dedup();
    fix_ours.extend(by_theirs);
    fix_theirs.extend(by_ours);
    let base = &rewrite::<G>(base, &in_base, root, only);
    let ours = &rewrite::<G>(ours, &fix_ours, root, only);
    let theirs = &rewrite::<G>(theirs, &fix_theirs, root, only);

    let mut files = Files::new();
    let paths: BTreeSet<&String> = base.keys().chain(ours.keys()).chain(theirs.keys()).collect();
    for path in paths {
        let (b, o, t) = (base.get(path), ours.get(path), theirs.get(path));
        let text = if o == t || t == b {
            o.cloned()
        } else if o == b {
            t.cloned()
        } else if let (Some(o), Some(t)) = (o, t) {
            file::<G>(path, b.map(|b| &**b), o, t, judge).map(Arc::from)
        } else {
            // Removed by one side, changed by the other.
            let conflict = whole_file(path, b.map(|b| &**b), o.map(|o| &**o), t.map(|t| &**t));
            judge.settle(conflict, "").map(Arc::from)
        };
        if let Some(text) = text {
            files.insert(path.clone(), text);
        }
    }
    files
}

fn whole_file(path: &str, base: Option<&str>, ours: Option<&str>, theirs: Option<&str>) -> Conflict {
    Conflict {
        file: path.to_owned(),
        path: String::new(),
        property: String::new(),
        base: base.map(str::to_owned),
        ours: ours.map(str::to_owned),
        theirs: theirs.map(str::to_owned),
    }
}
/// One file both sides have in different texts; `None` when it was chosen to go.
fn file<G: Grammar>(
    path: &str,
    base: Option<&str>,
    ours: &str,
    theirs: &str,
    judge: &mut Judge<'_>,
) -> Option<String> {
    let from = judge.conflicts.len();
    let found = match base {
        _ if !is_source(path) => ByTree::Unparsed,
        Some(base) => by_tree::<G, 3>([base, ours, theirs], judge),
        None => by_tree::<G, 2>([ours, theirs], judge),
    };
    for conflict in judge.conflicts.iter_mut().skip(from) {
        path.clone_into(&mut conflict.file);
    }
    match found {
        ByTree::Merged(text) => Some(text),
        ByTree::Broken => {
            judge.broken.push(path.to_owned());
            None
        }
        // Parts that fit each version but not each other: nobody's text is mixed then.
        ByTree::Unfit => judge.settle(whole_file(path, base, Some(ours), Some(theirs)), ""),
        ByTree::Unparsed => Some(lines::merge(base.unwrap_or(""), ours, theirs, &mut |clash| {
            let conflict = Conflict {
                file: path.to_owned(),
                path: String::new(),
                property: format!("{LINE}{}", clash.line),
                base: Some(clash.base),
                ours: Some(clash.ours),
                theirs: Some(clash.theirs),
            };
            judge.settle(conflict, "").unwrap_or_default()
        })),
    }
}

/// What became of a merge on the trees.
enum ByTree {
    Merged(String),
    /// A version has syntax errors.
    Unparsed,
    /// The result would have.
    Unfit,
    /// The result has them with what a person chose.
    Broken,
}

/// The merge on the trees of `[base, ours, theirs]`, or of `[ours, theirs]` without a base.
fn by_tree<G: Grammar, const N: usize>(texts: [&str; N], judge: &mut Judge<'_>) -> ByTree {
    let merge = |versions: &Versions<'_, N>, judge: &mut Judge<'_>| {
        let from = judge.conflicts.len();
        let parts = versions.parts();
        let [base @ .., ours, theirs] = parts.as_slice() else {
            return None;
        };
        let text = Merger::new(judge).part(base.first().copied(), *ours, *theirs)?;
        for conflict in judge.conflicts.iter_mut().skip(from) {
            for version in [&mut conflict.base, &mut conflict.ours, &mut conflict.theirs] {
                *version = versions.restore(version.take());
            }
        }
        if G::parse(&text).1 != 0 {
            return None;
        }
        match &versions.cut {
            Some(cut) => cut.whole(&text),
            None => Some(text),
        }
    };
    // A person sees whole statements and writes them: nothing may be left out of the texts they choose from.
    let short = (!judge.by_statement)
        .then(|| Versions::short::<G>(texts))
        .flatten();
    if let Some(short) = short {
        let mut plain = judge.plain();
        if let Some(text) = merge(&short, &mut plain) {
            judge.conflicts.append(&mut plain.conflicts);
            return ByTree::Merged(text);
        }
    }
    let Some(whole) = Versions::whole::<G>(texts) else {
        return ByTree::Unparsed;
    };
    // Without anybody's choices first: whether the file merges by parts must not depend on them.
    let mut plain = judge.plain();
    let Some(text) = merge(&whole, &mut plain) else {
        return ByTree::Unfit;
    };
    if !judge.is_choosing() {
        judge.conflicts.append(&mut plain.conflicts);
        return ByTree::Merged(text);
    }
    merge(&whole, judge).map_or(ByTree::Broken, ByTree::Merged)
}

/// The language as the merge sees it.
#[derive(Debug)]
pub enum Zap {}

impl Grammar for Zap {
    type Tree = zap_syntax::Zap;

    fn parse(text: &str) -> (SyntaxNode, usize) {
        let parse = zap_syntax::parse(FileId(0), text);
        let errors = parse
            .diagnostics()
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count();
        (parse.syntax(), errors)
    }

    fn marks(text: &str, token: &mut dyn FnMut(Mark, usize)) {
        for t in &zap_syntax::lexer::lex(text).0 {
            let mark = match t.kind {
                WHITESPACE => Mark::Space,
                COMMENT | DOC_COMMENT => Mark::Comment,
                L_BRACE | L_PAREN | L_BRACK => Mark::Open,
                R_BRACE | R_PAREN | R_BRACK => Mark::Close,
                NUMBER | QUANTITY | DATE | STRING | STRING_END => Mark::Literal,
                IDENT => {
                    let plain = !CONTEXTUAL.contains(&t.text(text));
                    Mark::Word {
                        begins: plain,
                        ends: plain,
                    }
                }
                TRUE_KW | FALSE_KW | NC_KW => Mark::Word {
                    begins: false,
                    ends: true,
                },
                USE_KW | LET_KW | PORT_KW | NET_KW | CONNECT_KW | ASSERT_KW | WHEN_KW | DEFAULT_KW
                | OVERRIDE_KW | TRANSFORM_KW | MOVED_KW | GEN_KW | FN_KW | STRUCT_KW | ENUM_KW
                | INTERFACE_KW | CONNECTION_KW | MEANING_KW | TYPE_KW => Mark::Word {
                    begins: true,
                    ends: false,
                },
                _ => Mark::Other,
            };
            token(mark, t.start as usize);
        }
    }
    fn role(kind: SyntaxKind) -> Role {
        match kind {
            WHITESPACE => Role::Space,
            COMMENT | DOC_COMMENT => Role::Comment,
            COMMA | SEMI => Role::Separator,
            L_BRACE | R_BRACE | L_PAREN | R_PAREN | L_BRACK | R_BRACK => Role::Bracket,
            COLON => Role::Colon,
            EQ => Role::Equal,
            DOT | COLON2 | HASH => Role::Access,
            kind if kind.is_word() => Role::Word,
            SOURCE_FILE | BLOCK | TABLE | MEANING_BODY => Role::Body,
            ARG_LIST | RECORD | PARAM_LIST | FIELD_LIST | VARIANT_LIST | MEMBER_LIST | USE_LIST => Role::List,
            ARG | RECORD_ENTRY => Role::Item,
            CALL_EXPR | RECORD_EXPR | WITH_EXPR => Role::Wrap,
            EXTERN => Role::Statement(Key::Container),
            MODULE | INTERFACE | CONNECTION | ENUM | STRUCT | FN | MEANING | KIND_DECL => {
                Role::Statement(Key::Container)
            }
            LET | PORT | NET | TYPE_ALIAS | DIM | UNIT | PREFIXES | PARAM | FIELD_DEF | VARIANT
            | MEMBER_DEF | MEANING_MEMBER | OUT => Role::Statement(Key::Name),
            OVERRIDE | DEFAULT | TRANSFORM => Role::Statement(Key::Subject),
            WHEN | IF | FOR | GEN | WITH => Role::Statement(Key::Header),
            RELATION | ENTRY | TEXT_ENTRY => Role::Statement(Key::Left),
            EXPR_STMT => Role::Statement(Key::Fact),
            ERROR => Role::Error,
            _ => Role::Value,
        }
    }

    fn label(node: &SyntaxNode) -> Option<String> {
        let name = match node.kind() {
            ARG_LIST => "arguments",
            PARAM_LIST => "parameters",
            RECORD | FIELD_LIST => "fields",
            VARIANT_LIST => "variants",
            MEMBER_LIST => "members",
            USE_LIST => "names",
            // A field without a value stands for the name in scope.
            RECORD_ENTRY => "field",
            IS_CLAUSE => "is",
            CAN_CLAUSE => "can",
            FOR_CLAUSE => "for",
            FROM_CLAUSE => "from",
            EXTENDS_CLAUSE => "extends",
            TITLE_CLAUSE => "title",
            FACETS_CLAUSE => "facets",
            THROUGH_CLAUSE => "through",
            RET_TYPE => "result",
            _ => return None,
        };
        Some(name.to_owned())
    }

    fn starts_property(word: &str) -> bool {
        matches!(word, "where" | "offset" | "prefixes")
    }

    fn qualifier(node: &SyntaxNode) -> Option<String> {
        // `default R(..) where c`: one per condition.
        (node.kind() == DEFAULT)
            .then(|| node.children().nth(1))
            .flatten()
            .map(|c| format!("where {}", c.text()))
    }

    fn is_moved(kind: SyntaxKind) -> bool {
        kind == MOVED
    }

    fn identity(element: &SyntaxNode) -> Option<String> {
        let arguments = element.children().find(|c| c.kind() == ARG_LIST)?;
        arguments.children().find_map(|argument| {
            let text = argument.text().to_string();
            let (name, value) = text.split_once(':')?;
            let id = value.trim().strip_prefix('"')?.strip_suffix('"')?;
            (name.trim() == "id").then(|| id.to_owned())
        })
    }
}
