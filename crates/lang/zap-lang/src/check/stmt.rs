//! Statements of bodies: designs, code, sketches (spec sections 3.3, 6 to 8, 13.2).

use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_syntax::ast::{
    self, Attach, Body, Change, Expr, ExprKind, FactRef, Ident, Relation, RelationOp, Stmt, StmtKind,
};

use super::super::Ref;
use super::super::codes;
use super::super::program::{DefId, DefKind, FACETS, Facet, Found, Space, bound_names};
use super::super::sig::ParamSig;
use super::super::ty::Ty;
use super::args::Call;
use super::signatures::find_stmt;
use super::{Checker, Frame, Local};

/// What the body at hand allows.
#[derive(Clone, Debug)]
pub(super) struct Rules {
    /// Statements run in order; `if` and `for` are allowed.
    pub code: bool,
    /// The facet of the file.
    pub file: Option<Facet>,
    /// The facets of the module; `None` where the caller decides (functions, lambdas).
    pub facets: Option<Vec<String>>,
    /// The body of a `check` or `test`: over a finished design.
    pub finished: bool,
    /// Findings may be stated.
    pub findings: bool,
    pub component: bool,
    pub children: bool,
}

impl Rules {
    /// The body of a function.
    pub fn free() -> Rules {
        Rules {
            code: true,
            file: None,
            facets: None,
            finished: false,
            findings: true,
            component: false,
            children: true,
        }
    }

    fn has_circuit(&self) -> bool {
        self.facets
            .as_ref()
            .is_none_or(|f| f.iter().any(|f| f == "circuit"))
    }
}

/// What a statement in the wrong place is.
fn describe(stmt: &StmtKind) -> &'static str {
    match stmt {
        StmtKind::Port(_) | StmtKind::PortAll(_) => "a port",
        StmtKind::Net(_) => "a net",
        StmtKind::Connect(_) | StmtKind::Chain(_) => "a connection",
        StmtKind::Let(_) => "an instance",
        StmtKind::Out(_) => "an `out`",
        StmtKind::Default { .. }
        | StmtKind::Override { .. }
        | StmtKind::Disconnect(_)
        | StmtKind::Transform { .. } => "a patch",
        StmtKind::Moved { .. } => "a `moved`",
        StmtKind::Entry { .. } | StmtKind::Text { .. } => "an entry",
        StmtKind::Relation(_) => "a relation",
        StmtKind::Assert(_) => "an `assert`",
        _ => "this statement",
    }
}

impl<'p> Checker<'p> {
    // ---- blocks ------------------------------------------------------------------------------------------------

    /// The names that a block of a design declares, each found when it is asked for.
    fn design_frame(&mut self, stmts: &'p [Stmt], frame: &mut Frame) {
        let Some(module) = self.at.module else { return };
        let sig = self.module(module);
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Let(_) | StmtKind::Net(_) => {
                    let at = sig
                        .lets
                        .iter()
                        .position(|l| l.span == stmt.span && l.file == self.at.file);
                    let Some(index) = at else { continue };
                    for (name, span) in &sig.lets[index].names {
                        if let Some(Local::Let(_, _, first)) = frame.names.get(name) {
                            let first = *first;
                            let name = Ident {
                                name: name.clone(),
                                span: *span,
                            };
                            self.duplicate(&name, first);
                            continue;
                        }
                        let local = Local::Let(module, index, *span);
                        frame.names.insert(name.clone(), local);
                    }
                }
                StmtKind::With { body: Some(body), .. } => self.design_frame(body, frame),
                _ => {}
            }
        }
    }

    /// A block of a guard or arm, in the mode of the body around it.
    fn block(&mut self, stmts: &'p [Stmt], mut frame: Frame, rules: &Rules) {
        if !rules.code {
            self.design_frame(stmts, &mut frame);
        }
        self.with_frame(frame, |c| c.stmts(stmts, rules));
    }

    pub(super) fn stmts(&mut self, stmts: &'p [Stmt], rules: &Rules) {
        for (i, stmt) in stmts.iter().enumerate() {
            match stmt.broken {
                true => self.broken(stmt, (stmts, i), rules),
                false => self.stmt(stmt, (stmts, i), rules),
            }
        }
    }

    /// A statement with a syntax error, which is what there is to report. Somebody is typing it: an editor asks for the
    /// types in it.
    fn broken(&mut self, stmt: &'p Stmt, at: (&'p [Stmt], usize), rules: &Rules) {
        let known = self.diagnostics.len();
        self.stmt(stmt, at, rules);
        self.diagnostics.truncate(known);
    }

    /// Statements that run in order; the last expression is the value.
    pub(super) fn code_result(&mut self, stmts: &'p [Stmt], want: Option<&Ty>) -> Ty {
        let rules = Rules::free();
        let want = want.filter(|w| **w != Ty::Fragment);
        self.with_frame(Frame::default(), |c| {
            let mut result = Ty::Fragment;
            for (i, stmt) in stmts.iter().enumerate() {
                if stmt.broken {
                    c.broken(stmt, (stmts, i), &rules);
                    result = Ty::Error;
                    continue;
                }
                match &stmt.kind {
                    StmtKind::Expr(e) if i + 1 == stmts.len() => {
                        c.instance = false;
                        result = match want {
                            Some(want) => c.check(e, want),
                            None => c.infer(e, None),
                        };
                        return result;
                    }
                    _ => c.stmt(stmt, (stmts, i), &rules),
                }
            }
            if let Some(want) = want
                && result == Ty::Fragment
                && !want.is_open()
                && let Some(last) = stmts.last()
                && !matches!(last.kind, StmtKind::If { .. })
            {
                let message = format!("the last line has to give {}", c.show(want));
                c.error(codes::TYPE_MISMATCH, last.span, message);
                return Ty::Error;
            }
            result
        })
    }

    // ---- where a statement may stand ----------------------------------------------------------------------------

    /// Whether the body takes the statement, with a finding if not.
    fn allowed(&mut self, stmt: &Stmt, rules: &Rules) -> bool {
        let what = describe(&stmt.kind);
        let structure = matches!(
            stmt.kind,
            StmtKind::Port(_)
                | StmtKind::PortAll(_)
                | StmtKind::Net(_)
                | StmtKind::Connect(_)
                | StmtKind::Chain(_)
                | StmtKind::Out(_)
                | StmtKind::Default { .. }
                | StmtKind::Override { .. }
                | StmtKind::Disconnect(_)
                | StmtKind::Transform { .. }
                | StmtKind::Moved { .. }
        );
        if structure {
            if let Some(facet) = rules.file {
                self.error(
                    codes::FACET_FILE,
                    stmt.span,
                    format!(
                        "{what} belongs to the module's own file, not to its {} file",
                        facet.name()
                    ),
                );
                return false;
            }
            if rules.code && !matches!(stmt.kind, StmtKind::Connect(_) | StmtKind::Chain(_)) {
                let message = format!("{what} does not stand in a block that runs in order");
                self.error(codes::KIND_BODY, stmt.span, message);
                return false;
            }
            if !matches!(stmt.kind, StmtKind::Out(_)) {
                return self.needs_circuit(stmt.span, what, rules);
            }
        }
        match &stmt.kind {
            StmtKind::If { .. } | StmtKind::For { .. } if !rules.code => {
                self.error(
                    codes::STMT_CODE_ONLY,
                    stmt.span,
                    "`if` and `for` stand in a `gen` block, a function or a check",
                );
                false
            }
            StmtKind::Entry { .. } | StmtKind::Text { .. } => {
                self.error(
                    codes::KIND_BODY,
                    stmt.span,
                    "an entry `name: value` does not stand here",
                );
                false
            }
            StmtKind::Use(_) if rules.file.is_some() => true,
            StmtKind::Use(_)
            | StmtKind::Module(_)
            | StmtKind::Kind(_)
            | StmtKind::Struct(_)
            | StmtKind::Enum(_)
            | StmtKind::Alias(_)
            | StmtKind::Interface(_)
            | StmtKind::Connection(_)
            | StmtKind::Meaning(_)
            | StmtKind::Exclusive(_)
            | StmtKind::Pairs(_)
            | StmtKind::Dim { .. }
            | StmtKind::Unit(_)
            | StmtKind::Prefixes { .. }
            | StmtKind::Fn(_) => {
                self.error(
                    codes::KIND_BODY,
                    stmt.span,
                    "a declaration stands at the top of a file",
                );
                false
            }
            _ => true,
        }
    }

    fn needs_circuit(&mut self, at: Span, what: &str, rules: &Rules) -> bool {
        if rules.finished || rules.has_circuit() {
            return true;
        }
        self.error(
            codes::KIND_FACET,
            at,
            format!("this kind of module has no circuit for {what}"),
        );
        false
    }

    /// Whether the initializer of a `let` is the call of a module.
    fn calls_module(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Call { callee, .. } => {
                let refs = &self.types[self.at.file.0 as usize].refs;
                let to = refs.get(&callee.id);
                matches!(to, Some(Ref::Def(def)) if self.p.def(*def).kind == DefKind::Module)
            }
            ExprKind::With { base: value, .. }
            | ExprKind::Because { value, .. }
            | ExprKind::Prefer { value, .. } => self.calls_module(value),
            _ => false,
        }
    }
    /// Whether the facts and instances of a value may be stated here.
    fn emitted(&mut self, at: Span, ty: &Ty, rules: &Rules) {
        let element = |t: &Ty| t.element().cloned().unwrap_or_else(|| t.clone());
        if matches!(element(ty), Ty::Instance(_) | Ty::AnyInstance) {
            if let Some(facet) = rules.file {
                let message = format!(
                    "an instance belongs to the module's own file, not to its {} file",
                    facet.name()
                );
                self.error(codes::FACET_FILE, at, message);
            } else if rules.component {
                let message = "a component is one physical part and has no instances inside";
                self.error(codes::KIND_COMPONENT_CHILDREN, at, message);
            } else if self.needs_circuit(at, "an instance", rules) && !rules.children {
                self.error(
                    codes::KIND_BODY,
                    at,
                    "this kind of module has no instances inside",
                );
            }
            return;
        }
        if let Ty::Struct(def, _) = element(ty)
            && Some(def) == self.std.finding
            && !rules.findings
        {
            self.error(codes::KIND_BODY, at, "a `finding` is stated in a `check`");
            return;
        }
        let Some(facet) = self.fact_facet(ty).filter(|f| f != "any") else {
            return;
        };
        let Some(facets) = &rules.facets else { return };
        if rules.finished {
            return;
        }
        if let Some(file) = rules.file {
            if facet != file.name() {
                let message = format!(
                    "a fact of the facet {facet} does not stand in a {} file",
                    file.name()
                );
                self.error(codes::FACET_FILE, at, message);
            }
        } else if !facets.contains(&facet) {
            let message = format!("this kind of module has no facet {facet}");
            self.error(codes::KIND_FACET, at, message);
        } else if rules.has_circuit() && facet != "circuit" {
            let suffix = Facet::ALL
                .iter()
                .find(|f| f.name() == facet)
                .map_or("", |f| f.suffix());
            let message = format!("a fact of the facet {facet} stands in the file `x.{suffix}.zap`");
            self.error(codes::FACET_FILE, at, message);
        }
    }

    // ---- statements ------------------------------------------------------------------------------------------------

    fn stmt(&mut self, stmt: &'p Stmt, (all, index): (&'p [Stmt], usize), rules: &Rules) {
        if !self.allowed(stmt, rules) {
            // Its names stay declared; what it says is not looked at.
            return;
        }
        self.instance = false;
        match &stmt.kind {
            StmtKind::Port(port) => {
                let ty = self.ty(&port.ty);
                self.point_type(&port.ty, &ty);
                self.attach(&port.attach);
                if let Some(record) = &port.record {
                    self.net_record(&ty, record, false);
                }
            }
            StmtKind::PortAll(inner) => {
                let ty = self.infer(inner, None);
                if !ty.is_open() && !matches!(ty, Ty::AnyModule(_)) {
                    let message = format!("`port ..` takes a module, not {}", self.show(&ty));
                    self.error(codes::TYPE_MISMATCH, inner.span, message);
                }
            }
            StmtKind::Net(net) => {
                let ty = match &net.ty {
                    Some(written) => {
                        let ty = self.ty(written);
                        self.point_type(written, &ty);
                        ty
                    }
                    None => {
                        let kind = self.at.module.and_then(|m| self.module(m).kind.clone());
                        let of_kind = kind.as_ref().and_then(|k| k.net);
                        if let (None, Some(kind)) = (of_kind, kind) {
                            let message = format!("a net in a `{}` needs a type", kind.name);
                            self.error(codes::TYPE_MISMATCH, net.name.span, message);
                        }
                        of_kind.map_or(Ty::Error, Ty::Net)
                    }
                };
                self.attach(&net.attach);
                if let Some(record) = &net.record {
                    self.net_record(&ty, record, true);
                }
            }
            StmtKind::Let(l) => {
                let value = self.let_value(l);
                let names = self.pattern(&l.pattern, &value);
                // A check names the instances there are; only the call of a module would make one.
                if !rules.findings || self.calls_module(&l.value) {
                    self.emitted(stmt.span, &value, rules);
                }
                if rules.code {
                    for (name, ty) in names {
                        self.bind(&name, ty);
                    }
                }
            }
            StmtKind::Connect(points) => self.connect_all(stmt.span, points),
            StmtKind::Chain(links) => self.chain(links),
            StmtKind::Assert(e) => {
                self.check(e, &Ty::Bool);
            }
            StmtKind::Out(out) => {
                let ty = self.ty(&out.ty);
                self.title(out.title.as_ref());
                if let Some(value) = &out.value {
                    self.expect(value, &ty);
                }
            }
            StmtKind::When { condition, body } => {
                self.check(condition, &Ty::Bool);
                let mut frame = Frame::default();
                if !rules.code {
                    // What a guard declares is seen under the same condition again.
                    let text = self.text(condition.span);
                    for (i, other) in all.iter().enumerate() {
                        if let StmtKind::When { condition, body } = &other.kind
                            && i != index
                            && self.text(condition.span) == text
                        {
                            self.quietly(|c| c.design_frame(body, &mut frame));
                        }
                    }
                }
                self.block(body, frame, rules);
            }
            StmtKind::With { name, value, body } => {
                let ty = self.infer(value, None);
                let scope = body.as_deref().unwrap_or(all);
                self.ambient(name, value, &ty, scope);
                if let Some(body) = body {
                    if rules.code {
                        self.block(body, Frame::default(), rules);
                    } else {
                        self.stmts(body, rules);
                    }
                }
            }
            StmtKind::Default { call, filter } => self.default(call, filter.as_ref()),
            StmtKind::Override { target, change } => self.patch(target, change),
            StmtKind::Disconnect(args) => {
                for arg in args {
                    if let Some(ty) = self.target(&arg.value) {
                        self.fit(&arg.value, &ty, &Ty::Conn);
                    }
                }
            }
            StmtKind::Transform { target, function } => self.transform(target, function),
            StmtKind::Moved { old, new } => {
                self.target(old);
                self.target(new);
            }
            StmtKind::Relation(relation) => self.relation(stmt.span, relation),
            StmtKind::Expr(e) => self.expr_stmt(e, rules),
            StmtKind::Gen(body) => {
                let rules = Rules {
                    code: true,
                    ..rules.clone()
                };
                self.with_frame(Frame::default(), |c| c.stmts(body, &rules));
            }
            StmtKind::If {
                condition,
                then,
                otherwise,
            } => {
                self.check(condition, &Ty::Bool);
                self.block(then, Frame::default(), rules);
                self.block(otherwise, Frame::default(), rules);
            }
            StmtKind::For { bindings, body } => {
                let depth = self.at.frames.len();
                for binding in bindings {
                    self.binding(binding);
                }
                self.block(body, Frame::default(), rules);
                self.at.frames.truncate(depth);
            }
            _ => {}
        }
    }

    pub(super) fn text(&self, span: Span) -> String {
        let text = &self.p.file(self.at.file).text;
        text.get(span.start as usize..span.end as usize)
            .unwrap_or("")
            .to_owned()
    }

    /// `p in xs where c`: pushes a frame with the names.
    fn binding(&mut self, binding: &'p ast::ForBinding) {
        let over = self.infer(&binding.over, None);
        let element = match self.element_of(&over) {
            Some(element) => element,
            None => {
                let message = format!("{} is nothing to go over", self.show(&over));
                self.error(codes::TYPE_MISMATCH, binding.over.span, message);
                Ty::Error
            }
        };
        let names = self.pattern(&binding.pattern, &element);
        let names = names
            .into_iter()
            .map(|(name, ty)| (name.name, Local::Known(ty, name.span)))
            .collect::<BTreeMap<_, _>>();
        if let Some(filter) = &binding.filter {
            // In the condition the members of the element are names, as in a query.
            let element = Some(element.clone());
            self.at.frames.push(Frame {
                names: BTreeMap::new(),
                element,
            });
            self.with_frame(
                Frame {
                    names: names.clone(),
                    element: None,
                },
                |c| c.check(filter, &Ty::Bool),
            );
            self.at.frames.pop();
        }
        self.at.frames.push(Frame { names, element: None });
    }

    fn point_type(&mut self, written: &ast::TypeExpr, ty: &Ty) {
        let element = match ty {
            Ty::Option(t) | Ty::List(t) | Ty::Map(_, t) => t,
            t => t,
        };
        if !matches!(element, Ty::Net(_) | Ty::Interface(_)) && !element.is_open() {
            let message = format!(
                "expected a connection kind or an interface, found {}",
                self.show(ty)
            );
            self.error(codes::TYPE_MISMATCH, written.span, message);
        }
    }

    pub(super) fn attach(&mut self, attach: &'p Attach) {
        for meaning in attach.is.iter().chain(attach.can.iter().flatten()) {
            self.meaning_ref(meaning);
        }
        self.title(attach.title.as_ref());
    }

    /// `x = e` and `x in e` over quantities of one dimension.
    pub(super) fn relation(&mut self, at: Span, relation: &'p Relation) {
        let left = self.infer(&relation.left, None);
        let right = self.infer(&relation.right, Some(&left));
        if left.is_open() {
            return;
        }
        if !matches!(left, Ty::Quantity(_)) {
            let sign = if relation.op == RelationOp::Equal {
                "="
            } else {
                "in"
            };
            let message = format!("`{sign}` narrows a quantity, not {}", self.show(&left));
            self.error(codes::TYPE_MISMATCH, at, message);
            return;
        }
        self.fit(&relation.right, &right, &left);
    }

    fn expr_stmt(&mut self, e: &'p Expr, rules: &Rules) {
        if let ExprKind::Match { value, arms } = &e.kind
            && arms.iter().any(|a| matches!(a.body, Body::Block(_)))
        {
            let of = self.infer(value, None);
            self.record(e.id, &Ty::Fragment);
            for arm in arms {
                let mut frame = Frame::default();
                for (name, ty) in self.pattern(&arm.pattern, &of) {
                    frame.names.insert(name.name, Local::Known(ty, name.span));
                }
                match &arm.body {
                    Body::Block(stmts) => self.with_frame(frame, |c| c.block(stmts, Frame::default(), rules)),
                    Body::Expr(e) => self.with_frame(frame, |c| c.expr_stmt(e, rules)),
                }
            }
            self.coverage(e, &of, arms);
            return;
        }
        let ty = self.infer(e, None);
        if self.is_effect(&ty) {
            self.emitted(e.span, &ty, rules);
        // In the function of a `transform` a part stands for itself.
        } else if !(rules.facets.is_none() && matches!(ty, Ty::Instance(_) | Ty::AnyInstance)) {
            let message = format!("this value of type {} states nothing", self.show(&ty));
            self.error(codes::STMT_NO_EFFECT, e.span, message);
        }
    }

    // ---- ambient bindings ----------------------------------------------------------------------------------------------

    /// Checks a binding against the ambient parameters of the modules instantiated in its scope (spec 6.6).
    fn ambient(&mut self, name: &Ident, value: &'p Expr, ty: &Ty, scope: &'p [Stmt]) {
        if ty.is_open() {
            return;
        }
        let mut calls = Vec::new();
        self.instances_in(&name.name, scope, &mut calls);
        for def in calls {
            let sig = self.module(def);
            let Some(param) = sig.params.iter().find(|p| p.ambient && p.is(&name.name)) else {
                continue;
            };
            if !self.fits(ty, &param.ty, Some(value)) {
                let message = format!(
                    "`{}` takes {} for `{}`, not {}",
                    self.p.def(def).name,
                    self.show(&param.ty),
                    name.name,
                    self.show(ty)
                );
                self.error(codes::TYPE_MISMATCH, value.span, message);
                return;
            }
        }
    }

    /// The modules instantiated in `stmts` that read the binding `name`: no argument and no inner binding gives it.
    fn instances_in(&mut self, name: &str, stmts: &'p [Stmt], out: &mut Vec<DefId>) {
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Let(l) => {
                    let mut call = &l.value;
                    if let ExprKind::With { base, .. } = &call.kind {
                        call = base;
                    }
                    if let ExprKind::Call { args, .. } = &call.kind
                        && !args
                            .iter()
                            .any(|a| a.name.as_ref().is_some_and(|n| n.name == name))
                    {
                        out.extend(self.module_named(call));
                    }
                }
                StmtKind::When { body, .. } | StmtKind::Gen(body) | StmtKind::For { body, .. } => {
                    self.instances_in(name, body, out);
                }
                StmtKind::With {
                    name: inner,
                    body: Some(body),
                    ..
                } if inner.name != name => self.instances_in(name, body, out),
                _ => {}
            }
        }
    }

    // ---- patches -------------------------------------------------------------------------------------------------------------

    /// The type of the target of a patch; `None` if it names nothing, which the patches report.
    fn target(&mut self, e: &'p Expr) -> Option<Ty> {
        // A list names a set.
        let want = matches!(e.kind, ExprKind::List(_)).then(|| Ty::set(Ty::Subject));
        self.deeply(true, |c| {
            if c.quietly(|c| c.infer(e, want.as_ref())) == Ty::Error {
                return None;
            }
            let ty = c.infer(e, want.as_ref());
            let ExprKind::List(items) = &e.kind else {
                return Some(ty);
            };
            let mut all: Option<Ty> = None;
            for item in items {
                let of = c.quietly(|c| c.infer(item, None));
                let Some(of) = c.objects(&of) else { return Some(ty) };
                all = Some(match all {
                    Some(all) => c.together(&all, &of),
                    None => of,
                });
            }
            Some(all.map_or(ty, Ty::set))
        })
    }

    fn default(&mut self, call: &'p Expr, filter: Option<&'p Expr>) {
        let (callee, args) = match &call.kind {
            ExprKind::Call { callee, args } => (&**callee, args.as_slice()),
            _ => (call, &[][..]),
        };
        let of = self.infer(callee, None);
        let std = |name| self.p.std_def("symbol", Space::Value, name);
        // `default Symbol(style: ..)` speaks of the parts that a standard symbol draws (spec 14.3).
        let symbols = match &of {
            Ty::TypeName(t) if matches!(**t, Ty::Enum(def, _) if std("Symbol") == Some(def)) => {
                std("SymbolDefaults")
            }
            _ => None,
        };
        if let Some(def) = symbols {
            self.module_args(call.span, def, args, Call::Default);
            if let Some(filter) = filter {
                let message = "`default Symbol` holds for every part of its scope; it takes no condition";
                self.error(codes::TYPE_MISMATCH, filter.span, message);
                self.quietly(|c| c.infer(filter, None));
            }
            return;
        }
        let Ty::Module(def) = of else {
            if !of.is_open() {
                let message = format!("`default` takes a module and parameters, not {}", self.show(&of));
                self.error(codes::TYPE_MISMATCH, call.span, message);
            }
            return;
        };
        self.record(call.id, &Ty::Instance(def));
        self.module_args(call.span, def, args, Call::Default);
        if let Some(filter) = filter {
            self.with_element(Ty::Instance(def), |c| c.check(filter, &Ty::Bool));
        }
    }

    fn patch(&mut self, target: &'p Expr, change: &'p Change) {
        let fact = match &target.kind {
            ExprKind::Fact(fact) => Some(&**fact),
            _ => None,
        };
        let Some(ty) = self.target(target) else {
            match change {
                Change::Set(record) => self.entries(record),
                Change::Replace(value) => {
                    self.quietly(|c| c.infer(value, None));
                }
            }
            return;
        };
        let element = match self.objects(&ty) {
            Some(of) => of,
            None => ty.element().cloned().unwrap_or(ty),
        };
        match change {
            Change::Set(record) => match (&element, fact) {
                (_, Some(fact)) => self.fact_patch(fact, record),
                (Ty::Instance(def), None) => self.settings(*def, record),
                (t, None) if t.is_open() || *t == Ty::AnyInstance => self.any_settings(record),
                (Ty::Struct(def, _), None) if self.is_fact(&element) => {
                    let sig = self.structure(*def);
                    self.patched_fields(&sig.fields, record);
                }
                (t, None) => {
                    let message = format!(
                        "an `override` sets parameters of an instance, not of {}",
                        self.show(t)
                    );
                    self.error(codes::TYPE_MISMATCH, target.span, message);
                }
            },
            Change::Replace(value) => {
                self.instance = true;
                let got = self.infer(value, None);
                if !got.is_open() && !matches!(got, Ty::Instance(_) | Ty::AnyInstance) {
                    let message = format!("a part is replaced by a module call, not by {}", self.show(&got));
                    self.error(codes::TYPE_MISMATCH, value.span, message);
                }
            }
        }
    }

    /// `override c#place@t { at: .. }`: the fields are those of the fact and the parameters of the function that made it.
    fn fact_patch(&mut self, fact: &'p FactRef, record: &'p ast::Record) {
        let instance = match &fact.instance {
            Some(e) => self.quietly(|c| c.deeply(true, |c| c.infer(e, None))),
            None => Ty::Any,
        };
        let mut fields: Vec<ParamSig> = Vec::new();
        // `right#w`, or `#w` of this module: a fact bound with `let`.
        let name = &fact.name.name;
        let named = match (&instance, &fact.instance) {
            (Ty::Instance(_), _) => self.deeply(true, |c| c.quietly(|c| c.member(&instance, name))),
            (_, None) => self
                .deeply(true, |c| c.quietly(|c| c.local(name)))
                .map(|(ty, _)| ty),
            _ => None,
        };
        if let Some(Ty::Struct(def, _)) = named {
            fields.extend(self.structure(def).fields.iter().cloned());
            let module = match &instance {
                Ty::Instance(def) => Some(*def),
                _ => self.at.module,
            };
            if let Some(function) = module.and_then(|m| self.function_of(m, name)) {
                fields.extend(self.function(function).params.iter().cloned());
            }
        }
        let facets = Facet::ALL
            .into_iter()
            .filter(|f| fact.facet.as_ref().is_none_or(|n| n.name == f.name()));
        for file in self.p.implied(facets) {
            for def in self.p.file(file).declared(Space::Value, &fact.name.name).to_vec() {
                if self.p.def(def).kind == DefKind::Fn {
                    let sig = self.function(def);
                    fields.extend(sig.params.iter().cloned());
                    if let Ty::Struct(def, _) = &sig.result {
                        fields.extend(self.structure(*def).fields.iter().cloned());
                    }
                }
            }
        }
        if fields.is_empty() {
            self.entries(record);
        } else {
            self.patched_fields(&fields, record);
        }
    }

    /// The function that the `let` of a module calls which binds `name`.
    fn function_of(&mut self, module: DefId, name: &str) -> Option<DefId> {
        let sig = self.module(module);
        if let Some(base) = sig.base {
            return self.function_of(base, name);
        }
        let l = sig.lets.iter().find(|l| l.names.iter().any(|(n, _)| n == name))?;
        let parts = self.parts(module).into_iter().filter(|p| p.file == l.file);
        let StmtKind::Let(stmt) = find_stmt(parts, l.span)? else {
            return None;
        };
        let ExprKind::Call { callee, .. } = &stmt.value.kind else {
            return None;
        };
        let implied = self.p.implied(self.p.file(l.file).facet.map(|(facet, _)| facet));
        let found = self
            .p
            .lookup(l.file, &implied, Space::Value, &callee.as_name()?.name);
        match found {
            Found::Def(def) if self.p.def(def).kind == DefKind::Fn => Some(def),
            _ => None,
        }
    }
    fn patched_fields(&mut self, fields: &[ParamSig], record: &'p ast::Record) {
        for entry in &record.entries {
            let ast::EntryKind::Named { name, value } = &entry.kind else {
                self.error(
                    codes::ELAB_UNKNOWN_ARG,
                    entry.span,
                    "an entry here is `field: value`",
                );
                continue;
            };
            let wants: Vec<Ty> = fields
                .iter()
                .filter(|f| f.is(&name.name))
                .map(|f| f.ty.clone())
                .collect();
            let Some(first) = wants.first() else {
                let message = format!("the fact has no field `{}`", name.name);
                self.error(codes::ELAB_UNKNOWN_ARG, name.span, message);
                continue;
            };
            // Two facets may have a function of the name; without a facet either one fits.
            let fitting = wants.iter().find(|want| {
                self.quietly(|c| {
                    let got = c.infer(value, Some(want));
                    got != Ty::Error && c.fits(&got, want, Some(value))
                })
            });
            let want = fitting.unwrap_or(first).clone();
            self.deeply(true, |c| c.check(value, &want));
        }
    }

    /// Settings of instances whose module elaboration finds out: `override instances where is Debug { .. }`. A name
    /// only the parameter's type explains has no type here.
    fn any_settings(&mut self, record: &'p ast::Record) {
        for entry in &record.entries {
            match &entry.kind {
                ast::EntryKind::Named { name, value } if name.name == "fitted" => {
                    self.check(value, &Ty::Bool);
                }
                ast::EntryKind::Named { value, .. }
                    if self.quietly(|c| c.infer(value, None)) != Ty::Error =>
                {
                    self.infer(value, None);
                }
                _ => {}
            }
        }
    }
    fn transform(&mut self, target: &'p Expr, function: &'p Expr) {
        let element = if target.as_name().is_some_and(|n| n.name == "all") {
            Ty::Fragment
        } else {
            match self.target(target) {
                Some(ty) => self.element_of(&ty).unwrap_or(ty),
                None => Ty::Any,
            }
        };
        let want = Ty::Fn([element.clone()].into(), std::sync::Arc::new(Ty::Any));
        let got = self.infer(function, Some(&want));
        let fits = match &got {
            Ty::Fn(params, _) => match params.as_ref() {
                [param] => self.fits(&element, param, None),
                _ => false,
            },
            t => t.is_open(),
        };
        if !fits {
            let message = format!(
                "expected a function of {}, found {}",
                self.show(&element),
                self.show(&got)
            );
            self.error(codes::TYPE_MISMATCH, function.span, message);
        }
    }

    // ---- sketches ------------------------------------------------------------------------------------------------------------------

    /// `sketch { .. }`: entities and relations; `std::relations` is in scope.
    pub(super) fn sketch(&mut self, stmts: &'p [Stmt]) -> Ty {
        let implied = self.at.implied.clone();
        self.at.implied.extend(self.p.std_file("relations"));
        self.at.frames.push(Frame::default());
        // Relations may stand above the entities they are about.
        for stmt in stmts.iter().filter(|s| !s.broken) {
            if let StmtKind::Let(l) = &stmt.kind {
                let value = self.let_value(l);
                if !value.is_open() && !matches!(value, Ty::Curve | Ty::Region | Ty::Tuple(_)) {
                    let message = format!("a sketch holds geometry, not {}", self.show(&value));
                    self.error(codes::KIND_BODY, stmt.span, message);
                }
                for (name, ty) in self.pattern(&l.pattern, &value) {
                    self.bind(&name, ty);
                }
            }
        }
        for stmt in stmts.iter().filter(|s| !s.broken) {
            match &stmt.kind {
                StmtKind::Let(_) => {}
                StmtKind::Expr(e) => {
                    let ty = self.infer(e, None);
                    if !self.is_effect(&ty) {
                        let message = format!("this value of type {} states nothing", self.show(&ty));
                        self.error(codes::STMT_NO_EFFECT, e.span, message);
                    } else if !ty.is_open() && !self.is_relation(&ty) {
                        self.error(
                            codes::KIND_BODY,
                            e.span,
                            "a sketch holds entities and relations only",
                        );
                    }
                }
                other => {
                    let message = format!("a sketch holds entities and relations, not {}", describe(other));
                    self.error(codes::KIND_BODY, stmt.span, message);
                }
            }
        }
        let frame = self.at.frames.pop().unwrap_or_default();
        self.at.implied = implied;
        let mut entities = Vec::new();
        for stmt in stmts {
            if let StmtKind::Let(l) = &stmt.kind {
                let mut names = Vec::new();
                bound_names(&l.pattern, &mut names);
                for name in names {
                    if let Some(Local::Known(ty, _)) = frame.names.get(&name.name) {
                        entities.push((name.name, ty.clone()));
                    }
                }
            }
        }
        Ty::Sketch(entities.into())
    }

    fn is_relation(&self, ty: &Ty) -> bool {
        let relation = self.p.std_def("relations", Space::Value, "Relation");
        match ty {
            Ty::Struct(def, _) => Some(*def) == relation,
            t => t.element().is_some_and(|t| self.is_relation(t)),
        }
    }

    // ---- entries of a struct ---------------------------------------------------------------------------------------------------------

    /// The body of a `context` or a `record(T)`: entries are fields of `def`, besides them values, patches and facts.
    pub(super) fn record_body(
        &mut self,
        def: Option<DefId>,
        stmts: &'p [Stmt],
        patches: bool,
        rules: &Rules,
    ) {
        let fields = def.map_or_else(Vec::new, |d| self.structure(d).fields.clone());
        let mut given: BTreeMap<&str, Span> = BTreeMap::new();
        for (i, stmt) in stmts.iter().enumerate().filter(|(_, s)| !s.broken) {
            match &stmt.kind {
                StmtKind::Entry { name, value } => {
                    if let Some(first) = given.insert(&name.name, name.span) {
                        self.duplicate(name, first);
                    }
                    match fields.iter().find(|f| f.is(&name.name)) {
                        Some(field) => {
                            let ty = field.ty.clone();
                            self.deeply(true, |c| c.expect(value, &ty));
                        }
                        None => {
                            if def.is_some() {
                                let message = format!("there is no field `{}` here", name.name);
                                self.error(codes::TYPE_UNKNOWN_FIELD, name.span, message);
                            }
                            self.quietly(|c| c.infer(value, None));
                        }
                    }
                }
                StmtKind::Let(_) => self.deeply(true, |c| c.stmt(stmt, (stmts, i), rules)),
                StmtKind::Expr(_)
                | StmtKind::Default { .. }
                | StmtKind::Override { .. }
                | StmtKind::Disconnect(_)
                | StmtKind::Transform { .. }
                    if patches =>
                {
                    self.deeply(true, |c| c.stmt(stmt, (stmts, i), rules));
                }
                other => {
                    let message = format!("{} does not stand in this kind of body", describe(other));
                    self.error(codes::KIND_BODY, stmt.span, message);
                }
            }
        }
    }

    // ---- kinds of subjects ---------------------------------------------------------------------------------------------------------------

    /// Whether `for <name>` is one of the subjects a kind takes.
    pub(super) fn is_subject_of(&mut self, takes: &[String], subject: &'p Expr) -> bool {
        let name = subject.as_name().map(|n| n.name.as_str());
        let p = self.p;
        takes.iter().any(|take| match (take.as_str(), name) {
            ("medium", Some(name)) => p.def_ids().any(|d| {
                matches!(&p.stmt(d).kind, StmtKind::Connection(c) if c.medium.as_ref().is_some_and(|m| m.name == name))
            }),
            ("facet", Some(name)) => FACETS.contains(&name),
            ("module", _) => self.module_named(subject).is_some(),
            ("stage", Some(name)) => {
                let stage = p.std_def("production", Space::Value, "Stage");
                stage.is_some_and(|d| self.variants(d).1.iter().any(|v| v.name == name))
            }
            // The names of dependencies come with the package manager.
            ("package", Some(_)) => true,
            _ => false,
        })
    }

    /// The function a name finds, for `from wasm(..)`: `None` keeps the name free for the clause.
    pub(super) fn is_declared(&self, name: &str) -> bool {
        self.find(Space::Value, name) != Found::None
    }
}
