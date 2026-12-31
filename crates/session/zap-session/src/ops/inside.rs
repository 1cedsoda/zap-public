//! Where the place of a part inside a block is stated: a part that somebody moves on the board is moved there. The module
//! that uses the block has the say where its layout speaks about one of the copies, else the module of the block, whose
//! layout holds in every copy. A relation between parts of one copy is stated in the same place.

use zap_protocol::op::{Axis, LayoutStatement, ObjectPath, Operation, Side};
use zap_syntax::ast::ModuleBody;

use super::facts::{Pose, about, an_instance, in_frame_of, is_made_by_code, stated_pose};
use super::view::{ProjectView, Scope, base_name, canonical};

/// `op` as an operation on the module that states the place, if it moves something inside an instance.
pub(super) fn home_of(view: &ProjectView<'_>, op: &Operation) -> Option<Operation> {
    if let Operation::SetLayout {
        in_component,
        replace: None,
        statement,
    } = op
    {
        return relation_home(view, in_component.as_deref(), statement);
    }
    let Operation::SetPlacement {
        instance,
        x_nm,
        y_nm,
        rot_udeg,
        side,
        locked,
    } = op
    else {
        return None;
    };
    let (user, rest) = view.split(instance).ok()?;
    let (name, inside) = rest.split_last()?;
    if inside.is_empty() {
        return None;
    }
    let pose = Pose::new((*x_nm, *y_nm), *rot_udeg, *side, *locked);
    let here = Operation::OverridePlacement {
        path: instance.clone(),
        x_nm: *x_nm,
        y_nm: *y_nm,
        rot_udeg: *rot_udeg,
        side: *side,
        locked: *locked,
    };
    let is_patched = stated_pose(view, &user, &canonical(&inside.join(".")), &canonical(name))
        .is_some_and(|fact| !fact.patched.is_empty());
    if is_patched || speaks_about(view, &user, &rest) {
        return Some(here);
    }
    // From the outside in: a block in a block may be placed by the one around it.
    for depth in 1..=inside.len() {
        let (around, below) = rest.split_at(depth);
        let Some(scope) = module_at(view, &user, around) else {
            break;
        };
        let is_own = depth == inside.len();
        let states = if is_own {
            is_writable(view, &scope) && !is_made_by_code(view, &scope, &canonical(name))
        } else {
            is_writable(view, &scope) && speaks_about(view, &scope, below)
        };
        if !states {
            continue;
        }
        let mut path = vec![scope.name().to_owned()];
        path.extend(below.iter().cloned());
        let path = ObjectPath::new(path);
        // Another module of the same name may be nearer to the root.
        if view.split(&path).ok()?.0.def != scope.def {
            break;
        }
        let pose = in_frame_of(view, &user, &around.join("."), &pose)?;
        let ((x_nm, y_nm), rot_udeg) = (pose.at, pose.rot);
        let side = if pose.bottom { Side::Bottom } else { Side::Top };
        let locked = pose.locked;
        return Some(if is_own {
            Operation::SetPlacement {
                instance: path,
                x_nm,
                y_nm,
                rot_udeg,
                side,
                locked,
            }
        } else {
            Operation::OverridePlacement {
                path,
                x_nm,
                y_nm,
                rot_udeg,
                side,
                locked,
            }
        });
    }
    Some(here)
}

/// `statement` of the module `user` as one of the module whose instance has all the parts it names.
fn relation_home(
    view: &ProjectView<'_>,
    user: Option<&str>,
    statement: &LayoutStatement,
) -> Option<Operation> {
    let names: Vec<&String> = match statement {
        LayoutStatement::Align { anchors, .. } => anchors.iter().collect(),
        LayoutStatement::Pattern { parts, .. } => parts.iter().collect(),
        LayoutStatement::Near { part, anchor, .. } => vec![part, anchor],
        _ => return None,
    };
    let names: Vec<Vec<String>> = names.iter().map(|n| ObjectPath::parse(n).segments).collect();
    let (_, inside) = names.first()?.split_last()?;
    let is_inside = |name: &Vec<String>| name.len() > inside.len() && name.starts_with(inside);
    if inside.is_empty() || !names.iter().all(is_inside) {
        return None;
    }
    let user = view.module(user).ok()?;
    for depth in 0..inside.len() {
        let (around, _) = inside.split_at(depth);
        let scope = match depth {
            0 => None,
            _ => Some(module_at(view, &user, around)?),
        };
        let scope = scope.as_ref().unwrap_or(&user);
        let is_stated = |name: &Vec<String>| {
            let below = name.get(depth..).unwrap_or_default();
            let Some((part, holder)) = below.split_last() else {
                return false;
            };
            let pose = stated_pose(view, scope, &canonical(&holder.join(".")), &canonical(part));
            speaks_about(view, scope, below) || pose.is_some_and(|fact| !fact.patched.is_empty())
        };
        if names.iter().any(is_stated) {
            return None;
        }
    }
    let scope = module_at(view, &user, inside)?;
    let below = |name: &Vec<String>| name.get(inside.len()..).unwrap_or_default().to_vec();
    let by_code = |name: &Vec<String>| {
        let own = below(name);
        own.first()
            .is_none_or(|part| is_made_by_code(view, &scope, &canonical(part)))
    };
    let module = ObjectPath::new([vec![scope.name().to_owned()], below(names.first()?)].concat());
    // Another module of the same name may be nearer to the root.
    if !is_writable(view, &scope) || names.iter().any(by_code) || view.split(&module).ok()?.0.def != scope.def
    {
        return None;
    }
    let local: Vec<String> = names.iter().map(|name| below(name).join(".")).collect();
    let turned = |x: i64, y: i64| direction(view, &user, &inside.join("."), (x, y));
    let statement = match statement {
        LayoutStatement::Align { axis, .. } => LayoutStatement::Align {
            axis: match (turned(1, 0)?, axis) {
                ((_, 0), axis) => *axis,
                (_, Axis::X) => Axis::Y,
                (_, Axis::Y) => Axis::X,
            },
            anchors: local,
        },
        LayoutStatement::Pattern { column, pitch_nm, .. } => {
            // A row runs along +x, a column along -y.
            let along = if *column { turned(0, -1)? } else { turned(1, 0)? };
            let mut parts = local;
            if matches!(along, (-1, 0) | (0, 1)) {
                parts.reverse();
            }
            LayoutStatement::Pattern {
                parts,
                column: along.0 == 0,
                pitch_nm: *pitch_nm,
            }
        }
        LayoutStatement::Near { within_nm, .. } => {
            let [part, anchor] = <[String; 2]>::try_from(local).ok()?;
            LayoutStatement::Near {
                part,
                anchor,
                within_nm: *within_nm,
            }
        }
        _ => return None,
    };
    Some(Operation::SetLayout {
        in_component: Some(scope.name().to_owned()),
        replace: None,
        statement,
    })
}

/// An axis of the module `user` in the frame of its instance `inside`; `None` where that is turned by no right angle.
fn direction(
    view: &ProjectView<'_>,
    user: &Scope<'_>,
    inside: &str,
    along: (i64, i64),
) -> Option<(i64, i64)> {
    const FAR: i64 = 1_000_000;
    let at = |x, y| Some(in_frame_of(view, user, inside, &Pose::new((x, y), 0, Side::Top, false))?.at);
    let (from, to) = (at(0, 0)?, at(along.0 * FAR, along.1 * FAR)?);
    match (to.0 - from.0, to.1 - from.1) {
        (x, 0) if x.abs() == FAR => Some((x.signum(), 0)),
        (0, y) if y.abs() == FAR => Some((0, y.signum())),
        _ => None,
    }
}

/// Whether the layout of a module places the object `path` of an instance, in this or in another copy of it.
fn speaks_about(view: &ProjectView<'_>, scope: &Scope<'_>, path: &[String]) -> bool {
    if !about(view, scope, "layout", "place", &canonical(&path.join("."))).is_empty() {
        return true;
    }
    let of_any = |path: &str| {
        let path = ObjectPath::parse(path);
        let (first, rest) = path.segments.split_first()?;
        Some((base_name(first).to_owned(), rest.join(".")))
    };
    let wanted = of_any(&canonical(&path.join(".")));
    let calls = view.calls(scope, "layout", "place").into_iter();
    let mut targets = calls.filter_map(|c| Some(view.canonical(&c.first()?.value)));
    targets.any(|target| target.contains('.') && of_any(&target) == wanted)
}

/// The module of the instance `path` of the module `user`.
fn module_at<'a>(view: &ProjectView<'a>, user: &Scope<'a>, path: &[String]) -> Option<Scope<'a>> {
    let design = view.design?;
    let around = design.instances.get(an_instance(view, user)?)?.path.to_string();
    let path = canonical(&path.join("."));
    let path = if around.is_empty() {
        path
    } else {
        format!("{around}.{path}")
    };
    let found = design.instances.iter().find(|i| i.path.to_string() == path)?;
    view.scope(found.fragment.module)
}

fn is_writable(view: &ProjectView<'_>, scope: &Scope<'_>) -> bool {
    view.is_writable(scope.file) && matches!(scope.module.body, ModuleBody::Block(_))
}
