//! The `check` modules of the project, of std and of its packages over the finished design (spec section 11.1).

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use zap_base::diag::{Code, Fix, Severity, Span};
use zap_base::num::Nm;
use zap_geom::board::signal::Surveyed;
use zap_geom::layers::FabProfile;
use zap_geom::poly::Rect;
use zap_model::{ApartSpec, Path as ModelPath};
use zap_syntax::ast::StmtKind;

use super::super::program::{DefId, DefKind, Found, Space};
use super::super::query::design::Design;
use super::super::query::eval::Eval;
use super::super::query::eval::board::{Board, Statements};
use super::super::query::eval::finished::Given;
use super::super::query::fragment::{Finding, PointRole};
use super::super::query::geometry::nanometres;
use super::super::query::path::Path;
use super::super::query::select::Element;
use super::super::query::value::{Geometry, Loc, Struct, Value};
use super::super::query::world::World;
use super::super::text::{SOURCE_LANGUAGE, Texts};
use super::super::ty::Ty;
use super::assembly::Assembly;
use super::read::Read;

/// The code of a rule. Diagnostics hold codes as static text, and a rule of a project brings its own, so each distinct
/// one is kept for good.
fn code(name: &str) -> Code {
    static KNOWN: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(name) = known.get(name) {
        return Code(name);
    }
    let name: &'static str = Box::leak(name.to_owned().into_boxed_str());
    known.insert(name);
    Code(name)
}

/// Every check of the program, by its place: the root, std and the packages in the order of their files.
fn checks(w: &World<'_>) -> Vec<DefId> {
    let is_check = |def: &DefId| {
        let kind = w.signatures.modules.get(def).and_then(|s| s.kind.as_ref());
        w.program.def(*def).kind == DefKind::Module && kind.is_some_and(|k| k.name == "check")
    };
    w.program
        .def_ids()
        .filter(is_check)
        .filter(|d| !w.is_unusable(*d))
        .collect()
}

/// Whether a check has the parameter `name` of the type `std::<module>::<ty>`.
fn asks_for(w: &World<'_>, def: DefId, name: &str, (module, ty): (&str, &str)) -> bool {
    let asked = w.program.std_def(module, Space::Value, ty);
    let sig = w.signatures.modules.get(&def);
    sig.is_some_and(|s| {
        s.params.iter().any(|p| match &p.ty {
            Ty::Struct(of, _) => p.is(name) && Some(*of) == asked,
            _ => false,
        })
    })
}

/// Whether a check has to know what the board is made for.
fn needs_target(w: &World<'_>, def: DefId) -> bool {
    asks_for(w, def, "target", ("fab", "FabProfile"))
}

/// Whether a `check` of the project or of a package looks at the finished board: which codes it finds only its run tells.
pub fn has_rules_of_a_board(w: &World<'_>) -> bool {
    let is_own = |def: &DefId| !w.program.is_std(w.program.def(*def).file);
    checks(w).into_iter().filter(is_own).any(|d| needs_target(w, d))
}

/// What the context says of the place a board works in, for the checks that ask.
fn surroundings<'g>(read: &Read<'_, '_>) -> Vec<(&'static str, Given<'g>)> {
    let stated = read.design.context.value("environment").cloned();
    stated
        .map(|v| ("environment", Given::Value(v)))
        .into_iter()
        .collect()
}

/// The check of std that hands the distances between voltages to the board.
fn keep(w: &World<'_>) -> Option<DefId> {
    w.program.std_def("layout/spacing", Space::Value, "Keep")
}

/// The distances that the voltages between the nets ask for, in the order of the needs the rules about them know.
pub(super) fn apart(read: &Read<'_, '_>) -> Vec<ApartSpec> {
    let run = |def| Eval::run_check(&read.selection, def, &surroundings(read), None);
    let checked = keep(read.w).filter(|d| !read.w.is_unusable(*d));
    checked.and_then(run).map_or_else(Vec::new, Eval::apart)
}

/// The rules that need no board.
pub(super) fn over_design(read: &Read<'_, '_>) -> Vec<(Path, Finding)> {
    let mut out = Vec::new();
    let texts = Texts::of(read.w.program, read.w.types);
    let given = surroundings(read);
    let keeps = keep(read.w);
    let checks = checks(read.w).into_iter();
    for def in checks.filter(|d| !needs_target(read.w, *d) && Some(*d) != keeps) {
        let Some(mut eval) = Eval::run_check(&read.selection, def, &given, None) else {
            continue;
        };
        for (finding, loc) in eval.found() {
            let stated = Stated {
                read,
                texts: &texts,
                loc,
            };
            if let Some(found) = stated.finding(&mut eval, &finding) {
                out.push(found);
            }
        }
        // What is wrong with the check itself.
        let own = eval.findings().iter().cloned();
        out.extend(own.map(|f| (Path::root(), f)));
    }
    out
}

/// What a rule found on the finished board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardFinding {
    pub code: Code,
    pub severity: Severity,
    pub message: String,
    pub span: Span,
    pub labels: Vec<(Span, String)>,
    pub hint: Option<String>,
    pub fix: Option<Fix>,
    /// Where it belongs, then the other parts involved; no root.
    pub paths: Vec<ModelPath>,
    pub nets: Vec<String>,
    pub at: Option<Rect>,
    /// The stackup index of the layer.
    pub layer: Option<usize>,
    /// The distance there is, where two things come too close.
    pub gap: Option<Nm>,
}

/// The rules with a parameter `target` over the board that was constructed from a design: those of std, of the project
/// and of its packages. One with a parameter `assembly` runs once for everybody who puts parts on the board. `statements` and the layout behind `board` are of one lowering of the design; `copper` are the
/// stackup indices of its copper layers from the top.
pub fn over_board(
    w: &World<'_>,
    design: &Design,
    statements: &Statements,
    board: &dyn Surveyed,
    copper: &[usize],
    target: &FabProfile,
) -> Vec<BoardFinding> {
    let read = Read::new(w, design);
    let texts = Texts::of(w.program, w.types);
    let Some(target) = super::target::value(w, target) else {
        return Vec::new();
    };
    let board = Rc::new(Board::new(design, board, statements, copper.to_vec()));
    let stages = super::production::stages(&read);
    let assemblies = read.assemblies(&stages, super::production::stated_boards(&read));
    let mut runs: Vec<(DefId, Option<&Assembly>)> = Vec::new();
    for def in checks(w).into_iter().filter(|d| needs_target(w, *d)) {
        match asks_for(w, def, "assembly", ("check", "Assembly")) {
            true => runs.extend(assemblies.iter().map(|a| (def, Some(a)))),
            false => runs.push((def, None)),
        }
    }
    let mut out = Vec::new();
    for (def, assembly) in runs {
        let mut given = surroundings(&read);
        given.push(("target", Given::Value(target.clone())));
        given.extend(assembly.map(|a| ("assembly", Given::Assembly(a))));
        let Some(mut eval) = Eval::run_check(&read.selection, def, &given, Some(Rc::clone(&board))) else {
            continue;
        };
        for (value, loc) in eval.found() {
            let stated = Stated {
                read: &read,
                texts: &texts,
                loc,
            };
            let Some((path, finding)) = stated.finding(&mut eval, &value) else {
                continue;
            };
            let mut found = on_board(w, &path, &finding);
            if let Some(place) = super::shape::given(value.field("place")) {
                stated.locate(&eval, place, copper, &mut found);
            }
            out.push(found);
        }
        out.extend(eval.findings().iter().map(|f| on_board(w, &Path::root(), f)));
    }
    out
}

fn on_board(w: &World<'_>, path: &Path, finding: &Finding) -> BoardFinding {
    let labels = finding.labels.iter();
    BoardFinding {
        code: finding.code,
        severity: finding.severity,
        message: finding.message.clone(),
        span: finding.loc.span(w.program),
        labels: labels
            .map(|(loc, text)| (loc.span(w.program), text.clone()))
            .collect(),
        hint: finding.hint.clone(),
        fix: finding.fix.clone(),
        paths: [super::model::path(path)]
            .into_iter()
            .filter(|p| !p.is_root())
            .collect(),
        nets: Vec::new(),
        at: None,
        layer: None,
        gap: None,
    }
}

/// A finding a check states, with its statement.
struct Stated<'r, 'q, 'a> {
    read: &'r Read<'q, 'a>,
    texts: &'r Texts<'a>,
    loc: Loc,
}

impl<'a> Stated<'_, '_, 'a> {
    fn finding(&self, eval: &mut Eval<'a, '_>, of: &Struct) -> Option<(Path, Finding)> {
        let field = |name| super::shape::given(of.field(name));
        let Some(Value::Str(name)) = field("code") else {
            return None;
        };
        let at = eval.elements_of(field("at")?);
        // What no part of the design is at fault for is said of all of it, not dropped.
        let first = at.first().copied().unwrap_or(Element::Instance(0));
        let (loc, path) = self.place(first)?;
        let message = self.text(field("message")).unwrap_or_else(|| name.to_string());
        let mut finding = Finding::error(code(name), loc, message);
        finding.severity = match field("severity").and_then(|v| self.read.variant(v)) {
            Some("warning") => Severity::Warning,
            Some("info") => Severity::Info,
            _ => Severity::Error,
        };
        finding.about = self.read.design.path(first);
        for (_, label) in of.field("labels").and_then(Value::elements).unwrap_or_default() {
            let Value::Tuple(parts) = label.plain() else {
                continue;
            };
            let [subject, text] = &**parts else { continue };
            let place = self.relation(subject).or_else(|| {
                let elements = eval.elements_of(subject);
                Some(self.place(*elements.first()?)?.0)
            });
            if let (Some(loc), Some(text)) = (place, self.text(Some(text))) {
                finding.labels.push((loc, text));
            }
        }
        finding.hint = self.text(field("hint"));
        if let Some(Value::Str(statement)) = field("fix") {
            finding.fix = self.fix(self.own_statement(first).unwrap_or(loc), statement);
        }
        Some((path, finding))
    }

    /// Where a relation stands that `stated_at` of `std::check` gave.
    fn relation(&self, subject: &Value) -> Option<Loc> {
        let Value::Tuple(ids) = subject.plain() else {
            return None;
        };
        let [Value::Int(at), Value::Int(i)] = &**ids else {
            return None;
        };
        let of = self.read.design.instances.get(usize::try_from(*at).ok()?)?;
        let relation = of.fragment.relations.get(usize::try_from(*i).ok()?)?;
        Some(relation.loc)
    }
    /// The `let` of an instance in the module that contains it, however deep that is.
    fn own_statement(&self, element: Element) -> Option<Loc> {
        let Element::Instance(at) = element else {
            return None;
        };
        let around = self.read.design.instances.get(self.read.parent(at)?)?;
        let child = around.children.iter().position(|c| *c == at)?;
        Some(around.fragment.children.get(child)?.loc)
    }
    /// A statement on a line of its own after the one at `loc`; `None` in a file that is not of the project. What it calls is
    /// imported from std where the file does not know it, and `None` where std has no such name either.
    fn fix(&self, loc: Loc, statement: &str) -> Option<Fix> {
        let program = self.read.w.program;
        if program.is_std(loc.file) {
            return None;
        }
        let file = program.file(loc.file);
        let span = loc.span(program);
        let (start, end) = (span.start as usize, span.end as usize);
        let line = file.text.get(..start)?.rfind('\n').map_or(0, |i| i + 1);
        let indent = file.text.get(line..start)?;
        let indent: String = indent.chars().take_while(|c| c.is_whitespace()).collect();
        // A comment behind the statement stays with it.
        let rest = file.text.get(end..)?.split('\n').next()?;
        let after = if rest.trim_start().starts_with("//") || rest.trim().is_empty() {
            end + rest.len()
        } else {
            end
        };
        let at = |offset: usize| {
            let offset = u32::try_from(offset).ok()?;
            Some(Span::new(file.id, offset, offset))
        };
        let mut fix = Fix::new(format!("add `{statement}`"));
        let mut imports = String::new();
        let mut calls: Vec<&str> = statement.split('(').collect();
        calls.pop();
        for call in calls {
            let name = call.rsplit(|c: char| !c.is_alphanumeric() && c != '_').next()?;
            let spaces = [Space::Value, Space::Meaning];
            let is_known = |space| program.lookup(loc.file, &[], space, name) != Found::None;
            if name.is_empty() || spaces.into_iter().any(is_known) {
                continue;
            }
            let has = |module: &&str| {
                let mut spaces = spaces.into_iter();
                spaces.any(|space| program.std_def(module, space, name).is_some())
            };
            let module = ["design", "electrical"].into_iter().find(has)?;
            imports.push_str(&format!("use std::{module}::{name}\n"));
        }
        if !imports.is_empty() {
            let first = file.ast.stmts.iter().find(|s| matches!(s.kind, StmtKind::Use(_)));
            let place = first.map_or(0, |s| s.span.start as usize);
            fix = fix.with_edit(at(place)?, imports);
        }
        Some(fix.with_edit(at(after)?, format!("\n{indent}{statement}")))
    }
    /// Puts a finding where on the board it is: at a place a function of `std::check` gave, with all that is involved
    /// there, or at one the rule made itself.
    fn locate(&self, eval: &Eval<'a, '_>, place: &Value, copper: &[usize], out: &mut BoardFinding) {
        if let Some(spot) = eval.spot_at(place) {
            (out.at, out.layer) = (spot.at, spot.layer);
            out.gap = spot.measured.then_some(spot.size);
            for item in &spot.items {
                if let Some(part) = item.owner.part().filter(|p| !out.paths.contains(p)) {
                    out.paths.push(part.clone());
                }
                if let Some(net) = item.net.as_ref().filter(|n| !out.nets.contains(n)) {
                    out.nets.push(net.clone());
                }
            }
            out.nets.sort();
            return;
        }
        let Value::Struct(place) = place.plain() else {
            return;
        };
        let field = |name| super::shape::given(place.field(name));
        if let Some(Value::Geometry(area)) = field("area").map(Value::plain)
            && let Geometry::Region(area) = &**area
        {
            out.at = area.bbox().ok();
        }
        out.layer = field("layer")
            .and_then(|v| self.read.data(v))
            .and_then(|(name, data)| {
                let position = match (name, data) {
                    ("top", _) => 0,
                    ("bottom", _) => copper.len().checked_sub(1)?,
                    ("inner", [(_, Value::Int(n))]) => usize::try_from(*n).ok()?,
                    _ => return None,
                };
                copper.get(position).copied()
            });
        out.gap = field("gap").and_then(nanometres);
    }

    fn text(&self, value: Option<&Value>) -> Option<String> {
        let value = self.spoken(value?);
        let text = self.read.design.text(self.read.w, 0, &value)?;
        Some(self.texts.show(&text, self.loc.file, &[SOURCE_LANGUAGE]).text)
    }

    /// A text whose arguments that are texts themselves are put into words.
    fn spoken(&self, value: &Value) -> Value {
        let Value::Struct(of) = value.plain() else {
            return value.clone();
        };
        let mut of = (**of).clone();
        for (_, args) in of.fields.iter_mut().filter(|(name, _)| &**name == "args") {
            let Value::Map(entries) = args.plain() else {
                continue;
            };
            let said = entries.iter().map(|(name, arg)| {
                let text = matches!(arg.plain(), Value::Struct(_)).then(|| self.text(Some(arg)));
                (
                    name.clone(),
                    text.flatten().map_or_else(|| arg.clone(), Value::text),
                )
            });
            *args = Value::Map(said.collect());
        }
        Value::Struct(Arc::new(of))
    }

    /// Where a finding about something is, and the path it belongs to. One about a part or a pin of it is at the
    /// outermost instance around it: the place in the design that the user wrote (spec section 9.6).
    fn place(&self, element: Element) -> Option<(Loc, Path)> {
        let design = self.read.design;
        let instance = |at: usize| -> Option<(Loc, Path)> {
            let path = design.instances.get(at)?.path.clone();
            let around: Vec<usize> = self.read.around(at).collect();
            let loc = match around.as_slice() {
                [.., outer, root] => {
                    let root = design.instances.get(*root)?;
                    let child = root.children.iter().position(|c| c == outer)?;
                    root.fragment.children.get(child)?.loc
                }
                _ => {
                    let def = design.instances.first()?.fragment.module;
                    let of = self.read.w.program.def(def);
                    self.read.w.loc(of.file, of.span)
                }
            };
            Some((loc, path))
        };
        match element {
            Element::Instance(at) => instance(at),
            Element::Port(0, i) => {
                let point = design.instances.first()?.fragment.points.get(i as usize)?;
                debug_assert_eq!(point.role, PointRole::Port);
                Some((point.loc, point.path.clone()))
            }
            Element::Port(at, _) => instance(at),
            Element::Net(net) => {
                let net = design.nets.get(net)?;
                Some((net.loc, net.name.clone()))
            }
            Element::Fact(at, i) => {
                let of = design.instances.get(at)?;
                let fact = of.fragment.facts.iter().nth(i as usize)?;
                Some((fact.loc, of.path.clone()))
            }
        }
    }
}
