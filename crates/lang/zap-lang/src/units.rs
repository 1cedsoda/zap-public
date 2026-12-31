//! Dimensions, prefixes and units (spec sections 5.1 and 5.2). Scales stay as written: the numbers are the matter of
//! elaboration, here a unit is its dimension.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::Bound;
use zap_base::units::UnitDef;
use zap_syntax::ast::{self, BinaryOp, EntryKind, Expr, ExprKind, Ident, StmtKind, TypeKind, UnaryOp};

use super::codes;
use super::program::{DefId, DefKind, FileIx, Found, Program, Space};
use super::ty::Dim;

/// A declared unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitInfo {
    pub dim: Dim,
    /// The unit that carries the scale: another one for an alias (`unit Ohm = Ω`).
    pub scale: DefId,
    /// The prefixes it accepts.
    pub prefixes: BTreeSet<String>,
    /// The `prefixes` declarations they come from.
    pub prefix_groups: Vec<DefId>,
}

/// A unit suffix read as prefix and unit.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Suffix {
    pub unit: DefId,
    pub prefix: Option<String>,
}

/// The dimensions and units of all files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Units {
    dims: BTreeMap<DefId, Dim>,
    units: BTreeMap<DefId, UnitInfo>,
}

impl Units {
    pub fn dim(&self, def: DefId) -> Dim {
        self.dims.get(&def).cloned().unwrap_or_default()
    }

    pub fn unit(&self, def: DefId) -> Option<&UnitInfo> {
        self.units.get(&def)
    }

    /// How many of the coherent unit one `def` is: exact, or approximate when a rounded irrational is part of the
    /// written number (`180 / 3.14159265358979323846264338327950288` for the radian). `None` for a logarithmic
    /// unit.
    pub fn scale(&self, program: &Program, def: DefId) -> Option<Bound> {
        match &program.stmt(self.unit(def)?.scale).kind {
            StmtKind::Unit(unit) => written_scale(&unit.value),
            _ => None,
        }
    }

    pub(super) fn new(program: &mut Program, diagnostics: &mut Vec<Diagnostic>) -> Units {
        let mut reader = Reader {
            program,
            units: Units::default(),
            busy: BTreeSet::new(),
            diagnostics,
        };
        for def in reader.program.def_ids() {
            match reader.program.def(def).kind {
                DefKind::Dim => {
                    reader.dim(def);
                }
                DefKind::Unit => {
                    reader.unit(def);
                }
                _ => {}
            }
        }
        let units = reader.units;
        let named: Vec<(Dim, String)> = units
            .dims
            .iter()
            .map(|(def, dim)| (dim.clone(), program.def(*def).name.clone()))
            .collect();
        for (dim, name) in named {
            program.name_dim(dim, &name);
        }
        units
    }

    /// The readings of a unit suffix (spec 5.2).
    pub fn readings(&self, program: &Program, file: FileIx, implied: &[FileIx], suffix: &str) -> Vec<Suffix> {
        let units = |name: &str| match program.lookup(file, implied, Space::Unit, name) {
            Found::Def(def) => vec![def],
            Found::Ambiguous(defs) => defs,
            Found::Space(_) | Found::None => Vec::new(),
        };
        let mut out: Vec<Suffix> = units(suffix)
            .into_iter()
            .map(|unit| Suffix { unit, prefix: None })
            .collect();
        for (at, _) in suffix.char_indices().skip(1) {
            let (prefix, name) = suffix.split_at(at);
            for unit in units(name) {
                if self.unit(unit).is_some_and(|u| u.prefixes.contains(prefix)) {
                    out.push(Suffix {
                        unit,
                        prefix: Some(prefix.to_owned()),
                    });
                }
            }
        }
        out
    }
}

struct Reader<'a> {
    program: &'a Program,
    units: Units,
    busy: BTreeSet<DefId>,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl Reader<'_> {
    fn error(&mut self, code: zap_base::diag::Code, span: Span, message: String) {
        self.diagnostics.push(Diagnostic::error(code, span, message));
    }

    /// A circle is reported once, at the declaration that is read first.
    fn enter(&mut self, def: DefId) -> bool {
        let new = self.busy.insert(def);
        if !new {
            let span = self.program.def(def).span;
            let message = format!("`{}` is defined by itself", self.program.def(def).name);
            self.error(codes::ELAB_CYCLE, span, message);
        }
        new
    }

    fn find(&mut self, file: FileIx, space: Space, name: &Ident) -> Option<DefId> {
        match self.program.lookup(file, &[], space, &name.name) {
            Found::Def(def) => Some(def),
            Found::Ambiguous(_) => {
                let message = format!("two imports bring `{}`", name.name);
                self.error(codes::NAME_AMBIGUOUS, name.span, message);
                None
            }
            Found::Space(_) | Found::None => {
                self.error(
                    codes::NAME_UNRESOLVED,
                    name.span,
                    format!("`{}` is not declared", name.name),
                );
                None
            }
        }
    }

    fn dim(&mut self, def: DefId) -> Dim {
        if let Some(dim) = self.units.dims.get(&def) {
            return dim.clone();
        }
        if !self.enter(def) {
            return Dim::default();
        }
        let program = self.program;
        let stmt = program.stmt(def);
        let dim = match &stmt.kind {
            StmtKind::Dim { value: None, .. } => Dim::base(def),
            StmtKind::Dim {
                value: Some(value), ..
            } if !stmt.broken => self.dim_expr(program.def(def).file, value),
            _ => Dim::default(),
        };
        self.busy.remove(&def);
        self.units.dims.insert(def, dim.clone());
        dim
    }

    fn dim_expr(&mut self, file: FileIx, e: &Expr) -> Dim {
        match &e.kind {
            ExprKind::Number(n) if n == "1" => Dim::default(),
            ExprKind::Name(path) => match path.as_slice() {
                [name] => self
                    .find(file, Space::Dim, name)
                    .map_or_else(Dim::default, |d| self.dim(d)),
                _ => self.not_a_dim(e),
            },
            ExprKind::Binary { op, left, right, .. } => match op {
                BinaryOp::Mul | BinaryOp::Div => {
                    let left = self.dim_expr(file, left);
                    let right = self.dim_expr(file, right);
                    left.times(&right, if *op == BinaryOp::Mul { 1 } else { -1 })
                }
                BinaryOp::Pow => match whole(right) {
                    Some(exponent) => self.dim_expr(file, left).pow(exponent),
                    None => self.not_a_dim(right),
                },
                _ => self.not_a_dim(e),
            },
            _ => self.not_a_dim(e),
        }
    }

    fn not_a_dim(&mut self, e: &Expr) -> Dim {
        let message = "a dimension is a product of powers of other dimensions".to_owned();
        self.error(codes::TYPE_MISMATCH, e.span, message);
        Dim::default()
    }

    fn unit(&mut self, def: DefId) -> Option<UnitInfo> {
        if let Some(unit) = self.units.units.get(&def) {
            return Some(unit.clone());
        }
        let program = self.program;
        let file = program.def(def).file;
        let stmt = program.stmt(def);
        let StmtKind::Unit(unit) = &stmt.kind else {
            return None;
        };
        if stmt.broken || !self.enter(def) {
            return None;
        }
        let other = match (&unit.ty, unit.value.as_name()) {
            (None, Some(name)) if name.name != "rate" => self
                .find(file, Space::Unit, name)
                .and_then(|other| self.unit(other)),
            _ => None,
        };
        let mut info = other.unwrap_or_else(|| UnitInfo {
            dim: Dim::default(),
            scale: def,
            prefixes: BTreeSet::new(),
            prefix_groups: Vec::new(),
        });
        if let Some(ty) = &unit.ty {
            info.dim = self.dim_type(file, ty);
        }
        for name in &unit.prefixes {
            let Some(group) = self.find(file, Space::Prefixes, name) else {
                continue;
            };
            info.prefix_groups.push(group);
            info.prefixes.extend(prefix_names(program, group));
        }
        self.busy.remove(&def);
        self.units.units.insert(def, info.clone());
        Some(info)
    }

    fn dim_type(&mut self, file: FileIx, ty: &ast::TypeExpr) -> Dim {
        if let TypeKind::Path { path, .. } = &ty.kind
            && let [name] = path.as_slice()
        {
            return self
                .find(file, Space::Dim, name)
                .map_or_else(Dim::default, |d| self.dim(d));
        }
        self.error(codes::TYPE_MISMATCH, ty.span, "a unit has a dimension".to_owned());
        Dim::default()
    }
}

fn prefix_names(program: &Program, group: DefId) -> Vec<String> {
    let StmtKind::Prefixes { value, .. } = &program.stmt(group).kind else {
        return Vec::new();
    };
    let ExprKind::Record(record) = &value.kind else {
        return Vec::new();
    };
    let names = record.entries.iter().filter_map(|e| match &e.kind {
        EntryKind::Named { name, .. } => Some(name.name.clone()),
        _ => None,
    });
    names.collect()
}

fn written_scale(e: &Expr) -> Option<Bound> {
    match &e.kind {
        ExprKind::Number(text) => UnitDef::written_number(text),
        ExprKind::Binary { op, left, right, .. } => match op {
            BinaryOp::Mul => Some(written_scale(left)?.mul(&written_scale(right)?)),
            BinaryOp::Div => {
                let divisor = written_scale(right)?;
                (!divisor.is_zero()).then_some(written_scale(left)?.div(&divisor))
            }
            BinaryOp::Pow => Some(written_scale(left)?.powi(whole(right)?)),
            _ => None,
        },
        _ => None,
    }
}

/// The value of a whole number with an optional sign.
pub(super) fn whole(e: &Expr) -> Option<i32> {
    match &e.kind {
        ExprKind::Number(n) => n.replace('_', "").parse().ok(),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => whole(operand).map(|n| -n),
        _ => None,
    }
}
