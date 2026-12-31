//! What a relation of the layout does to the parts it names that have a stated position. A stated `at` is fixed, the solver
//! does not move the part, so an alignment, a row or a distance would only be reported as violated. The operation that writes
//! the relation therefore rewrites every `at` that contradicts it, in the same edit. A part without a stated position is the
//! solver's.
//!
//! The coordinate that a relation says nothing about stays, which is why `at` is rewritten and not removed. What does not move
//! is the first locked part, else the first one with a position; of a distance, `a`.

use std::collections::BTreeSet;

use zap_base::diag::{Diagnostic, FileId};
use zap_base::num::{Nm, Point2, Vec2};
use zap_geom::board::Placements;
use zap_geom::board::footprint::resolve;
use zap_model::{Path, Placed};
use zap_protocol::op::{Axis, Compare, LayoutStatement, ObjectPath, Operation};
use zap_syntax::ast::{Expr, ExprKind, StmtKind, UnaryOp};

use super::circuit::set_override;
use super::draft::Draft;
use super::facts::{about, an_instance, point, selector, stated_pose};
use super::patched;
use super::view::{ProjectView, Scope, expr_text};
use crate::ops::codes;

/// A part with a stated position, as a relation names it. All in the frame of the module that states the relation.
struct Subject<'a> {
    part: Path,
    placed: &'a Placed,
    /// The point that the relation is about: the part's origin, or the centre of a pad.
    at: Point2,
}

/// The poses stated below one instance of a module.
struct Poses<'v, 'a> {
    view: &'v ProjectView<'a>,
    holder: Path,
    placements: Placements,
}

impl<'v, 'a> Poses<'v, 'a> {
    fn new(view: &'v ProjectView<'a>, scope: &Scope<'a>) -> Option<Poses<'v, 'a>> {
        let holder = view.design?.instances.get(an_instance(view, scope)?)?;
        let holder = Path::parse(&holder.path.to_string())?;
        let below = view.placements.iter();
        let below: Vec<(Path, &Placed)> = below
            .filter_map(|(path, placed)| Some((path.below(&holder).filter(|p| !p.is_root())?, placed)))
            .collect();
        Some(Poses {
            view,
            placements: Placements::from_placed(below.iter().map(|(path, placed)| (path, *placed))),
            holder,
        })
    }

    fn is_instance(&self, path: &Path) -> bool {
        let design = &self.view.build.elaborated().design;
        design.instance(&self.holder.join(path)).is_some()
    }

    /// `None` where the solver has a say in where it lies, or where it is no part and no pad.
    fn subject(&self, anchor: &str) -> Option<Subject<'a>> {
        let named = Path::parse(&expr_text(anchor).ok()?)?;
        let part = if self.is_instance(&named) {
            named.clone()
        } else {
            named.owner(|p| self.is_instance(p))
        };
        if part.is_root() {
            return None;
        }
        let placed = self.view.placements.get(&self.holder.join(&part))?;
        let mut above = part.owner(|p| self.is_instance(p));
        while !above.is_root() {
            self.placements.get(&above)?;
            above = above.owner(|p| self.is_instance(p));
        }
        let rest = named.below(&part)?.to_string();
        let at = if rest.is_empty() || rest == "origin" {
            self.placements.frame(&part)?.apply_point(Point2::ORIGIN)?
        } else {
            self.pad(&part, &named)?
        };
        Some(Subject { part, placed, at })
    }

    fn pad(&self, part: &Path, pin: &Path) -> Option<Point2> {
        let design = &self.view.build.elaborated().design;
        let (whole, pin) = (self.holder.join(part), self.holder.join(pin));
        design
            .component(&design.instance(&whole)?.def)
            .filter(|c| c.part)?;
        let footprint = resolve(design, &whole, &self.view.build.setup().footprints);
        let pad = footprint.pins.iter().position(|p| p.as_ref() == Some(&pin))?;
        let center = footprint.footprint.pads.get(pad)?.center;
        self.placements.world(part)?.frame.apply_point(center)
    }

    /// The `at` of a part that lies `by` further, in the frame of the instance that contains it.
    fn moved(&self, part: &Path, by: Vec2) -> Option<(i64, i64)> {
        let origin = self.placements.frame(part)?.apply_point(Point2::ORIGIN)?;
        let to = origin.checked_add(by)?;
        let above = part.owner(|p| self.is_instance(p));
        let to = if above.is_root() {
            to
        } else {
            self.placements.frame(&above)?.inverse()?.apply_point(to)?
        };
        Some((to.x.0, to.y.0))
    }
}

/// Rewrites the stated positions that contradict `of`.
pub(super) fn follow<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    op: &Operation,
    of: &LayoutStatement,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let read;
    let of = match of {
        LayoutStatement::Text(text) => {
            let Some(relation) = relation(text) else {
                return Ok(());
            };
            read = relation;
            &read
        }
        of => of,
    };
    let anchors: Vec<&str> = match of {
        LayoutStatement::Align { anchors, .. } => anchors.iter().map(String::as_str).collect(),
        LayoutStatement::Pattern { parts, .. } => parts.iter().map(String::as_str).collect(),
        LayoutStatement::Dist { a, b, .. } => vec![a, b],
        _ => return Ok(()),
    };
    let Some(poses) = Poses::new(view, scope) else {
        return Ok(());
    };
    let subjects: Vec<Option<Subject<'a>>> = anchors.iter().map(|a| poses.subject(a)).collect();
    let mut seen = BTreeSet::new();
    let mut imported = false;
    for (subject, by) in moves(of, &subjects) {
        if by == Vec2::new(Nm::ZERO, Nm::ZERO) || !seen.insert(&subject.part) {
            continue;
        }
        let name = subject.part.to_string();
        if subject.placed.locked {
            let message = format!("`{name}` is locked, and `{}` would have to move it", op.name());
            return Err(Diagnostic::error(codes::LOCKED, subject.placed.span, message)
                .with_path(name)
                .with_hint("unlock it first, or leave it out"));
        }
        let Some(at) = poses.moved(&subject.part, by) else {
            continue;
        };
        patched::refuse_at(view, op, scope, &name, point(at))?;
        write(draft, scope, subject, &name, point(at), &mut imported)?;
    }
    Ok(())
}

/// The alignment, the row or the distance that a statement states, as a tool sends one whose length was edited.
fn relation(text: &str) -> Option<LayoutStatement> {
    let ast = zap_syntax::parse(FileId(0), text).ast();
    let [stmt] = ast.stmts.as_slice() else { return None };
    let call = match &stmt.kind {
        StmtKind::Expr(e) => e,
        StmtKind::Let(l) => &l.value,
        _ => return None,
    };
    let ExprKind::Call { callee, args } = &call.kind else {
        return None;
    };
    let slice = |e: &Expr| Some(text.get(e.span.start as usize..e.span.end as usize)?.to_owned());
    let mut plain = args.iter().filter(|a| a.name.is_none()).map(|a| &a.value);
    let named = |name: &str| {
        let arg = args
            .iter()
            .find(|a| a.name.as_ref().is_some_and(|n| n.name == name));
        arg.map(|a| &a.value)
    };
    let word = |name: &str| named(name)?.as_name().map(|n| n.name.as_str());
    let axis = match callee.as_name()?.name.as_str() {
        "dist" => None,
        "dist_x" => Some(Axis::X),
        "dist_y" => Some(Axis::Y),
        "align" => {
            let ExprKind::List(items) = &plain.next()?.kind else {
                return None;
            };
            let items: Vec<String> = items.iter().map(slice).collect::<Option<_>>()?;
            let along = word("shape").or_else(|| word("axis"))?;
            return match (named("pitch"), along) {
                (Some(pitch), "row" | "x" | "column" | "y") => Some(LayoutStatement::Pattern {
                    parts: items,
                    column: matches!(along, "column" | "y"),
                    pitch_nm: nanometres(pitch)?,
                }),
                // On a line along x the y coordinates are the same.
                (None, "x" | "y") => Some(LayoutStatement::Align {
                    axis: if along == "x" { Axis::Y } else { Axis::X },
                    anchors: items,
                }),
                _ => None,
            };
        }
        _ => return None,
    };
    let bounds = [
        ("eq", Compare::Exactly),
        ("max", Compare::AtMost),
        ("min", Compare::AtLeast),
    ];
    let mut bounds = bounds
        .into_iter()
        .filter_map(|(name, compare)| Some((compare, named(name)?)));
    let (Some((compare, value)), None) = (bounds.next(), bounds.next()) else {
        return None;
    };
    Some(LayoutStatement::Dist {
        axis,
        a: slice(plain.next()?)?,
        b: slice(plain.next().or_else(|| named("b"))?)?,
        compare,
        value_nm: nanometres(value)?,
    })
}

/// A length written as a number with a unit.
fn nanometres(e: &Expr) -> Option<i64> {
    match &e.kind {
        ExprKind::Quantity { number, suffix } => {
            let unit = match suffix.name.as_str() {
                "nm" => 1.0,
                "um" | "µm" | "μm" => 1e3,
                "mm" => 1e6,
                "cm" => 1e7,
                "m" => 1e9,
                _ => return None,
            };
            let number: f64 = number.replace('_', "").parse().ok()?;
            Some((number * unit).round() as i64)
        }
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => nanometres(operand).map(|v| -v),
        _ => None,
    }
}
/// How far each part with a position has to move for the relation to hold.
fn moves<'s, 'a>(of: &LayoutStatement, subjects: &'s [Option<Subject<'a>>]) -> Vec<(&'s Subject<'a>, Vec2)> {
    let stated = || subjects.iter().enumerate();
    let stated = || stated().filter_map(|(i, s)| Some((i, s.as_ref()?)));
    let Some((first, base)) = stated()
        .find(|(_, s)| s.placed.locked)
        .or_else(|| stated().next())
    else {
        return Vec::new();
    };
    match of {
        LayoutStatement::Align { axis, .. } => stated()
            .map(|(_, s)| {
                let by = match axis {
                    Axis::X => Vec2::new(Nm(base.at.x.0.saturating_sub(s.at.x.0)), Nm::ZERO),
                    Axis::Y => Vec2::new(Nm::ZERO, Nm(base.at.y.0.saturating_sub(s.at.y.0))),
                };
                (s, by)
            })
            .collect(),
        LayoutStatement::Pattern { column, pitch_nm, .. } => {
            // A row runs along +x, a column along -y.
            let step = if *column { (0, -*pitch_nm) } else { (*pitch_nm, 0) };
            let place = |i: usize, from: i64, step: i64| {
                let steps = i64::try_from(i).unwrap_or(0) - i64::try_from(first).unwrap_or(0);
                from.saturating_add(step.saturating_mul(steps))
            };
            stated()
                .map(|(i, s)| {
                    let to = (place(i, base.at.x.0, step.0), place(i, base.at.y.0, step.1));
                    let by = Vec2::new(
                        Nm(to.0.saturating_sub(s.at.x.0)),
                        Nm(to.1.saturating_sub(s.at.y.0)),
                    );
                    (s, by)
                })
                .collect()
        }
        LayoutStatement::Dist {
            axis,
            compare,
            value_nm,
            ..
        } => {
            let [Some(a), Some(b)] = subjects else {
                return Vec::new();
            };
            if a.part == b.part {
                return Vec::new();
            }
            let now = (
                b.at.x.0.saturating_sub(a.at.x.0),
                b.at.y.0.saturating_sub(a.at.y.0),
            );
            let by = apart(now, *axis, *compare, *value_nm);
            if b.placed.locked && !a.placed.locked {
                vec![(a, Vec2::new(Nm(-by.0), Nm(-by.1)))]
            } else {
                vec![(b, Vec2::new(Nm(by.0), Nm(by.1)))]
            }
        }
        _ => Vec::new(),
    }
}

/// What has to be added to the way `now` from one point to another for it to have the length, or the extent along `axis`.
fn apart(now: (i64, i64), axis: Option<Axis>, compare: Compare, value: i64) -> (i64, i64) {
    let wanted = |is: i64| match compare {
        Compare::Exactly => value,
        Compare::AtMost => is.min(value),
        Compare::AtLeast => is.max(value),
    };
    match axis {
        Some(Axis::X) => (wanted(now.0).saturating_sub(now.0), 0),
        Some(Axis::Y) => (0, wanted(now.1).saturating_sub(now.1)),
        None => {
            let length = (now.0 as f64).hypot(now.1 as f64);
            let is = length.round() as i64;
            let to = wanted(is);
            if to == is {
                return (0, 0);
            }
            // Two points at one place have no direction: to the right.
            if is == 0 {
                return (to, 0);
            }
            let scaled = |v: i64| (v as f64 * (to as f64 / length)).round() as i64;
            (
                scaled(now.0).saturating_sub(now.0),
                scaled(now.1).saturating_sub(now.1),
            )
        }
    }
}

/// Writes `at` where the position is stated: in the call about the part, else as an `override` of the fact.
fn write<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    subject: &Subject<'_>,
    name: &str,
    at: String,
    imported: &mut bool,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let calls = about(view, scope, "layout", "place", name);
    if let Some(call) = calls.iter().find(|c| c.arg("at").is_some()) {
        draft.set_arguments(call, &[("at", Some(at))]);
        return Ok(());
    }
    let segments = ObjectPath::parse(name).segments;
    let (inside, last) = match segments.as_slice() {
        [inside @ .., last] => (inside.join("."), last.as_str()),
        [] => (String::new(), name),
    };
    let fact = stated_pose(view, scope, &inside, last).map(|fact| (inside.as_str(), fact));
    // A pose of something further in that this module states by code.
    let fact = fact.or_else(|| stated_pose(view, scope, "", name).map(|fact| ("", fact)));
    let Some((inside, fact)) = fact else {
        let message = format!(
            "the position of `{name}` is stated outside `{}`, and the relation would have to change it",
            scope.name()
        );
        return Err(Diagnostic::error(codes::READ_ONLY, subject.placed.span, message)
            .with_path(format!("{}.{name}", scope.name()))
            .with_hint("state the relation where the position is stated"));
    };
    if !*imported {
        draft.import_lengths(scope);
        *imported = true;
    }
    set_override(draft, scope, &selector(view, scope, inside, fact), &[("at", at)])?;
    if has_copies(view, scope, inside) {
        let message = format!("only `{name}` moves: the other copies of `{inside}` stay as they are");
        draft
            .notes
            .push(Diagnostic::info(codes::MOVES_ALONE, subject.placed.span, message).with_path(name));
    }
    Ok(())
}

/// Whether the design has the block at the path `inside` of a module more than once.
fn has_copies(view: &ProjectView<'_>, scope: &Scope<'_>, inside: &str) -> bool {
    let instances = view.design.map(|design| &design.instances);
    let (Some(instances), Some(user), false) = (instances, an_instance(view, scope), inside.is_empty())
    else {
        return false;
    };
    let Some(user) = instances.get(user) else {
        return false;
    };
    let path = match user.path.to_string() {
        around if around.is_empty() => inside.to_owned(),
        around => format!("{around}.{inside}"),
    };
    let block = instances.iter().find(|i| i.path.to_string() == path);
    block.is_some_and(|block| {
        let same = instances
            .iter()
            .filter(|i| i.fragment.module == block.fragment.module);
        same.count() > 1
    })
}
