//! The language queries of editors over a checked program, as plain data: what is under the cursor ([`hover`]), where it is
//! declared ([`definition`]) and used ([`references`]), the outline of a file ([`document_symbols`]) and what may be typed
//! at a position ([`completions`]).
//!
//! Names come from [`tokens`](super::tokens), which knows what each one refers to; what a declaration says comes from
//! the outline of its file. Places are byte offsets.

use std::collections::BTreeMap;

use zap_base::diag::{FileId, Span};
use zap_syntax::ast::{Body, Ident, MeaningMember, ModuleBody, Param, Pattern, Stmt, StmtKind, VariantData};
use zap_syntax::lexer::split_quantity;
use zap_syntax::{SyntaxKind, parse};

use super::program::bound_names;
use super::tokens::{self, Link, Reading};
use super::{Checked, DefId, DefKind, Facet, FileIx, Found, Import, ParamSig, SourceFile, Space, Ty};
use snippets::Spot;

mod snippets;

#[cfg(test)]
mod tests;

/// What a symbol or a completion candidate is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemKind {
    Component,
    Interface,
    Connection,
    Struct,
    Enum,
    Variant,
    Dim,
    Unit,
    Prefixes,
    Let,
    Meaning,
    /// A function or another top-level declaration.
    Other,
    Param,
    Port,
    Field,
    /// A net, local `let`, loop index or pattern binding.
    Variable,
    Keyword,
    /// The outline of a declaration or a statement; its label is no name.
    Form,
}

/// What the cursor is on: the code lines (signatures, types) and the notes (documentation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverInfo {
    /// The name or expression described.
    pub span: Span,
    pub code: Vec<String>,
    pub notes: Vec<String>,
}

impl HoverInfo {
    /// The code as a `zap` block, then the notes as paragraphs.
    pub fn markdown(&self) -> String {
        let mut text = format!("```zap\n{}\n```", self.code.join("\n"));
        for note in &self.notes {
            text.push_str("\n\n");
            text.push_str(note);
        }
        text
    }
}

/// One entry of a file's outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub detail: Option<String>,
    pub kind: ItemKind,
    /// The whole declaration.
    pub span: Span,
    /// The name.
    pub selection: Span,
    pub children: Vec<Symbol>,
}

/// A completion candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub label: String,
    pub kind: ItemKind,
    pub detail: Option<String>,
    /// The text the candidate replaces (a unit suffix after a number); `None`: the word at the cursor.
    pub replace: Option<Span>,
    /// What to insert instead of the label, in the snippet syntax of the language server protocol. A client without
    /// snippets inserts the label, and leaves out an [`ItemKind::Form`].
    pub snippet: Option<String>,
}
fn index_of(checked: &Checked, file: FileId) -> Option<FileIx> {
    let program = &checked.program;
    program.file_ixs().find(|ix| program.file(*ix).id == file)
}

/// The source at `span`, on one line.
fn text(source: &SourceFile, span: Span) -> String {
    let text = source.text.get(span.start as usize..span.end as usize);
    let words: Vec<&str> = text.unwrap_or("").split_whitespace().collect();
    words.join(" ")
}

// ---- what a file declares -----------------------------------------------------------------------------------------

/// A declaration with what stands inside it.
struct Item {
    name: String,
    kind: ItemKind,
    /// The name.
    at: Span,
    /// The whole declaration.
    span: Span,
    /// As it is shown on hovering.
    code: String,
    detail: Option<String>,
    doc: Option<String>,
    ty: Option<Ty>,
    /// The statement outside of which the name is not known; `None` for a name of the declaration around it.
    within: Option<Span>,
    children: Vec<Item>,
}

struct Outline<'a> {
    checked: &'a Checked,
    ix: FileIx,
    source: &'a SourceFile,
    /// The types of ports, nets, outs, parameters and fields by the span of their names.
    declared: BTreeMap<Span, Ty>,
}

impl<'a> Outline<'a> {
    fn new(checked: &'a Checked, ix: FileIx) -> Outline<'a> {
        let mut outline = Outline {
            checked,
            ix,
            source: checked.program.file(ix),
            declared: BTreeMap::new(),
        };
        outline.read_types();
        outline
    }

    fn items(checked: &'a Checked, ix: FileIx) -> Vec<Item> {
        let outline = Outline::new(checked, ix);
        let mut out = Vec::new();
        let source = outline.source;
        outline.stmts(&source.ast.stmts, None, source.facet.is_none(), &mut out);
        out
    }

    /// The names of the arms and lambdas around `offset`, the nearest last.
    fn bound_around(&self, offset: u32) -> Vec<Item> {
        // What is being typed there, `one.` or nothing behind `=>`, may not be part of the tree yet.
        let before = self.source.text.get(..offset as usize).unwrap_or("");
        let before = before.trim_end_matches(|c: char| is_word(c) || c == '.');
        let from = before.trim_end_matches([' ', '\t']).len();
        let around = |s: Span| s.start <= offset && from <= s.end as usize;
        let reading = tokens::read(self.checked, self.ix);
        // The checker notes the type of a value, not of the name it is bound to: a use has it.
        let ty = |name: &Ident| {
            let mut uses = reading.links.values().filter(|link| link.to == name.span);
            uses.find_map(|link| link.ty.clone().filter(|t| *t != Ty::Error))
        };
        let mut out = Vec::new();
        for scope in reading.scopes.iter().filter(|s| around(s.within)) {
            let within = Some(scope.within);
            out.extend(scope.names.iter().map(|bound| {
                let name = &bound.name;
                let item = self.typed("", name, ItemKind::Variable, name.span, None, ty(name));
                match bound.ty {
                    Some(written) => Item {
                        within,
                        kind: ItemKind::Param,
                        code: format!("{}: {}", name.name, text(self.source, written.span)),
                        ..item
                    },
                    None => Item { within, ..item },
                }
            }));
            if let Body::Block(stmts) = scope.body {
                self.stmts(stmts, within, false, &mut out);
            }
        }
        out.retain(|item| item.within.is_none_or(around));
        out
    }

    fn read_types(&mut self) {
        let signatures = &self.checked.signatures;
        let file = self.source.id;
        let mut add = |span: Span, ty: &Ty| {
            if span.file == file && *ty != Ty::Error {
                self.declared.insert(span, ty.clone());
            }
        };
        let mut params: Vec<&ParamSig> = Vec::new();
        for sig in signatures.modules.values() {
            params.extend(&sig.params);
            let members = sig.ports.iter().chain(&sig.nets).chain(&sig.outs);
            members.for_each(|m| add(m.span, &m.ty));
        }
        for sig in signatures.interfaces.values() {
            params.extend(&sig.params);
            let members = sig.members.iter().chain(&sig.fields);
            members.for_each(|m| add(m.span, &m.ty));
        }
        params.extend(signatures.functions.values().flat_map(|f| &f.params));
        params.extend(signatures.structs.values().flat_map(|s| &s.fields));
        let variants = signatures.enums.values().flat_map(|(_, v)| v.iter());
        params.extend(variants.flat_map(|v| &v.data));
        params.iter().for_each(|p| add(p.span, &p.ty));
        for (def, ty) in &signatures.values {
            add(self.checked.program.def(*def).span, ty);
        }
    }

    /// `word name: type`, where the type is known.
    fn member(&self, word: &str, name: &Ident, kind: ItemKind, span: Span, doc: Option<&String>) -> Item {
        let ty = self.declared.get(&name.span).cloned();
        self.typed(word, name, kind, span, doc, ty)
    }

    fn typed(
        &self,
        word: &str,
        name: &Ident,
        kind: ItemKind,
        span: Span,
        doc: Option<&String>,
        ty: Option<Ty>,
    ) -> Item {
        let detail = ty.as_ref().map(|t| t.show(&self.checked.program));
        let mut code = [word, name.name.as_str()].join(" ").trim_start().to_owned();
        if let Some(ty) = &detail {
            code.push_str(": ");
            code.push_str(ty);
        }
        Item {
            name: name.name.clone(),
            kind,
            at: name.span,
            span,
            code,
            detail,
            doc: doc.cloned(),
            ty,
            within: None,
            children: Vec::new(),
        }
    }

    fn declaration(&self, stmt: &Stmt, name: &Ident, kind: ItemKind, children: Vec<Item>) -> Item {
        let code = signature(self.source, stmt);
        Item {
            name: name.name.clone(),
            kind,
            at: name.span,
            span: stmt.span,
            detail: Some(code.clone()),
            code,
            doc: stmt.doc.clone(),
            ty: None,
            within: None,
            children,
        }
    }

    fn params(&self, params: &[Param], kind: ItemKind) -> Vec<Item> {
        let named = params.iter().filter_map(|p| Some((p, p.name.as_ref()?)));
        named
            .map(|(p, name)| Item {
                code: text(self.source, p.span),
                ..self.member("", name, kind, p.span, p.doc.as_ref())
            })
            .collect()
    }

    fn meaning(&self, members: &[MeaningMember]) -> Vec<Item> {
        let member = |m: &MeaningMember| Item {
            children: self.meaning(&m.members),
            ..self.member("", &m.name, ItemKind::Field, m.name.span, None)
        };
        members.iter().map(member).collect()
    }

    /// The names a pattern binds, known inside of `within`.
    fn bound(&self, pattern: &Pattern, ty: Option<&Ty>, stmt: &Stmt, within: Option<Span>) -> Vec<Item> {
        let mut names = Vec::new();
        bound_names(pattern, &mut names);
        let whole = matches!(names.as_slice(), [one] if one.span == pattern.span);
        let ty = ty.filter(|t| whole && **t != Ty::Error);
        names
            .iter()
            .map(|name| Item {
                within,
                ..self.typed(
                    "let",
                    name,
                    ItemKind::Variable,
                    stmt.span,
                    stmt.doc.as_ref(),
                    ty.cloned(),
                )
            })
            .collect()
    }

    fn stmts(&self, stmts: &[Stmt], within: Option<Span>, top: bool, out: &mut Vec<Item>) {
        for stmt in stmts {
            self.stmt(stmt, within, top, out);
        }
    }

    fn stmt(&self, stmt: &Stmt, within: Option<Span>, top: bool, out: &mut Vec<Item>) {
        let doc = stmt.doc.as_ref();
        let types = &self.checked.types[self.ix.0 as usize];
        let local = |item: Item| Item { within, ..item };
        let inner = |stmts: &[Stmt], within: Option<Span>, mut children: Vec<Item>| {
            self.stmts(stmts, within, false, &mut children);
            children
        };
        let item = match &stmt.kind {
            StmtKind::Module(m) => {
                let params = self.params(m.params.as_deref().unwrap_or(&[]), ItemKind::Param);
                let children = inner(m.body.stmts(), None, params);
                self.declaration(stmt, &m.name, ItemKind::Component, children)
            }
            StmtKind::Struct(s) => {
                let fields = self.params(&s.fields, ItemKind::Field);
                self.declaration(stmt, &s.name, ItemKind::Struct, fields)
            }
            StmtKind::Enum(e) => {
                let variants = e.variants.iter().map(|v| {
                    let data = match &v.data {
                        VariantData::None => Vec::new(),
                        VariantData::Call(data) | VariantData::Record(data) => {
                            self.params(data, ItemKind::Field)
                        }
                    };
                    let shown: Vec<&str> = data.iter().map(|d| d.code.as_str()).collect();
                    let mut code = format!("{}::{}", e.name.name, v.name.name);
                    if !shown.is_empty() {
                        code.push_str(&format!("({})", shown.join(", ")));
                    }
                    Item {
                        code,
                        children: data,
                        ..self.typed("", &v.name, ItemKind::Variant, v.name.span, v.doc.as_ref(), None)
                    }
                });
                self.declaration(stmt, &e.name, ItemKind::Enum, variants.collect())
            }
            StmtKind::Interface(i) => {
                let mut children = self.params(&i.params, ItemKind::Param);
                let nets = i.nets.iter();
                children.extend(
                    nets.map(|n| self.member("net", &n.name, ItemKind::Port, n.name.span, n.doc.as_ref())),
                );
                children.extend(i.members.iter().map(|m| {
                    let (word, kind) = match m.is_field {
                        true => ("field", ItemKind::Field),
                        false => ("", ItemKind::Port),
                    };
                    self.member(word, &m.name, kind, m.name.span, m.doc.as_ref())
                }));
                children.sort_by_key(|c| c.at.start);
                self.declaration(stmt, &i.name, ItemKind::Interface, children)
            }
            StmtKind::Connection(c) => {
                let field = |f: &zap_syntax::ast::ConnectionField| {
                    self.member("field", &f.name, ItemKind::Field, f.name.span, f.doc.as_ref())
                };
                let fields = c.fields.iter().map(field).collect();
                self.declaration(stmt, &c.name, ItemKind::Connection, fields)
            }
            StmtKind::Meaning(m) => {
                let mut children = self.params(&m.params, ItemKind::Param);
                children.extend(self.meaning(&m.members));
                self.declaration(stmt, &m.name, ItemKind::Meaning, inner(&m.body, None, children))
            }
            StmtKind::Fn(f) => {
                let params = self.params(&f.params, ItemKind::Param).into_iter();
                let scope = Some(stmt.span);
                let params = params.map(|p| Item { within: scope, ..p }).collect();
                let body = f.body.as_deref().unwrap_or(&[]);
                self.declaration(stmt, &f.name, ItemKind::Other, inner(body, scope, params))
            }
            StmtKind::Kind(k) => self.declaration(stmt, &k.name, ItemKind::Other, Vec::new()),
            StmtKind::Alias(a) => self.declaration(stmt, &a.name, ItemKind::Struct, Vec::new()),
            StmtKind::Dim { name, .. } => self.declaration(stmt, name, ItemKind::Dim, Vec::new()),
            StmtKind::Unit(u) => self.declaration(stmt, &u.name, ItemKind::Unit, Vec::new()),
            StmtKind::Prefixes { name, .. } => self.declaration(stmt, name, ItemKind::Prefixes, Vec::new()),
            StmtKind::Port(p) => local(self.member("port", &p.name, ItemKind::Port, stmt.span, doc)),
            StmtKind::Net(n) => {
                let doc = n.doc.as_ref().or(doc);
                local(self.member("net", &n.name, ItemKind::Variable, stmt.span, doc))
            }
            StmtKind::Out(o) => local(self.member("out", &o.name, ItemKind::Field, stmt.span, doc)),
            StmtKind::Let(l) => {
                let bound = self.bound(&l.pattern, types.ty(l.value.id), stmt, within);
                out.extend(bound.into_iter().map(|item| match top {
                    true => Item {
                        kind: ItemKind::Let,
                        ..item
                    },
                    false => item,
                }));
                return;
            }
            StmtKind::With { name, value, body } => {
                let scope = body.as_ref().map(|_| stmt.span).or(within);
                let ty = types.ty(value.id).cloned();
                out.push(Item {
                    within: scope,
                    ..self.typed("with", name, ItemKind::Variable, stmt.span, doc, ty)
                });
                return self.stmts(body.as_deref().unwrap_or(&[]), within, false, out);
            }
            StmtKind::For { bindings, body } => {
                for b in bindings {
                    let ty = types.ty(b.over.id).and_then(Ty::element);
                    out.extend(self.bound(&b.pattern, ty, stmt, Some(stmt.span)));
                }
                return self.stmts(body, within, false, out);
            }
            StmtKind::When { body, .. } | StmtKind::Gen(body) => return self.stmts(body, within, false, out),
            StmtKind::If { then, otherwise, .. } => {
                self.stmts(then, within, false, out);
                return self.stmts(otherwise, within, false, out);
            }
            _ => return,
        };
        out.push(item);
    }
}

/// The head of a declaration as it is written: its parameters with their defaults, no body.
fn signature(source: &SourceFile, stmt: &Stmt) -> String {
    let list = |params: &[Param]| {
        let params: Vec<String> = params.iter().map(|p| text(source, p.span)).collect();
        params.join(", ")
    };
    let generics = |names: &[Ident]| {
        let names: Vec<&str> = names.iter().map(|n| n.name.as_str()).collect();
        match names.is_empty() {
            true => String::new(),
            false => format!("<{}>", names.join(", ")),
        }
    };
    match &stmt.kind {
        StmtKind::Module(m) => {
            let external = if m.external { "extern " } else { "" };
            let mut out = format!("{external}{} {}", m.kind.name, m.name.name);
            if let Some(params) = &m.params {
                out.push_str(&format!("({})", list(params)));
            }
            if let Some(base) = &m.extends {
                out.push_str(&format!(" extends {}", text(source, base.span)));
            }
            if let ModuleBody::Derived(from) = &m.body {
                out.push_str(&format!(" = {}", text(source, from.span)));
            }
            out
        }
        StmtKind::Struct(s) => {
            let fact = s.fact.as_ref().map(|f| format!("fact({}) ", f.name));
            let (name, generics) = (&s.name.name, generics(&s.generics));
            let fields = list(&s.fields);
            format!(
                "{}struct {name}{generics} {{ {fields} }}",
                fact.unwrap_or_default()
            )
        }
        StmtKind::Enum(e) => {
            let variants: Vec<&str> = e.variants.iter().map(|v| v.name.name.as_str()).collect();
            let (name, generics) = (&e.name.name, generics(&e.generics));
            format!("enum {name}{generics} {{ {} }}", variants.join(", "))
        }
        StmtKind::Alias(a) => {
            let (name, generics) = (&a.name.name, generics(&a.generics));
            format!("type {name}{generics} = {}", text(source, a.ty.span))
        }
        StmtKind::Interface(i) => match i.params.as_slice() {
            [] => format!("interface {}", i.name.name),
            params => format!("interface {}({})", i.name.name, list(params)),
        },
        StmtKind::Connection(c) => format!("connection {}", c.name.name),
        StmtKind::Meaning(m) => match m.params.as_slice() {
            [] => format!("meaning {}", m.name.name),
            params => format!("meaning {}({})", m.name.name, list(params)),
        },
        StmtKind::Fn(f) => {
            let external = if f.external { "extern " } else { "" };
            let (name, generics) = (&f.name.name, generics(&f.generics));
            let mut out = format!("{external}fn {name}{generics}({})", list(&f.params));
            if let Some(result) = &f.result {
                out.push_str(&format!(" -> {}", text(source, result.span)));
            }
            out
        }
        StmtKind::Kind(k) => format!("kind {}", k.name.name),
        // One line each.
        _ => text(source, stmt.span),
    }
}

/// The declaration whose name is at `name`.
fn declaration(checked: &Checked, name: Span) -> Option<Item> {
    fn find(items: Vec<Item>, name: Span) -> Option<Item> {
        items.into_iter().find_map(|item| {
            if item.at == name {
                return Some(item);
            }
            find(item.children, name)
        })
    }
    find(Outline::items(checked, index_of(checked, name.file)?), name)
}

// ---- hover, definition, references --------------------------------------------------------------------------------

/// The linked name at `offset`; the one that starts there before the one that ends there.
fn link_at<'a>(reading: &'a Reading<'_>, offset: u32) -> Option<(Span, &'a Link)> {
    let touches = |s: &Span| s.start <= offset && offset <= s.end;
    let mut at = reading.links.iter().filter(|(s, _)| touches(s));
    at.next_back().map(|(span, link)| (*span, link))
}

/// What the name under the cursor declares or refers to, else the type of the expression there.
pub fn hover(checked: &Checked, file: FileId, offset: u32) -> Option<HoverInfo> {
    let ix = index_of(checked, file)?;
    let program = &checked.program;
    let reading = tokens::read(checked, ix);
    if let Some((span, link)) = link_at(&reading, offset) {
        let name = text(program.file(ix), span);
        let used = link.ty.as_ref().filter(|t| **t != Ty::Error);
        let used = used.map(|t| format!("{name}: {}", t.show(program)));
        return match declaration(checked, link.to) {
            Some(item) => {
                // A use can say more than the declaration: the type of `r.value`, of a name bound by a pattern.
                let more = used.filter(|_| item.ty.is_none() && item.kind == ItemKind::Variable);
                Some(HoverInfo {
                    span,
                    code: vec![more.unwrap_or(item.code)],
                    notes: item.doc.into_iter().collect(),
                })
            }
            None => used.map(|code| HoverInfo {
                span,
                code: vec![code],
                notes: Vec::new(),
            }),
        };
    }
    let source = program.file(ix);
    let tree = parse(source.id, &source.text).syntax();
    let token = tree.token_at_offset(offset.min(tree.text_range().end().into()).into());
    token.right_biased().filter(|t| !t.kind().is_trivia())?;
    let types = &checked.types[ix.0 as usize];
    let around = reading.exprs.iter();
    let (span, ty) = around
        .filter(|(s, _)| s.start <= offset && offset < s.end)
        .filter_map(|(s, id)| Some((*s, types.ty(*id).filter(|t| **t != Ty::Error)?)))
        .min_by_key(|(s, _)| s.end - s.start)?;
    Some(HoverInfo {
        span,
        code: vec![ty.show(program)],
        notes: Vec::new(),
    })
}

/// Where the name under the cursor is declared: the name in the declaration.
pub fn definition(checked: &Checked, file: FileId, offset: u32) -> Option<Span> {
    let reading = tokens::read(checked, index_of(checked, file)?);
    link_at(&reading, offset).map(|(_, link)| link.to)
}

/// Every use of what the cursor is on in the files of the program, in file and offset order; with
/// `include_declaration` the declaring name first.
pub fn references(checked: &Checked, file: FileId, offset: u32, include_declaration: bool) -> Vec<Span> {
    let program = &checked.program;
    let Some(target) = definition(checked, file, offset) else {
        return Vec::new();
    };
    let Some(home) = index_of(checked, target.file) else {
        return Vec::new();
    };
    let name = text(program.file(home), target);
    let mut uses: Vec<Span> = Vec::new();
    for ix in program.file_ixs() {
        // Reading a file costs a parse, and most of std does not have the name.
        if program.file(ix).text.contains(&name) {
            let links = tokens::read(checked, ix).links.into_iter();
            uses.extend(
                links
                    .filter(|(at, l)| l.to == target && *at != target)
                    .map(|(at, _)| at),
            );
        }
    }
    uses.sort_by_key(|s| (s.file, s.start, s.end));
    if include_declaration {
        uses.insert(0, target);
    }
    uses
}

// ---- outline ------------------------------------------------------------------------------------------------------

/// The declarations of `file` with their members, in source order.
pub fn document_symbols(checked: &Checked, file: FileId) -> Vec<Symbol> {
    fn symbols(items: Vec<Item>) -> Vec<Symbol> {
        let outer = items.into_iter().filter(|i| i.within.is_none());
        outer
            .map(|i| Symbol {
                name: i.name,
                detail: i.detail,
                kind: i.kind,
                span: i.span,
                selection: i.at,
                children: symbols(i.children),
            })
            .collect()
    }
    index_of(checked, file).map_or_else(Vec::new, |ix| symbols(Outline::items(checked, ix)))
}

// ---- completion ---------------------------------------------------------------------------------------------------

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The part of `text` before its last word, and that word.
fn split_word(text: &str) -> (&str, &str) {
    let at = text.trim_end_matches(is_word).len();
    text.split_at(at)
}

/// `a, b, c` of a text that ends in `a.b[0].c`; `None` if something else than names stands before a dot.
fn chain(mut text: &str) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    loop {
        while text.ends_with(']') {
            let mut depth = 0_usize;
            let open = text.char_indices().rev().find(|(_, c)| {
                match c {
                    ']' => depth += 1,
                    '[' => depth -= 1,
                    _ => {}
                }
                depth == 0
            });
            text = &text[..open?.0];
        }
        let (before, word) = split_word(text);
        if word.is_empty() {
            return None;
        }
        out.push(word);
        match before.strip_suffix('.') {
            Some(rest) => text = rest,
            None => break,
        }
    }
    out.reverse();
    Some(out)
}

struct Place<'a> {
    checked: &'a Checked,
    ix: FileIx,
    implied: Vec<FileIx>,
    /// The names of the declaration around the cursor, the nearest last.
    locals: Vec<Item>,
    /// In the body of a declaration, or in a facet file, which is one.
    is_inside: bool,
}

impl<'a> Place<'a> {
    fn new(checked: &'a Checked, ix: FileIx, offset: u32) -> Place<'a> {
        let program = &checked.program;
        let source = program.file(ix);
        // The names of a module are in several files.
        let touches = |s: Span| s.file == source.id && s.start <= offset && offset <= s.end;
        let mut locals = Vec::new();
        let mut implied = Vec::new();
        let mut is_inside = source.facet.is_some();

        if let Some((facet, _)) = source.facet {
            implied = program.implied([facet]);
            if let Some(module) = checked.signatures.facet_modules.get(&ix) {
                locals.extend(
                    declaration(checked, program.def(*module).span).map_or(Vec::new(), |m| m.children),
                );
            }
            locals.extend(Outline::items(checked, ix));
        } else if let Some(item) = Outline::items(checked, ix).into_iter().find(|i| touches(i.span)) {
            let def = program.def_ids().find(|d| program.def(*d).span == item.at);
            is_inside = item.span.start < offset && offset < item.span.end;

            if let Some(sig) = def.and_then(|d| checked.signatures.modules.get(&d))
                && sig.single_file()
            {
                implied = program.implied(Facet::ALL.into_iter().filter(|f| sig.has_facet(f.name())));
            }
            // The fields of a struct and the variants of an enum are no names inside of it.
            if !matches!(
                item.kind,
                ItemKind::Struct | ItemKind::Enum | ItemKind::Connection
            ) {
                locals = item.children;
            }
        }
        locals.retain(|l| l.within.is_none_or(touches));
        locals.extend(Outline::new(checked, ix).bound_around(offset));
        Place {
            checked,
            ix,
            implied,
            locals,
            is_inside,
        }
    }

    fn def(&self, def: DefId) -> Completion {
        let program = &self.checked.program;
        let (d, stmt) = (program.def(def), program.stmt(def));
        let kind = match d.kind {
            DefKind::Module => ItemKind::Component,
            DefKind::Struct | DefKind::Alias => ItemKind::Struct,
            DefKind::Enum => ItemKind::Enum,
            DefKind::Interface => ItemKind::Interface,
            DefKind::Connection => ItemKind::Connection,
            DefKind::Fn | DefKind::Kind => ItemKind::Other,
            DefKind::Let => ItemKind::Let,
            DefKind::Meaning => ItemKind::Meaning,
            DefKind::Dim => ItemKind::Dim,
            DefKind::Unit => ItemKind::Unit,
            DefKind::Prefixes => ItemKind::Prefixes,
        };
        let detail = match d.kind {
            DefKind::Let => {
                let ty = self.checked.signatures.values.get(&def);
                ty.map(|t| t.show(program))
            }
            _ => Some(signature(program.file(d.file), stmt)),
        };
        candidate(&d.name, kind, detail)
    }

    fn defs_of(&self, file: FileIx) -> Vec<Completion> {
        let program = &self.checked.program;
        let defs = program.def_ids().filter(|d| program.def(*d).file == file);
        defs.map(|d| self.def(d)).collect()
    }

    /// The names before the cursor's word, by nearness: locals, the file and its imports, keywords.
    fn names(&self, spot: Spot) -> Vec<Completion> {
        let program = &self.checked.program;
        let mut out: Vec<Completion> = self
            .locals
            .iter()
            .rev()
            .map(|l| candidate(&l.name, l.kind, Some(l.code.clone())))
            .collect();
        for space in [Space::Value, Space::Meaning, Space::Kind] {
            let defs = program.visible(self.ix, &self.implied, space);
            out.extend(defs.into_iter().map(|d| Completion {
                snippet: snippets::call(self.checked, d, spot),
                ..self.def(d)
            }));
        }
        out.extend(snippets::forms(spot));
        for import in &program.file(self.ix).imports {
            if let Import::Space { name, .. } = import {
                out.push(candidate(&name.name, ItemKind::Other, None));
            }
        }
        let keywords = SyntaxKind::KEYWORDS.iter();
        out.extend(keywords.map(|(word, _)| candidate(word, ItemKind::Keyword, None)));
        out
    }

    /// The members of the value `path` names.
    fn members(&self, path: &[&str]) -> Vec<Completion> {
        let Some((root, rest)) = path.split_first() else {
            return Vec::new();
        };
        let program = &self.checked.program;
        let local = self.locals.iter().rev().find(|l| l.name == *root);
        let ty = match local {
            Some(local) => local.ty.clone(),
            None => match program.lookup(self.ix, &self.implied, Space::Value, root) {
                Found::Def(def) => self.checked.signatures.values.get(&def).cloned(),
                _ => None,
            },
        };
        let mut ty = ty;
        for name in rest {
            ty = ty.and_then(|t| {
                let members = members(self.checked, &t).into_iter();
                members.filter(|m| m.0 == *name).find_map(|m| m.2)
            });
        }
        let found = ty.map_or(Vec::new(), |t| members(self.checked, &t));
        let show = |ty: Option<Ty>| ty.map(|t| t.show(program));
        let found = found.into_iter();
        found
            .map(|(name, kind, ty)| candidate(&name, kind, show(ty)))
            .collect()
    }

    /// What `path::` has: the variants of an enum, the declarations of a file of the program.
    fn inside(&self, path: &str) -> Vec<Completion> {
        let program = &self.checked.program;
        if !path.contains("::") {
            match program.lookup(self.ix, &self.implied, Space::Value, path) {
                Found::Space(file) => return self.defs_of(file),
                Found::Def(def) => {
                    let variants = self.checked.signatures.enums.get(&def).map(|(_, v)| v.iter());
                    return variants.map_or(Vec::new(), |v| {
                        v.map(|v| candidate(&v.name, ItemKind::Variant, None)).collect()
                    });
                }
                Found::Ambiguous(_) | Found::None => {}
            }
        }
        self.file_at(path).map_or(Vec::new(), |f| self.defs_of(f))
    }

    /// The file a `use` names with `path`, if the program has read it.
    fn file_at(&self, path: &str) -> Option<FileIx> {
        let program = &self.checked.program;
        let own = &program.file(self.ix).path;
        let file = format!("{}.zap", path.replace("::", "/"));
        if file.starts_with('.') {
            let file = own.path.join_from_file(&file).ok()?;
            return program.file_ixs().find(|ix| {
                let at = &program.file(*ix).path;
                at.root == own.root && at.path == file
            });
        }
        let (root, rest) = file.split_once('/')?;
        if root == "std" {
            return program.std_file(rest.strip_suffix(".zap")?);
        }
        let rest = format!("src/{rest}");
        program.file_ixs().find(|ix| {
            let at = &program.file(*ix).path;
            (at.root == own.root) == (root == "project") && at.path.to_string() == rest
        })
    }

    /// Every unit that fits what is typed of a suffix, with its prefixes.
    fn units(&self, typed: &str, replace: Span) -> Vec<Completion> {
        let program = &self.checked.program;
        let mut out = Vec::new();
        for def in program.visible(self.ix, &self.implied, Space::Unit) {
            let Some(unit) = self.checked.units.unit(def) else {
                continue;
            };
            let detail = Ty::Quantity(unit.dim.clone()).show(program);
            let name = &program.def(def).name;
            let prefixed = unit.prefixes.iter().map(|p| format!("{p}{name}"));
            for label in std::iter::once(name.clone()).chain(prefixed) {
                // With nothing typed the prefixes would be hundreds.
                if label.starts_with(typed) && (!typed.is_empty() || label == *name) {
                    out.push(Completion {
                        replace: Some(replace),
                        ..candidate(&label, ItemKind::Unit, Some(detail.clone()))
                    });
                }
            }
        }
        out
    }
}

fn candidate(label: &str, kind: ItemKind, detail: Option<String>) -> Completion {
    Completion {
        label: label.to_owned(),
        kind,
        detail,
        replace: None,
        snippet: None,
    }
}

/// The members of a value of type `ty`, of an element for a collection, with their types where they are known.
fn members(checked: &Checked, ty: &Ty) -> Vec<(String, ItemKind, Option<Ty>)> {
    let signatures = &checked.signatures;
    let params = |params: &[ParamSig], kind: ItemKind| -> Vec<(String, ItemKind, Option<Ty>)> {
        let named = params.iter().filter_map(|p| Some((p.name.clone()?, p)));
        named.map(|(name, p)| (name, kind, Some(p.ty.clone()))).collect()
    };
    let of = |members: &[super::Member], kind: ItemKind| -> Vec<(String, ItemKind, Option<Ty>)> {
        let members = members.iter();
        members
            .map(|m| (m.name.clone(), kind, Some(m.ty.clone())))
            .collect()
    };
    match tokens::plain(ty) {
        Ty::Instance(def) => {
            let Some(sig) = signatures.modules.get(def) else {
                return Vec::new();
            };
            let mut out = of(&sig.ports, ItemKind::Port);
            out.extend(params(&sig.params, ItemKind::Param));
            out.extend(of(&sig.outs, ItemKind::Field));
            out.extend(of(&sig.nets, ItemKind::Variable));
            let lets = sig.lets.iter().flat_map(|l| &l.names);
            out.extend(lets.map(|(name, _)| (name.clone(), ItemKind::Variable, None)));
            out
        }
        Ty::Interface(def) | Ty::Net(def) => signatures.interfaces.get(def).map_or(Vec::new(), |sig| {
            let mut out = of(&sig.members, ItemKind::Port);
            out.extend(of(&sig.fields, ItemKind::Field));
            out
        }),
        Ty::Struct(def, _) => {
            let sig = signatures.structs.get(def);
            sig.map_or(Vec::new(), |sig| params(&sig.fields, ItemKind::Field))
        }
        _ => Vec::new(),
    }
}

/// What may be typed at `offset` of `file`, by label: units behind a number, members behind `a.`, variants and
/// declarations behind `a::`, else the names known there and the keywords.
pub fn completions(checked: &Checked, file: FileId, offset: u32) -> Vec<Completion> {
    let Some(ix) = index_of(checked, file) else {
        return Vec::new();
    };
    let source = &checked.program.file(ix).text;
    let before = source.get(..offset as usize).unwrap_or("");
    let place = Place::new(checked, ix, offset);
    let number = before
        .trim_end_matches(|c: char| is_word(c) || matches!(c, '.' | '\u{b0}' | '%'))
        .len();
    // The last bound of `0..10m`.
    let number = before[number..].rsplit("..").next().unwrap_or("");
    let (rest, _) = split_word(before);
    let found = if number.starts_with(|c: char| c.is_ascii_digit()) {
        let (_, suffix) = split_quantity(number);
        let len = u32::try_from(suffix.len()).unwrap_or(0);
        place.units(suffix, Span::new(file, offset - len, offset))
    } else if let Some(path) = rest.strip_suffix("::") {
        let start = path
            .trim_end_matches(|c: char| is_word(c) || matches!(c, ':' | '.' | '/'))
            .len();
        place.inside(&path[start..])
    } else if let Some(base) = rest.strip_suffix('.').filter(|b| !b.ends_with('.')) {
        chain(base).map_or(Vec::new(), |path| place.members(&path))
    } else {
        let after = source.get(offset as usize..).unwrap_or("");
        place.names(Spot::of(rest, after, place.is_inside))
    };
    // The nearest of two with one name.
    let mut by_label: BTreeMap<String, Completion> = BTreeMap::new();
    for item in found {
        by_label.entry(item.label.clone()).or_insert(item);
    }
    by_label.into_values().collect()
}
