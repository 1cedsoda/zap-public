//! Patterns: what they bind, and whether the arms of a `match` cover every value (spec section 4.5).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_syntax::ast::{self, Arm, Expr, ExprKind, Ident, Pattern, PatternField, PatternKind};

use super::super::codes;
use super::super::program::{DefId, DefKind, Found, Space};
use super::super::sig::{Member, ParamSig};
use super::super::ty::{Key, Ty};
use super::Checker;
use super::fits::substitute;

/// A pattern reduced to what coverage needs.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Shape {
    /// Fits every value.
    Any,
    Of(String, Vec<Shape>),
    Or(Vec<Shape>),
}

/// The constructors of a type with their parts, if they can be listed.
type Constructors = Option<Vec<(String, Vec<Ty>)>>;

impl<'p> Checker<'p> {
    /// The names a pattern binds with their types.
    pub(super) fn pattern_types(&mut self, pattern: &'p Pattern, ty: &Ty) -> BTreeMap<String, Ty> {
        let binds = self.pattern(pattern, ty);
        binds.into_iter().map(|(name, ty)| (name.name, ty)).collect()
    }

    pub(super) fn pattern(&mut self, pattern: &'p Pattern, ty: &Ty) -> Vec<(Ident, Ty)> {
        let mut out = Vec::new();
        self.pattern_into(pattern, ty, &mut out);
        let mut seen: BTreeMap<&str, &Ident> = BTreeMap::new();
        let mut twice = Vec::new();
        for (name, _) in &out {
            if let Some(first) = seen.insert(&name.name, name) {
                twice.push((name.clone(), first.span));
            }
        }
        for (name, first) in twice {
            self.duplicate(&name, first);
        }
        out
    }

    fn pattern_into(&mut self, pattern: &'p Pattern, ty: &Ty, out: &mut Vec<(Ident, Ty)>) {
        match &pattern.kind {
            PatternKind::Wildcard | PatternKind::Rest | PatternKind::Error => {}
            PatternKind::Literal(e) => {
                self.expect(e, ty);
            }
            PatternKind::Name(path) => {
                let none = matches!(ty, Ty::Option(_)) && matches!(path.as_slice(), [n] if n.name == "None");
                if none || self.variant_of(path, ty).is_some() {
                    return;
                }
                match path.as_slice() {
                    [name] => out.push((name.clone(), ty.clone())),
                    _ => self.no_variant(path, ty),
                }
            }
            PatternKind::Indexed { name, keys } => {
                let mut types: Vec<Ty> = keys.iter().map(|k| self.expect(k, &Ty::Any)).collect();
                let key = match types.len() {
                    1 => types.remove(0),
                    _ => Ty::Tuple(types.into()),
                };
                let ty = Ty::Map(Key::Of(Arc::new(key)), Arc::new(ty.clone()));
                out.push((name.clone(), ty));
            }
            PatternKind::Tuple(items) => match ty {
                Ty::Tuple(types) if types.len() == items.len() => {
                    for (item, ty) in items.iter().zip(types.iter()) {
                        self.pattern_into(item, ty, out);
                    }
                }
                t => {
                    if !t.is_open() {
                        let message = format!("a tuple of {} does not fit {}", items.len(), self.show(t));
                        self.error(codes::TYPE_MISMATCH, pattern.span, message);
                    }
                    items.iter().for_each(|p| self.pattern_into(p, &Ty::Error, out));
                }
            },
            PatternKind::Or(items) => {
                let mut first: Option<BTreeMap<String, Ty>> = None;
                for item in items {
                    let mut binds = Vec::new();
                    self.pattern_into(item, ty, &mut binds);
                    let names = binds.iter().map(|(n, t)| (n.name.clone(), t.clone())).collect();
                    match &first {
                        None => {
                            first = Some(names);
                            out.extend(binds);
                        }
                        Some(first) if first.keys().ne(names.keys()) => self.error(
                            codes::TYPE_MISMATCH,
                            item.span,
                            "every alternative binds the same names",
                        ),
                        Some(_) => {}
                    }
                }
            }
            PatternKind::Call { path, fields } => {
                let data = self.data_of(path, ty);
                self.call_fields(pattern, data, fields, out);
            }
            PatternKind::Record { path, fields, rest } => {
                self.record_pattern(pattern, path, ty, fields, *rest, out);
            }
        }
    }

    /// The variant a path names in the enum `ty`.
    fn variant_of(&mut self, path: &[Ident], ty: &Ty) -> Option<(DefId, usize)> {
        let last = path.last()?;
        let name = &last.name;
        let Ty::Enum(def, _) = ty.plain() else {
            return None;
        };
        if path.len() == 2 && self.p.def(*def).name != path[0].name || path.len() > 2 {
            return None;
        }
        let index = self.variants(*def).1.iter().position(|v| v.name == *name)?;
        if self.quiet == 0 {
            let types = &mut self.types[self.at.file.0 as usize];
            types.variants.insert(last.span, (*def, index));
        }
        Some((*def, index))
    }

    fn no_variant(&mut self, path: &[Ident], ty: &Ty) {
        if let Some(name) = path.last()
            && !ty.is_open()
        {
            let message = format!("{} has no variant `{}`", self.show(ty), name.name);
            self.error(codes::NAME_UNRESOLVED, name.span, message);
        }
    }

    /// The data of the variant or struct a pattern names; `None` after a finding.
    fn data_of(&mut self, path: &'p [Ident], ty: &Ty) -> Option<Vec<ParamSig>> {
        if ty.is_open() {
            return None;
        }
        if let (Ty::Option(t), [name]) = (ty, path)
            && matches!(name.name.as_str(), "Some" | "None")
        {
            let some = ParamSig {
                name: None,
                ty: (**t).clone(),
                default: None,
                ambient: false,
                resolved: false,
                key: false,
                rest: false,
                span: name.span,
            };
            return Some(if name.name == "Some" {
                vec![some]
            } else {
                Vec::new()
            });
        }
        let (args, generics, data) = match (ty.plain(), path) {
            (Ty::Enum(_, args), _) if self.variant_of(path, ty).is_some() => {
                let (def, index) = self.variant_of(path, ty)?;
                let (generics, variants) = self.variants(def);
                (args, generics, variants[index].data.clone())
            }
            (Ty::Struct(def, args), path) if path.last().is_some_and(|n| self.p.def(*def).name == n.name) => {
                let sig = self.structure(*def);
                (args, sig.generics.clone(), sig.fields.clone())
            }
            (Ty::Enum(..), _) => {
                self.no_variant(path, ty);
                return None;
            }
            (t, path) => {
                if let Some(name) = path.last() {
                    let message = format!("`{}` does not fit {}", name.name, self.show(t));
                    self.error(codes::TYPE_MISMATCH, name.span, message);
                }
                return None;
            }
        };
        let to = generics.into_iter().zip(args.iter().cloned()).collect();
        let with = |p: ParamSig| ParamSig {
            ty: substitute(&p.ty, &to),
            ..p
        };
        Some(data.into_iter().map(with).collect())
    }

    /// `Bench(v)`, `pack(cells: n, v: v)`.
    fn call_fields(
        &mut self,
        pattern: &'p Pattern,
        data: Option<Vec<ParamSig>>,
        fields: &'p [PatternField],
        out: &mut Vec<(Ident, Ty)>,
    ) {
        let Some(data) = data else {
            fields
                .iter()
                .for_each(|f| self.pattern_into(&f.pattern, &Ty::Error, out));
            return;
        };
        let mut given: BTreeSet<usize> = BTreeSet::new();
        let mut rest = false;
        for (at, field) in fields.iter().enumerate() {
            if field.pattern.kind == PatternKind::Rest {
                rest = true;
                continue;
            }
            let index = match &field.name {
                Some(name) => data.iter().position(|p| p.is(&name.name)),
                None => (at < data.len()).then_some(at),
            };
            match index {
                Some(index) => {
                    given.insert(index);
                    self.pattern_into(&field.pattern, &data[index].ty, out);
                }
                None => {
                    self.error(
                        codes::TYPE_UNKNOWN_FIELD,
                        field.pattern.span,
                        "the variant has no such data",
                    );
                    self.pattern_into(&field.pattern, &Ty::Error, out);
                }
            }
        }
        if !rest && given.len() < data.len() && fields.len() < data.len() {
            self.error(
                codes::TYPE_MISSING_FIELD,
                pattern.span,
                "the pattern leaves data out; write `..` for it",
            );
        }
    }

    /// `Mains { v, .. }`, `Cell { v: x, n }`, `I2C { sda, .. }`.
    fn record_pattern(
        &mut self,
        pattern: &'p Pattern,
        path: &'p [Ident],
        ty: &Ty,
        fields: &'p [PatternField],
        rest: bool,
        out: &mut Vec<(Ident, Ty)>,
    ) {
        let of_interface = match ty {
            Ty::Interface(def) => Some(*def),
            _ => None,
        };
        let members: Option<Vec<(String, Ty)>> = match of_interface {
            Some(def) => {
                if let Some(name) = path.last()
                    && name.name != self.p.def(def).name
                {
                    let message = format!("`{}` does not fit {}", name.name, self.show(ty));
                    self.error(codes::TYPE_MISMATCH, name.span, message);
                }
                let named = |m: &Member| (m.name.clone(), m.ty.clone());
                Some(self.interface(def).members.iter().map(named).collect())
            }
            None => self
                .data_of(path, ty)
                .map(|data| data.into_iter().filter_map(|p| Some((p.name?, p.ty))).collect()),
        };
        let Some(members) = members else {
            fields
                .iter()
                .for_each(|f| self.pattern_into(&f.pattern, &Ty::Error, out));
            return;
        };
        let mut given: BTreeSet<&str> = BTreeSet::new();
        for field in fields {
            // `{ v }` binds `v`.
            let name = field.name.as_ref().or(match &field.pattern.kind {
                PatternKind::Name(path) => path.first(),
                _ => None,
            });
            let Some(name) = name else { continue };
            given.insert(&name.name);
            let interface_field = of_interface.and_then(|def| {
                let sig = self.interface(def);
                sig.fields
                    .iter()
                    .find(|m| m.name == name.name)
                    .map(|m| m.ty.clone())
            });
            let member = members
                .iter()
                .find(|(n, _)| *n == name.name)
                .map(|(_, t)| t.clone());
            let member = member.or(interface_field);
            if member.is_none() {
                match of_interface {
                    Some(_) => self.unknown_member(ty, name),
                    None => {
                        let message = format!("there is no field `{}`", name.name);
                        self.error(codes::TYPE_UNKNOWN_FIELD, name.span, message);
                    }
                }
            }
            let member = member.unwrap_or(Ty::Error);
            if field.name.is_none() {
                out.push((name.clone(), member));
            } else {
                self.pattern_into(&field.pattern, &member, out);
            }
        }
        let missing: Vec<&str> = members
            .iter()
            .map(|(n, _)| n.as_str())
            .filter(|n| !given.contains(n))
            .collect();
        if !rest && !missing.is_empty() {
            let message = format!("the pattern leaves out {}; write `..` for it", missing.join(", "));
            self.error(codes::TYPE_MISSING_FIELD, pattern.span, message);
        }
    }

    // ---- coverage ------------------------------------------------------------------------------------------------

    pub(super) fn coverage(&mut self, e: &Expr, ty: &Ty, arms: &'p [Arm]) {
        if ty.is_open() {
            return;
        }
        let mut rows: Vec<Vec<Shape>> = Vec::new();
        for arm in arms {
            let row = vec![self.shape(&arm.pattern, ty)];
            if !self.useful(&rows, &row, std::slice::from_ref(ty)) {
                self.report(zap_base::diag::Diagnostic::warning(
                    codes::MATCH_UNREACHABLE,
                    arm.span,
                    "the arms above take every value of this one",
                ));
            }
            rows.push(row);
        }
        if self.useful(&rows, &[Shape::Any], std::slice::from_ref(ty)) {
            let missing: Vec<String> = match self.constructors(ty) {
                Some(all) => all
                    .into_iter()
                    .filter(|(name, parts)| {
                        let row = [Shape::Of(name.clone(), vec![Shape::Any; parts.len()])];
                        self.useful(&rows, &row, std::slice::from_ref(ty))
                    })
                    .map(|(name, _)| name)
                    .collect(),
                None => Vec::new(),
            };
            let message = if missing.is_empty() {
                "not every value has an arm; add `_ =>`".to_owned()
            } else {
                format!("there is no arm for {}", missing.join(", "))
            };
            self.error(codes::MATCH_NON_EXHAUSTIVE, e.span, message);
        }
    }

    fn constructors(&mut self, ty: &Ty) -> Constructors {
        Some(match ty {
            Ty::Bool => vec![("true".to_owned(), Vec::new()), ("false".to_owned(), Vec::new())],
            Ty::Option(t) => vec![
                ("Some".to_owned(), vec![(**t).clone()]),
                ("None".to_owned(), Vec::new()),
            ],
            Ty::Enum(def, args) => {
                let (generics, variants) = self.variants(*def);
                let to = generics.into_iter().zip(args.iter().cloned()).collect();
                let parts = |data: &[ParamSig]| data.iter().map(|p| substitute(&p.ty, &to)).collect();
                variants
                    .iter()
                    .map(|v| (v.name.clone(), parts(&v.data)))
                    .collect()
            }
            Ty::Tuple(items) => vec![(String::new(), items.to_vec())],
            Ty::Struct(def, args) => {
                let sig = self.structure(*def);
                let to = sig.generics.iter().cloned().zip(args.iter().cloned()).collect();
                let parts = sig.fields.iter().map(|p| substitute(&p.ty, &to)).collect();
                vec![(String::new(), parts)]
            }
            _ => return None,
        })
    }

    fn shape(&mut self, pattern: &'p Pattern, ty: &Ty) -> Shape {
        let ty = match ty {
            Ty::Choice(t) => t,
            t => t,
        };
        match &pattern.kind {
            PatternKind::Wildcard | PatternKind::Rest | PatternKind::Error | PatternKind::Indexed { .. } => {
                Shape::Any
            }
            PatternKind::Literal(e) => Shape::Of(literal(e), Vec::new()),
            PatternKind::Or(items) => Shape::Or(items.iter().map(|p| self.shape(p, ty)).collect()),
            PatternKind::Tuple(items) => {
                let types = match ty {
                    Ty::Tuple(types) => types.to_vec(),
                    _ => Vec::new(),
                };
                let part = |c: &mut Self, (i, p)| c.shape(p, types.get(i).unwrap_or(&Ty::Error));
                Shape::Of(
                    String::new(),
                    items.iter().enumerate().map(|item| part(self, item)).collect(),
                )
            }
            PatternKind::Name(path) => {
                let of_option = matches!(ty, Ty::Option(_)) && path.last().is_some_and(|n| n.name == "None");
                match path.last() {
                    Some(name) if of_option || self.variant_of(path, ty).is_some() => {
                        let parts = self.data_of_quietly(path, ty).len();
                        Shape::Of(name.name.clone(), vec![Shape::Any; parts])
                    }
                    _ => Shape::Any,
                }
            }
            PatternKind::Call { path, fields } | PatternKind::Record { path, fields, .. } => {
                let data = self.data_of_quietly(path, ty);
                let mut parts = vec![Shape::Any; data.len()];
                for (at, field) in fields.iter().enumerate() {
                    let by_name = |n: &Ident| data.iter().position(|p| p.is(&n.name));
                    let index = match &field.name {
                        Some(name) => by_name(name),
                        // `{ v }` binds and fits everything.
                        None if matches!(pattern.kind, PatternKind::Record { .. }) => None,
                        None => Some(at),
                    };
                    if let Some(index) = index.filter(|i| *i < data.len()) {
                        parts[index] = self.shape(&field.pattern, &data[index].ty);
                    }
                }
                let name = match ty {
                    Ty::Struct(..) => String::new(),
                    _ => path.last().map_or_else(String::new, |n| n.name.clone()),
                };
                Shape::Of(name, parts)
            }
        }
    }

    fn data_of_quietly(&mut self, path: &'p [Ident], ty: &Ty) -> Vec<ParamSig> {
        self.quietly(|c| c.data_of(path, ty)).unwrap_or_default()
    }

    /// Whether `row` takes a value that no row above takes (Maranget, "Warnings for pattern matching").
    fn useful(&mut self, rows: &[Vec<Shape>], row: &[Shape], types: &[Ty]) -> bool {
        let Some((first, rest)) = row.split_first() else {
            return rows.is_empty();
        };
        let (ty, rest_types) = match types.split_first() {
            Some((ty, rest)) => (ty.clone(), rest),
            None => (Ty::Error, &[][..]),
        };
        match first {
            Shape::Or(items) => items.iter().any(|item| {
                let mut row = vec![item.clone()];
                row.extend_from_slice(rest);
                self.useful(rows, &row, types)
            }),
            Shape::Of(name, parts) => {
                let constructors = self.constructors(&ty);
                let of = constructors
                    .and_then(|all| all.into_iter().find(|(n, _)| n == name))
                    .map_or_else(|| vec![Ty::Error; parts.len()], |(_, types)| types);
                let mut row = parts.clone();
                row.extend_from_slice(rest);
                let mut inner = of;
                inner.extend_from_slice(rest_types);
                self.useful(&specialize(rows, name, parts.len()), &row, &inner)
            }
            Shape::Any => {
                let used = heads(rows);
                match self.constructors(&ty) {
                    Some(all) if all.iter().all(|(n, _)| used.contains(n)) => {
                        all.into_iter().any(|(name, parts)| {
                            let mut row = vec![Shape::Any; parts.len()];
                            row.extend_from_slice(rest);
                            let rows = specialize(rows, &name, parts.len());
                            let mut inner = parts;
                            inner.extend_from_slice(rest_types);
                            self.useful(&rows, &row, &inner)
                        })
                    }
                    _ => {
                        let mut others = Vec::new();
                        for row in rows {
                            defaults(row, &mut others);
                        }
                        self.useful(&others, rest, rest_types)
                    }
                }
            }
        }
    }

    /// The type a pattern names, for `let S { .. } = x`.
    pub(super) fn pattern_hint(&mut self, pattern: &Pattern) -> Option<Ty> {
        let (PatternKind::Record { path, .. } | PatternKind::Call { path, .. }) = &pattern.kind else {
            return None;
        };
        match self.find(Space::Value, &path.last().filter(|_| path.len() == 1)?.name) {
            Found::Def(def) if self.p.def(def).kind == DefKind::Interface => Some(Ty::Interface(def)),
            _ => None,
        }
    }

    pub(super) fn arm_body(&mut self, body: &'p ast::Body, want: Option<&Ty>) -> Ty {
        match body {
            ast::Body::Expr(e) => match want {
                Some(want) => self.check(e, want),
                None => self.infer(e, None),
            },
            ast::Body::Block(stmts) => self.code_result(stmts, want),
        }
    }
}

fn literal(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Number(n) => n.clone(),
        ExprKind::Quantity { number, suffix } => format!("{number}{}", suffix.name),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Date(d) => d.clone(),
        ExprKind::Unary { operand, .. } => format!("-{}", literal(operand)),
        ExprKind::String(parts) => {
            let texts = parts.iter().filter_map(|p| match p {
                ast::StringPart::Text(t) => Some(t.as_str()),
                ast::StringPart::Expr(_) => None,
            });
            format!("{:?}", texts.collect::<String>())
        }
        _ => "?".to_owned(),
    }
}

/// The rows that take the constructor `name`, with its parts in place of the first column.
fn specialize(rows: &[Vec<Shape>], name: &str, parts: usize) -> Vec<Vec<Shape>> {
    let mut out = Vec::new();
    for row in rows {
        specialize_row(row, name, parts, &mut out);
    }
    out
}

fn specialize_row(row: &[Shape], name: &str, parts: usize, out: &mut Vec<Vec<Shape>>) {
    let Some((first, rest)) = row.split_first() else {
        return;
    };
    let mut new = match first {
        Shape::Any => vec![Shape::Any; parts],
        Shape::Of(n, inner) if n == name => inner.clone(),
        Shape::Of(..) => return,
        Shape::Or(items) => {
            for item in items {
                let mut row = vec![item.clone()];
                row.extend_from_slice(rest);
                specialize_row(&row, name, parts, out);
            }
            return;
        }
    };
    new.extend_from_slice(rest);
    out.push(new);
}

/// The rows whose first column takes everything, without it.
fn defaults(row: &[Shape], out: &mut Vec<Vec<Shape>>) {
    let Some((first, rest)) = row.split_first() else {
        return;
    };
    match first {
        Shape::Any => out.push(rest.to_vec()),
        Shape::Of(..) => {}
        Shape::Or(items) => {
            for item in items {
                let mut row = vec![item.clone()];
                row.extend_from_slice(rest);
                defaults(&row, out);
            }
        }
    }
}

fn heads(rows: &[Vec<Shape>]) -> BTreeSet<String> {
    fn add(shape: &Shape, out: &mut BTreeSet<String>) {
        match shape {
            Shape::Any => {}
            Shape::Of(name, _) => {
                out.insert(name.clone());
            }
            Shape::Or(items) => items.iter().for_each(|s| add(s, out)),
        }
    }
    let mut out = BTreeSet::new();
    rows.iter()
        .filter_map(|r| r.first())
        .for_each(|s| add(s, &mut out));
    out
}
