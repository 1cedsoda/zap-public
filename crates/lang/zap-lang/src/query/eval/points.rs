//! Connection points: ports, nets, interface values, and what connects them (spec sections 7.1 to 7.6).

use std::sync::Arc;

use zap_base::diag::Span;
use zap_syntax::ast::{
    self, Attach, EntryKind, Expr, ExprKind, MapKey, MeaningMember, MeaningRef as WrittenMeaning, Record,
    StmtKind, TypeExpr, TypeKind,
};

use super::super::super::program::{DefId, Found, Space};
use super::super::super::ty::Ty;
use super::super::codes;
use super::super::facts::Identity;
use super::super::fragment::{
    Bearer, Cell, CellRole, Link, Match, Narrows, Point, PointRole, Preference, Relation, Stated,
};
use super::super::path::{Key, Path};
use super::super::value::{Bundle, CellRef, Loc, MeaningRef, Phase, PointRef, Struct, Sym, Value};
use super::super::world::World;
use super::{Eval, coerce, named_entry};

/// Where connection points are made.
#[derive(Clone)]
pub(super) struct Place {
    pub path: Path,
    pub role: PointRole,
    pub loc: Loc,
    pub unused: bool,
}

impl Place {
    fn below(&self, path: Path) -> Place {
        Place { path, ..self.clone() }
    }
}

impl<'a> Eval<'a, '_> {
    // ---- making points ----------------------------------------------------------------------------------------------------

    /// The connection points of a type, one per key of a collection. `present` are the optional members it has.
    pub(super) fn make(
        &mut self,
        ty: &Ty,
        written: Option<&'a TypeExpr>,
        present: &[&str],
        at: &Place,
    ) -> Value {
        match ty {
            Ty::Net(kind) => {
                let index = u32::try_from(self.out.points.len()).unwrap_or(u32::MAX);
                self.out.points.push(Point {
                    path: at.path.clone(),
                    kind: *kind,
                    role: at.role,
                    loc: at.loc,
                    unused: at.unused,
                });
                Value::Point(PointRef::Own(index))
            }
            Ty::List(element) | Ty::Map(_, element) => {
                let Some((keys, keyed)) = written.and_then(|w| self.keys(w)) else {
                    return Value::Error;
                };
                let inner = written.and_then(element_type);
                let items = keys.into_iter().map(|key| {
                    let place = at.below(at.path.key(key.clone()));
                    (key, self.make(element, inner, present, &place))
                });
                Value::collection(items.collect(), keyed)
            }
            Ty::Interface(def) => {
                let args = match written.map(|w| &w.kind) {
                    Some(TypeKind::Path { args: Some(args), .. }) => args.as_slice(),
                    _ => &[],
                };
                self.interface(*def, args, present, at)
            }
            Ty::Option(_) => Value::None,
            _ => Value::Error,
        }
    }

    /// The keys a collection type states, and whether they are more than positions.
    pub(super) fn keys(&mut self, written: &'a TypeExpr) -> Option<(Vec<Key>, bool)> {
        match &written.kind {
            TypeKind::List { len: Some(len), .. } => {
                let value = self.eval(len);
                let value = self.early(value, len.span);
                match value.plain() {
                    Value::Int(n) => Some(((0..*n).map(Key::Int).collect(), false)),
                    Value::Error => None,
                    _ => {
                        self.too_late(&value, len.span);
                        None
                    }
                }
            }
            TypeKind::Map { key, .. } => match &**key {
                MapKey::Type(ty) => {
                    let TypeKind::Path { path, .. } = &ty.kind else {
                        return None;
                    };
                    let def = self.declared(Space::Value, path)?;
                    let (_, variants) = self.w.signatures.enums.get(&def)?;
                    let keys = variants.iter().enumerate();
                    let keys = keys.map(|(i, v)| {
                        Key::Variant(u32::try_from(i).unwrap_or(u32::MAX), v.name.as_str().into())
                    });
                    Some((keys.collect(), true))
                }
                MapKey::Keys(e) => {
                    let value = self.eval(e);
                    let items = match value.plain() {
                        Value::List(items) => Arc::clone(items),
                        Value::Error => return None,
                        _ => {
                            self.too_late(&value, e.span);
                            return None;
                        }
                    };
                    let mut keys = Vec::with_capacity(items.len());
                    for item in items.iter() {
                        let key = self.w.key(item)?;
                        if keys.contains(&key) {
                            self.report(
                                codes::DUPLICATE_KEY,
                                e.span,
                                format!("the key `{key}` stands here twice"),
                            );
                            return None;
                        }
                        keys.push(key);
                    }
                    let positions = keys.iter().enumerate().all(|(i, k)| *k == Key::index(i));
                    keys.sort();
                    Some((keys, !positions))
                }
            },
            _ => None,
        }
    }

    /// A value of an interface with new points and fields for its members.
    pub(super) fn interface(
        &mut self,
        def: DefId,
        args: &'a [ast::Arg],
        present: &[&str],
        at: &Place,
    ) -> Value {
        let given: Vec<(Arc<str>, Value)> = args
            .iter()
            .filter_map(|a| Some((a.name.as_ref()?.name.as_str().into(), self.eval(&a.value))))
            .collect();
        if given.iter().any(|(_, v)| v.is_error()) {
            return Value::Error;
        }
        self.interface_with(def, given, present, at)
    }

    fn interface_with(
        &mut self,
        def: DefId,
        mut given: Vec<(Arc<str>, Value)>,
        present: &[&str],
        at: &Place,
    ) -> Value {
        if self.w.is_unusable(def) {
            return Value::Error;
        }
        let StmtKind::Interface(decl) = &self.w.program.stmt(def).kind else {
            return Value::Error;
        };
        let Some(sig) = self.w.signatures.interfaces.get(&def).cloned() else {
            return Value::Error;
        };
        let file = self.w.program.def(def).file;
        // One that is written in a `connect` has no place of its own.
        if !at.path.segs().is_empty() {
            self.out.interfaces.push((at.path.clone(), def));
        }
        self.in_file(file, |s| {
            let mut params = Vec::new();
            for param in &sig.params {
                let Some(name) = param.name.as_deref() else {
                    continue;
                };
                let value = match (given.iter().position(|(n, _)| &**n == name), param.default) {
                    (Some(i), _) => coerce(given.swap_remove(i).1, &param.ty),
                    (None, Some(default)) => s.default_value(file, def, default, &param.ty),
                    (None, None) => return Value::Error,
                };
                s.locals.insert(param.span, value.clone());
                params.push((name.into(), value));
            }
            let mut members: Vec<(Arc<str>, Value)> = Vec::new();
            let mut fields: Vec<(Arc<str>, Value)> = Vec::new();
            for member in &sig.members {
                let net = decl.nets.iter().find(|n| n.name.name == member.name);
                let nested = decl
                    .members
                    .iter()
                    .find(|m| !m.is_field && m.name.name == member.name);
                let written = net.and_then(|n| n.ty.as_ref()).or(nested.map(|m| &m.ty));
                let place = at.below(at.path.child(member.name.as_str()));
                let value = match &member.ty {
                    Ty::Option(inner) if present.contains(&member.name.as_str()) => {
                        s.make(inner, written.and_then(option_type), &[], &place)
                    }
                    ty => s.make(ty, written, &[], &place),
                };
                let attach = net.map(|n| &n.attach).or(nested.map(|m| &m.attach));
                if let Some(attach) = attach {
                    s.state(&value, attach, Some(at.loc));
                }
                s.locals.insert(member.span, value.clone());
                members.push((member.name.as_str().into(), value));
            }
            for field in &sig.fields {
                let index = s.cell(at.path.child(field.name.as_str()), CellRole::Field, at.loc);
                let value = Value::from(Sym::Cell(CellRef::Own(index), None));
                s.locals.insert(field.span, value.clone());
                fields.push((field.name.as_str().into(), value));
            }
            for member in decl.members.iter().filter(|m| m.is_field) {
                let Some(default) = &member.default else { continue };
                let left = fields
                    .iter()
                    .find(|(n, _)| **n == *member.name.name)
                    .map(|(_, v)| v.clone());
                let right = s.eval(default);
                let loc = s.w.loc(file, default.span);
                s.relate(left.as_ref(), &right, Narrows::Left, loc);
            }
            for relation in &decl.relations {
                s.relation(relation, relation.left.span);
            }
            Value::Bundle(Arc::new(Bundle {
                def,
                params,
                members,
                fields,
            }))
        })
    }

    pub(super) fn cell(&mut self, path: Path, role: CellRole, loc: Loc) -> u32 {
        let index = u32::try_from(self.out.cells.len()).unwrap_or(u32::MAX);
        self.out.cells.push(Cell { path, role, loc });
        index
    }

    /// `I2C { sda: a, speed: 100kHz }`: as the initializer of a `let` its nets have the name of that.
    pub(super) fn pack(&mut self, e: &'a Expr, base: &'a Expr, record: &'a Record) -> Value {
        let (name, args) = match &base.kind {
            ExprKind::Call { callee, args } => (&**callee, args.as_slice()),
            _ => (base, &[][..]),
        };
        let Some(super::Ref::Def(def)) = self.w.reference(self.file, name.id) else {
            return Value::Error;
        };
        let role = match self.path {
            Some(_) if !self.in_place => PointRole::Member,
            _ => PointRole::InPlace,
        };
        let path = self.path.clone().unwrap_or_default();
        let present: Vec<&str> = record
            .entries
            .iter()
            .filter_map(named_entry)
            .map(|(n, _)| n)
            .collect();
        let place = Place {
            path,
            role,
            loc: self.w.loc(self.file, e.span),
            unused: false,
        };
        let value = self.interface(*def, args, &present, &place);
        self.body.later_records.push((value.clone(), record, self.file));
        value
    }

    // ---- records after nets, ports and packs ----------------------------------------------------------------------------------

    /// The entries of a record: fields narrow, points join, `Some` was read when the points were made.
    pub(super) fn narrow(&mut self, value: &Value, record: &'a Record) {
        for entry in &record.entries {
            let loc = self.w.loc(self.file, entry.span);
            match &entry.kind {
                EntryKind::Rest => {}
                EntryKind::Value(e) if !matches!(value.plain(), Value::Bundle(_)) => {
                    let point = self.eval(e);
                    self.connect(value, &point, loc, entry.span);
                }
                EntryKind::Keyed { key, value: e } => {
                    let target = self.inside(value, key);
                    self.join(&target, e, loc, entry.span);
                }
                _ => {
                    let Some((name, e)) = named_entry(entry) else {
                        continue;
                    };
                    self.narrow_entry(value, name, e, loc, entry.span);
                }
            }
        }
    }

    fn narrow_entry(&mut self, value: &Value, name: &str, e: &'a Expr, loc: Loc, at: Span) {
        if let Some(items) = value.elements() {
            for (_, item) in items {
                self.narrow_entry(&item, name, e, loc, at);
            }
            return;
        }
        let some = matches!(
            self.w.reference(self.file, e.id),
            Some(super::Ref::Builtin("Some" | "None"))
        );
        if value.is_error() || some {
            return;
        }
        let target = self.member(value, name, at);
        match target.plain() {
            Value::Sym(_) => {
                let bound = self.eval(e);
                self.relate(Some(&target), &bound, Narrows::Left, loc);
            }
            Value::Later(phase) => {
                self.report(codes::PHASE_TOO_LATE, at, later_message(*phase));
            }
            _ => self.join(&target, e, loc, at),
        }
    }

    /// The part of an interface value a key like `cs[0]` names.
    fn inside(&mut self, value: &Value, key: &'a Expr) -> Value {
        match &key.kind {
            ExprKind::Name(path) => match path.last() {
                Some(name) => self.member(value, &name.name, name.span),
                None => Value::Error,
            },
            ExprKind::Member { base, member } => {
                let base = self.inside(value, base);
                self.member(&base, &member.name, member.span)
            }
            ExprKind::Index { base, keys } => {
                let base = self.inside(value, base);
                self.index(&base, keys)
            }
            _ => Value::Error,
        }
    }

    /// Connects a port or member to what is written for it: `nc`, a block for the members, or points.
    pub(super) fn join(&mut self, target: &Value, e: &'a Expr, loc: Loc, at: Span) {
        match &e.kind {
            ExprKind::Nc => {
                let loc = self.w.loc(self.file, e.span);
                for point in points_of(target) {
                    self.out.matches.push(Match::Nc(point, loc));
                }
            }
            ExprKind::Record(record) => {
                self.narrow(target, record);
                if let Some(rest) = record.entries.iter().find(|e| matches!(e.kind, EntryKind::Rest)) {
                    let loc = self.w.loc(self.file, rest.span);
                    let points = points_of(target).into_iter().map(|p| Match::Rest(p, loc));
                    self.out.matches.extend(points);
                }
            }
            _ => {
                let value = self.eval(e);
                self.connect(target, &value, loc, at);
            }
        }
    }

    // ---- connecting -------------------------------------------------------------------------------------------------------------------

    /// Makes two operands one net, element by element where they are collections (spec 7.6).
    pub(super) fn connect(&mut self, a: &Value, b: &Value, loc: Loc, at: Span) -> bool {
        let (a, b) = (a.plain(), b.plain());
        match (a, b) {
            (Value::Error | Value::None | Value::Nc, _) | (_, Value::Error | Value::None | Value::Nc) => {
                if a.is_error() || b.is_error() {
                    self.name_broken(&[a.clone(), b.clone()]);
                }
                return true;
            }
            (Value::Point(x), Value::Point(y)) => {
                self.out.links.push(Link { a: *x, b: *y, loc });
                return true;
            }
            (Value::Bundle(x), Value::Bundle(y)) => {
                if x.params != y.params {
                    let message = self.different(&x.params, &y.params);
                    self.report(codes::CONNECT_KIND_MISMATCH, at, message);
                    self.name_broken(&[a.clone(), b.clone()]);
                    return false;
                }
                for (name, member) in &x.members {
                    if let Some((_, other)) = y.members.iter().find(|(n, _)| n == name) {
                        self.connect(member, other, loc, at);
                    }
                }
                for (name, field) in &x.fields {
                    let other = y.fields.iter().find(|(n, _)| n == name);
                    if let (Value::Sym(x), Some((_, Value::Sym(y)))) = (field, other)
                        && let (Sym::Cell(x, _), Sym::Cell(y, _)) = (&**x, &**y)
                    {
                        self.out.joins.push((*x, *y, loc));
                    }
                }
                return true;
            }
            _ => {}
        }
        let (deep_a, deep_b) = (depth(a), depth(b));
        if deep_a == 0 && deep_b == 0 {
            // A query as an operand, or a point nobody knows yet.
            self.name_broken(&[a.clone(), b.clone()]);
            return true;
        }
        if deep_a == deep_b {
            let (Some(x), Some(y)) = (a.elements(), b.elements()) else {
                return true;
            };
            let positional = |v: &Value| matches!(v, Value::List(_));
            let same = x.len() == y.len() && x.iter().zip(&y).all(|(x, y)| x.0 == y.0);
            if !same || positional(a) != positional(b) {
                let message = format!(
                    "{} and {} have different keys",
                    shape(a, x.len()),
                    shape(b, y.len())
                );
                self.report(codes::BROADCAST_KEYS, at, message);
                self.name_broken(&[a.clone(), b.clone()]);
                return false;
            }
            return x
                .iter()
                .zip(&y)
                .all(|((_, x), (_, y))| self.connect(x, y, loc, at));
        }
        let (many, one) = if deep_a > deep_b { (a, b) } else { (b, a) };
        let items = many.elements().unwrap_or_default();
        items.iter().all(|(_, item)| self.connect(item, one, loc, at))
    }

    /// Says which parameter keeps two interface values apart.
    fn different(&self, a: &[(Arc<str>, Value)], b: &[(Arc<str>, Value)]) -> String {
        let other = |name: &str| b.iter().find(|(n, _)| &**n == name).map(|(_, v)| v);
        let found = a.iter().find(|(name, value)| other(name) != Some(value));
        let shown = found.and_then(|(name, value)| Some((name, self.show(value)?, self.show(other(name)?)?)));
        match shown {
            Some((name, x, y)) => {
                format!("the interfaces do not fit: `{name}` is {x} on one side and {y} on the other")
            }
            None => "the two interfaces have different parameters".to_owned(),
        }
    }
    /// Points a statement with an error names count as matched.
    pub(super) fn name_broken(&mut self, values: &[Value]) {
        for value in values {
            let points = points_of(value).into_iter().map(Match::Broken);
            self.out.matches.extend(points);
        }
    }

    // ---- fields ---------------------------------------------------------------------------------------------------------------------------

    /// States that a field lies in a value, with the wish and the reason of the value.
    pub(super) fn relate(&mut self, left: Option<&Value>, right: &Value, narrows: Narrows, loc: Loc) {
        let Some(left) = left else { return };
        if let (Some(items), None) = (left.elements(), right.elements()) {
            for (_, item) in items {
                self.relate(Some(&item), right, narrows, loc);
            }
            return;
        }
        let (Some(left), Some(value)) = (self.sym(left), self.sym(right)) else {
            return;
        };
        if left.later().is_some() || value.later().is_some() {
            return;
        }
        let mut because = None;
        if let Value::Noted(noted) = right {
            because.clone_from(&noted.because);
            if let (Some(wish), Sym::Cell(cell, _)) = (&noted.prefer, &left) {
                self.out.preferences.push(Preference {
                    cell: *cell,
                    wish: wish.clone(),
                    must: value.clone(),
                    loc,
                    guard: self.body.guard,
                });
            }
        }
        self.out.relations.push(Relation {
            left,
            right: value,
            narrows,
            loc,
            guard: self.body.guard,
            because,
            up: 0,
        });
    }

    pub(super) fn relation(&mut self, relation: &'a ast::Relation, at: Span) {
        let left = self.eval(&relation.left);
        let right = self.eval(&relation.right);
        let later = match left.plain() {
            Value::Later(phase) => Some(*phase),
            Value::Kernel(_) => Some(Phase::Geometry),
            _ => None,
        };
        if let Some(phase) = later {
            if phase >= Phase::Geometry {
                self.report(codes::PHASE_TOO_LATE, relation.left.span, later_message(phase));
            }
            return;
        }
        let narrows = match relation.op {
            ast::RelationOp::Equal => Narrows::Both,
            ast::RelationOp::In => Narrows::Left,
        };
        let loc = self.w.loc(
            self.file,
            Span {
                end: relation.right.span.end,
                ..at
            },
        );
        self.relate(Some(&left), &right, narrows, loc);
    }

    pub(super) fn point_member(&mut self, point: PointRef, name: &str) -> Value {
        let Some(kind) = self.kind_of(point) else {
            return Value::Error;
        };
        // To a transform a pin is known by the name its part gives it.
        if name == "name"
            && self.body.making.is_some()
            && let PointRef::Child(child, _) = point
            && let (Some(path), Some(of)) = (self.point_path(point), self.child_path(child))
        {
            return Value::text(path.below(&of).unwrap_or(path).to_string());
        }
        let Some(sig) = self.w.signatures.interfaces.get(&kind) else {
            return Value::Error;
        };
        let Some(index) = sig.fields.iter().position(|f| f.name == name) else {
            // Which name a net gets is known once all of them are joined.
            return match name {
                "name" | "fields" => Value::Later(Phase::Selection),
                _ => Value::Error,
            };
        };
        if let StmtKind::Connection(connection) = &self.w.program.stmt(kind).kind
            && let Some(result) = connection.fields.get(index).and_then(|f| f.default.as_ref())
        {
            // `= routed()`: an engine finds it (spec 7.7).
            let file = self.w.program.def(kind).file;
            if let Value::Kernel(_) | Value::Later(_) = self.in_file(file, |s| s.eval(result)) {
                return Value::Later(Phase::Geometry);
            }
        }
        let field = u16::try_from(index).unwrap_or(u16::MAX);
        Sym::Cell(CellRef::Net(point, field), None).into()
    }

    // ---- meanings ----------------------------------------------------------------------------------------------------------------------------

    /// States the meanings of `is` and `can` on every point of a value. `loc` stands for places in a shared declaration.
    pub(super) fn state(&mut self, value: &Value, attach: &'a Attach, loc: Option<Loc>) {
        if attach.is.is_empty() && attach.can.is_none() {
            return;
        }
        let points = points_of(value);
        let offers = attach.can.iter().flatten().map(|m| (m, true));
        for (written, offer) in attach.is.iter().map(|m| (m, false)).chain(offers) {
            let Some(meaning) = self.meaning(written) else {
                continue;
            };
            let loc = loc.unwrap_or_else(|| self.w.loc(self.file, written.span));
            for point in &points {
                self.out.meanings.push(Stated {
                    meaning: meaning.clone(),
                    on: Bearer::Point(*point),
                    offer,
                    loc,
                });
                if !offer {
                    self.imply(&meaning, &Value::Point(*point), loc);
                }
            }
        }
    }

    /// Applies the bodies of a meaning and of those it implies to a subject.
    pub(super) fn imply(&mut self, meaning: &MeaningRef, subject: &Value, loc: Loc) {
        for implied in self.w.implied(meaning) {
            let Some((_, body)) = self.w.meaning_parts(&implied) else {
                continue;
            };
            if body.is_empty() {
                continue;
            }
            // The front end notes `self` at the name of the meaning.
            if let StmtKind::Meaning(decl) = &self.w.program.stmt(implied.def).kind {
                self.locals.insert(decl.name.span, subject.clone());
            }
            self.apply_meaning(&implied, body, subject, loc);
        }
    }

    /// Applies the body of the meaning a purpose states to its part (spec 9.4).
    pub(super) fn imply_purpose(&mut self, purpose: &Struct, identity: Arc<Identity>, loc: Loc) {
        let (Some(part), Some(meaning)) = (purpose.field("part"), purpose.field("meaning")) else {
            return;
        };
        let Value::Meaning(meaning, args) = meaning.plain() else {
            return;
        };
        let StmtKind::Meaning(decl) = &self.w.program.stmt(meaning.def).kind else {
            return;
        };
        if decl.params.is_empty() || decl.body.is_empty() {
            return;
        }
        self.locals.insert(decl.name.span, part.clone());
        for param in &decl.params {
            let Some(name) = &param.name else { continue };
            let given = args.iter().find(|(n, _)| **n == *name.name);
            let value = given.map_or(Value::Error, |(_, v)| v.clone());
            self.locals.insert(name.span, value);
        }
        let outer = self.body.by.replace(identity);
        self.apply_meaning(meaning, &decl.body, part, loc);
        self.body.by = outer;
    }

    fn apply_meaning(&mut self, meaning: &MeaningRef, body: &'a [ast::Stmt], subject: &Value, loc: Loc) {
        let outer = self.body.origin.replace(loc);
        let around = self.body.meaning.replace(meaning.clone());
        self.in_file(self.w.program.def(meaning.def).file, |s| {
            s.elements.push(subject.clone());
            for stmt in body.iter().filter(|b| !b.broken) {
                match &stmt.kind {
                    StmtKind::Relation(r) => {
                        let left = s.eval(&r.left);
                        let right = s.eval(&r.right);
                        let narrows = match r.op {
                            ast::RelationOp::Equal => Narrows::Both,
                            ast::RelationOp::In => Narrows::Left,
                        };
                        s.relate(Some(&left), &right, narrows, loc);
                    }
                    StmtKind::Expr(e) => {
                        let value = s.eval(e);
                        s.emit(&value, loc);
                    }
                    _ => {}
                }
            }
        });
        self.body.origin = outer;
        self.body.meaning = around;
    }

    pub(super) fn meaning(&mut self, written: &'a WrittenMeaning) -> Option<MeaningRef> {
        let def = self.declared(Space::Meaning, &written.path)?;
        let number = written
            .args
            .as_ref()
            .and_then(|a| a.first())
            .and_then(|a| match self.eval(&a.value) {
                Value::Int(i) => Some(i),
                _ => None,
            });
        Some(MeaningRef {
            def,
            number,
            members: written.members.iter().map(|m| m.name.as_str().into()).collect(),
        })
    }

    /// `x is M + N`: decided on the finished nets.
    pub(super) fn is(&mut self, subject: &Value, meanings: &'a [WrittenMeaning]) -> Value {
        if subject.is_error() {
            return Value::Error;
        }
        let meanings: Vec<MeaningRef> = meanings.iter().filter_map(|m| self.meaning(m)).collect();
        if let Some(answer) = self.meant(subject, &meanings) {
            return answer;
        }
        super::Cond::Is(Arc::new(subject.clone()), meanings.into()).into()
    }

    fn declared(&self, space: Space, path: &[ast::Ident]) -> Option<DefId> {
        self.w.declared(self.file, space, path)
    }
}

impl<'a> World<'a> {
    /// The declaration a path names from `file`.
    pub(in super::super::super) fn declared(
        &self,
        file: super::FileIx,
        space: Space,
        path: &[ast::Ident],
    ) -> Option<DefId> {
        let (last, before) = path.split_last()?;
        let implied = match self.program.file(file).facet {
            Some((facet, _)) => self.program.implied([facet]),
            None => Vec::new(),
        };
        let Some(first) = before.first() else {
            return match self.program.lookup(file, &implied, space, &last.name) {
                Found::Def(def) => Some(def),
                _ => None,
            };
        };
        match self.program.lookup(file, &implied, Space::Value, &first.name) {
            Found::Space(file) => self
                .program
                .file(file)
                .declared(space, &last.name)
                .first()
                .copied(),
            _ => None,
        }
    }

    /// The parents and the body of a meaning or a member of one.
    pub(super) fn meaning_parts(
        &self,
        meaning: &MeaningRef,
    ) -> Option<(&'a [WrittenMeaning], &'a [ast::Stmt])> {
        let StmtKind::Meaning(decl) = &self.program.stmt(meaning.def).kind else {
            return None;
        };
        let mut at: Option<&'a MeaningMember> = None;
        let mut members = decl.members.as_slice();
        for name in &meaning.members {
            let member = members.iter().find(|m| *m.name.name == **name)?;
            members = &member.members;
            at = Some(member);
        }
        Some(match at {
            Some(member) => (&member.parents, &member.body),
            None => (&decl.parents, &decl.body),
        })
    }

    /// A meaning with every meaning it implies, itself first.
    pub fn implied(&self, meaning: &MeaningRef) -> Vec<MeaningRef> {
        let mut out = vec![meaning.clone()];
        let mut next = 0;
        while let Some(at) = out.get(next).cloned() {
            next += 1;
            let Some((parents, _)) = self.meaning_parts(&at) else {
                continue;
            };
            let file = self.program.def(at.def).file;
            for parent in parents {
                let Some(def) = self.declared(file, Space::Meaning, &parent.path) else {
                    continue;
                };
                let parent = MeaningRef {
                    def,
                    number: None,
                    members: parent.members.iter().map(|m| m.name.as_str().into()).collect(),
                };
                if !out.contains(&parent) {
                    out.push(parent);
                }
            }
        }
        out
    }
}

pub(in super::super) fn later_message(phase: Phase) -> &'static str {
    match phase {
        Phase::Parameters | Phase::Fields => {
            "this is known only once the fields have settled; structure is decided before"
        }
        Phase::Selection => "this is known only once parts are selected",
        Phase::Geometry => "this is known only once the geometry is solved",
        Phase::Analysis => "this is known only after the analysis",
    }
}

fn shape(value: &Value, len: usize) -> String {
    match value {
        Value::List(_) => format!("a list of {len}"),
        _ => format!("a keyed collection of {len}"),
    }
}

/// How many collections are around the elements of a value.
pub(super) fn depth(value: &Value) -> usize {
    match value.plain() {
        Value::List(items) => 1 + items.first().map_or(0, depth),
        Value::Map(entries) => 1 + entries.first().map_or(0, |(_, v)| depth(v)),
        _ => 0,
    }
}

/// Every connection point in a value.
pub(in super::super) fn points_of(value: &Value) -> Vec<PointRef> {
    fn walk(value: &Value, out: &mut Vec<PointRef>) {
        match value.plain() {
            Value::Point(p) => out.push(*p),
            Value::List(items) => items.iter().for_each(|v| walk(v, out)),
            Value::Map(entries) => entries.iter().for_each(|(_, v)| walk(v, out)),
            Value::Bundle(b) => b.members.iter().for_each(|(_, v)| walk(v, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(value, &mut out);
    out
}

/// `T` of `[T; n]` and `{K: T}`.
pub(super) fn element_type(ty: &TypeExpr) -> Option<&TypeExpr> {
    match &ty.kind {
        TypeKind::List { element, .. } => Some(element),
        TypeKind::Map { value, .. } => Some(value),
        _ => None,
    }
}

/// `T` of `Option<T>`.
fn option_type(ty: &TypeExpr) -> Option<&TypeExpr> {
    match &ty.kind {
        TypeKind::Path { types, .. } => types.first(),
        _ => None,
    }
}
