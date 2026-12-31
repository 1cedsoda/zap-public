//! Which patch a value of the design comes from, for the tools that show and edit it. An edit of a patched value has to
//! change the patch: at the `let` it would be without effect.

use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_syntax::ast::{Change, EntryKind, Expr, ExprKind, ModuleBody, Record, Stmt, StmtKind};

use super::super::program::Program;
use super::super::{Checked, DefId, Ref};
use super::design::Design;
use super::facts::Identity;
use super::fragment::{Child, Patched};
use super::patch::{At, PatchKind};
use super::path::Path;
use super::value::Loc;

impl Design {
    /// The instance at a path as the instance around it states it; `None` for the root.
    pub fn child(&self, path: &Path) -> Option<&Child> {
        let at = self.instance(path)?;
        let around = self.instances.iter().find(|i| i.children.contains(&at))?;
        let index = around.children.iter().position(|c| *c == at)?;
        around.fragment.children.get(index)
    }

    /// The patch that gives a parameter of an instance its value. `fitted` is a parameter, too, and `module` stands for
    /// what is instantiated.
    pub fn patched(&self, path: &Path, name: &str) -> Option<&Patched> {
        let child = self.child(path);
        let of = child.and_then(|c| c.patched.iter().find(|p| *p.name == *name));
        of.or_else(|| {
            let instance = self.instances.get(self.instance(path)?)?;
            instance.fragment.presets.iter().find(|p| *p.name == *name)
        })
    }

    /// The patch that gives a field of a fact its value, or a parameter of the function that states the fact.
    pub fn patched_fact(
        &self,
        path: &Path,
        facet: &str,
        identity: &Identity,
        name: &str,
    ) -> Option<&Patched> {
        let instance = self.instances.get(self.instance(path)?)?;
        let mut facts = instance.fragment.facts.iter();
        let fact = facts.find(|f| *f.facet == *facet && f.identity == *identity && f.by.is_none())?;
        fact.patched.iter().find(|p| *p.name == *name)
    }

    /// The transform that made the instance at a path, or one around it. No statement of a module body says such an
    /// object, so it is edited in the transform or with an `override` of its path.
    pub fn made(&self, path: &Path) -> Option<Loc> {
        let around = |i: &&super::design::Instance| path.below(&i.path).is_some();
        let mut outermost: Vec<_> = self.instances.iter().filter(around).collect();
        outermost.sort_by_key(|i| i.depth);
        outermost.into_iter().find_map(|i| self.child(&i.path)?.made)
    }
}

/// Where the value of a parameter of an instance is written, for an edit of the value at its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    /// The value of an argument.
    Argument(Span),
    /// The entry of an `override` or of a derived module.
    Patch(Stated),
    /// A `default` gives it: a value for many, which no part owns.
    Default(Stated),
    /// Nothing states it. An argument would stand in this call, behind the last one it has.
    Open { call: Span, last: Option<Span> },
    /// The value is calculated, or a name or a transform gives it: no literal to put another one for. The place where it is
    /// said.
    Computed(Span),
}

/// [`Written`], for many instances of one design.
#[derive(Debug)]
pub struct Places<'a> {
    checked: &'a Checked,
    design: &'a Design,
    /// By instance the one around it, and its place among the children of that.
    around: BTreeMap<usize, (usize, usize)>,
}

impl<'a> Places<'a> {
    pub fn new(checked: &'a Checked, design: &'a Design) -> Places<'a> {
        let children = design.instances.iter().enumerate();
        let around = children
            .flat_map(|(up, of)| of.children.iter().enumerate().map(move |(i, at)| (*at, (up, i))))
            .collect();
        Places {
            checked,
            design,
            around,
        }
    }

    /// Where the parameter `name` of the instance has its value. A parameter that only hands on one of the module around
    /// it is followed to the call of that module. `None` for the root, and where there is no such parameter.
    pub fn written(&self, instance: usize, name: &str) -> Option<Written> {
        let program = &self.checked.program;
        let (mut at, mut name) = (instance, name.to_owned());
        loop {
            let of = self.design.instances.get(at)?;
            let known = self.checked.signatures.modules.get(&of.fragment.module)?;
            if known.param(&name).is_none() && !matches!(&*name, "fitted" | "title") {
                return None;
            }
            let (up, index) = *self.around.get(&at)?;
            let around = self.design.instances.get(up)?;
            let child = around.fragment.children.get(index)?;
            let given = |p: &&Patched| *p.name == *name;
            let patched = child.patched.iter().find(given);
            if let Some(patched) = patched.or_else(|| of.fragment.presets.iter().find(given)) {
                let (by, value) = stated_value(program, patched)?;
                return Some(match (by.kind, value) {
                    (PatchKind::Default, _) => Written::Default(by),
                    (PatchKind::Override | PatchKind::Preset, Some(value)) if !self.reads_a_name(value) => {
                        Written::Patch(by)
                    }
                    _ => Written::Computed(by.value.unwrap_or(by.statement)),
                });
            }
            if let Some(made) = child.made {
                return Some(Written::Computed(statement(program, made)?.statement));
            }
            let place = child.loc.span(program);
            let Some(call) = self.call(around.fragment.module, place) else {
                return Some(Written::Computed(place));
            };
            let ExprKind::Call { args, .. } = &call.kind else {
                return Some(Written::Computed(place));
            };
            let Some(arg) = args
                .iter()
                .find(|a| a.name.as_ref().is_some_and(|n| n.name == name))
            else {
                let last = args.last().map(|a| a.span);
                return Some(Written::Open {
                    call: call.span,
                    last,
                });
            };
            if !self.reads_a_name(&arg.value) {
                return Some(Written::Argument(arg.value.span));
            }
            // `value: v` with a parameter `v` of the module around it.
            let Some(outer) = self.handed_on(around.fragment.module, &arg.value) else {
                return Some(Written::Computed(arg.value.span));
            };
            if !self.around.contains_key(&up) {
                return Some(Written::Computed(arg.value.span));
            }
            (at, name) = (up, outer);
        }
    }

    /// The module whose body makes an instance, and the instance as that states it; `None` for the root.
    pub fn stated_in(&self, instance: usize) -> Option<(DefId, &'a Child)> {
        let (up, index) = *self.around.get(&instance)?;
        let around = &self.design.instances.get(up)?.fragment;
        Some((around.module, around.children.get(index)?))
    }
    /// The call of a `let` of a module.
    fn call(&self, module: DefId, place: Span) -> Option<&'a Expr> {
        let StmtKind::Module(m) = &self.checked.program.stmt(module).kind else {
            return None;
        };
        let mut found = None;
        lets(m.body.stmts(), &mut |stmt, value| {
            let covers = |a: Span, b: Span| a.file == b.file && a.start <= b.start && b.end <= a.end;
            if covers(stmt.span, place) {
                found = Some(value);
            }
        });
        let mut value: &Expr = found?;
        while let ExprKind::With {
            base, update: false, ..
        } = &value.kind
        {
            value = base;
        }
        matches!(value.kind, ExprKind::Call { .. }).then_some(value)
    }

    /// The parameter of `module` that an expression is.
    fn handed_on(&self, module: DefId, e: &Expr) -> Option<String> {
        let name = &e.as_name()?.name;
        let param = self.checked.signatures.modules.get(&module)?.param(name)?;
        match self.reference(e)? {
            Ref::Local(at) if *at == param.span => Some(name.clone()),
            _ => None,
        }
    }

    fn reference(&self, e: &Expr) -> Option<&'a Ref> {
        let file = self
            .checked
            .program
            .files
            .iter()
            .position(|f| f.id == e.span.file)?;
        self.checked.types.get(file)?.refs.get(&e.id)
    }

    /// Whether another value would be there if something else in the design were different.
    fn reads_a_name(&self, e: &Expr) -> bool {
        let mut reads = matches!(self.reference(e), Some(Ref::Local(_) | Ref::Element))
            || matches!(e.kind, ExprKind::Lambda { .. } | ExprKind::Match { .. });
        e.for_each_child(&mut |child| reads |= self.reads_a_name(child));
        reads
    }
}

fn lets<'a>(stmts: &'a [Stmt], see: &mut dyn FnMut(&'a Stmt, &'a Expr)) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let(l) => see(stmt, &l.value),
            StmtKind::When { body, .. } | StmtKind::With { body: Some(body), .. } => lets(body, see),
            _ => {}
        }
    }
}
/// A patch statement as a tool shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stated {
    pub kind: PatchKind,
    /// The module or context that states it.
    pub scope: String,
    /// The whole statement.
    pub statement: Span,
    /// The value it gives, which an edit replaces; the whole function where a transform computes it.
    pub value: Option<Span>,
}

/// The statement that gives a value.
pub fn stated(program: &Program, patched: &Patched) -> Option<Stated> {
    stated_value(program, patched).map(|(by, _)| by)
}

/// [`stated`] with the value as the patch has it; `None` for that of a transform.
fn stated_value<'a>(program: &'a Program, patched: &Patched) -> Option<(Stated, Option<&'a Expr>)> {
    let (mut out, _) = read(program, patched.patch)?;
    let value = if patched.by.is_patch() {
        read(program, patched.by)?.1
    } else {
        out.value = Some(patched.by.span(program));
        return Some((out, None));
    };
    // `r = Shunt(value: 3kΩ)` gives a module and its arguments.
    let argument = value.and_then(|e| match &e.kind {
        ExprKind::Call { args, .. } => {
            let mut named = args
                .iter()
                .filter(|a| a.name.as_ref().is_some_and(|n| *n.name == *patched.name));
            named.next().map(|a| &a.value)
        }
        _ => None,
    });
    let value = argument.or(value);
    out.value = value.map(|e| e.span);
    Some((out, value))
}

/// The patch at a place, such as that of a transform; `None` for any other place.
pub fn statement(program: &Program, loc: Loc) -> Option<Stated> {
    let (out, _) = read(program, loc)?;
    Some(out)
}

fn read(program: &Program, loc: Loc) -> Option<(Stated, Option<&Expr>)> {
    let (n, at) = loc.as_patch()?;
    let stmt = program.file(loc.file).ast.stmts.get(loc.stmt as usize)?;
    let StmtKind::Module(m) = &stmt.kind else {
        return None;
    };
    let entry = |record| match at {
        At::Entry(i) => value(record, i),
        _ => None,
    };
    let (kind, statement, value) = match &m.body {
        ModuleBody::Derived(e) => match &e.kind {
            ExprKind::With { record, .. } => (PatchKind::Preset, stmt.span, entry(record)),
            _ => (PatchKind::Preset, stmt.span, None),
        },
        _ => {
            let of: &Stmt = super::walk::patches(stmt).get(n as usize)?;
            let (kind, value) = match &of.kind {
                StmtKind::Default { call, .. } => {
                    let argument = match (&call.kind, at) {
                        (ExprKind::Call { args, .. }, At::Entry(i)) => args.get(i as usize).map(|a| &a.value),
                        _ => None,
                    };
                    (PatchKind::Default, argument)
                }
                StmtKind::Override {
                    change: Change::Set(record),
                    ..
                } => (PatchKind::Override, entry(record)),
                StmtKind::Override {
                    change: Change::Replace(e),
                    ..
                } => (PatchKind::Override, Some(e)),
                StmtKind::Transform { function, .. } => (PatchKind::Transform, Some(function)),
                _ => (PatchKind::Override, None),
            };
            (kind, of.span, value)
        }
    };
    let stated = Stated {
        kind,
        scope: m.name.name.clone(),
        statement,
        value: value.map(|e| e.span),
    };
    Some((stated, value))
}

fn value(record: &Record, entry: u32) -> Option<&Expr> {
    match &record.entries.get(entry as usize)?.kind {
        EntryKind::Named { value, .. }
        | EntryKind::Keyed { value, .. }
        | EntryKind::Replace { value, .. }
        | EntryKind::Value(value) => Some(value),
        _ => None,
    }
}
