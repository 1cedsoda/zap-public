//! Every fitted part belongs to exactly one assembly stage (spec section 10.4).

use super::super::query::fragment::Finding;
use super::super::query::value::Value;
use super::production::{self, Stage, StageKind};
use super::read::Read;
use super::shape::given;
use super::{Lowered, codes, quote};
use zap_base::num::Nm;
use zap_geom::layers::fab;

/// Runs after the land patterns: a part without copper is drilled with the board and needs no stage.
pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    let stages = production::stages(read);
    quantity(read, out);
    target(read, &stages, out);
    services(read, &stages, out);
    prices(read, &stages, out);
    let stages: Vec<&Stage> = stages.iter().filter(|s| s.kind.assembles()).collect();
    if stages.is_empty() {
        return;
    }
    let stated = read.design.context.field("stages").and_then(|f| f.loc);
    for (at, instance) in read.design.instances.iter().enumerate() {
        if at == 0 || !instance.fitted || !read.is_component(at) {
            continue;
        }
        let path = read.path_of(at);
        let pattern = out.parts.get(&path);
        let mut members = instance.fragment.members.iter();
        let part = members
            .find(|(name, _)| &**name == "part")
            .map(|(_, value)| value);
        if pattern.is_some_and(|p| p.is_made_with_board(given(part).is_some())) {
            continue;
        }
        let of: Vec<&str> = stages
            .iter()
            .filter(|s| s.parts.binary_search(&path).is_ok())
            .map(|s| s.kind.name())
            .collect();
        if of.len() == 1 {
            continue;
        }
        let Some(place) = read.design.written_at(read.w, at) else {
            continue;
        };
        let finding = if of.is_empty() {
            let message = format!("no assembly stage puts `{path}` on the board");
            Finding::error(codes::STAGE_UNASSIGNED, place, message)
                .with_hint("name it in the `parts` of one stage, or leave it out with `fitted: false`")
        } else {
            let message = format!("{} assembly stages handle `{path}`: {}", of.len(), of.join(", "));
            Finding::error(codes::STAGE_DOUBLE, place, message)
                .with_hint("take it out of all but one, as in `parts: all - [..]`")
        };
        let finding = match stated {
            Some(loc) => finding.with_label(loc, "the stages of the context"),
            None => finding,
        };
        out.found(read, at, finding);
    }
}

/// The boards of every `fab` stage are checked against one profile, which has to be the one of their maker.
fn target(read: &Read<'_, '_>, stages: &[Stage], out: &mut Lowered) {
    let Some(checked) = read.target(stages) else {
        return;
    };
    let field = |name: &str| read.design.context.field(name).and_then(|f| f.loc);
    for stage in stages.iter().filter(|s| s.kind == StageKind::Fab) {
        let maker = checked.maker.as_deref().filter(|m| *m != stage.by);
        let message = match (maker, &stage.target) {
            (Some(maker), _) => format!(
                "`{}` makes the boards, and they are checked against `{}`, the limits of `{maker}`",
                stage.by, checked.name
            ),
            (None, Some(stated)) if *stated != checked => format!(
                "the stage `fab` states the profile `{}`, and the boards are checked against `{}` of the context",
                stated.name, checked.name
            ),
            _ => continue,
        };
        let Some(place) = field("target").or_else(|| field("stages")) else {
            continue;
        };
        let hint = match fab::standard_of(&stage.by) {
            Some(own) if maker.is_some() => {
                format!("state a profile of `{}`: `target: {}`", stage.by, own.name)
            }
            _ if maker.is_some() => format!(
                "state a profile with the limits `{}` publishes, and `maker: Custom(name: \"{}\")` in it",
                stage.by, stage.by
            ),
            _ => "state one of the two alone".to_owned(),
        };
        let mut finding = Finding::error(codes::STAGE_TARGET, place, message).with_hint(hint);
        if let Some(loc) = field("stages").filter(|loc| *loc != place) {
            finding = finding.with_label(loc, "the stages of the context");
        }
        out.found(read, 0, finding);
    }
}
/// A stage names a service of its own provider, and all that a provider assembles is one order of one service.
fn services(read: &Read<'_, '_>, stages: &[Stage], out: &mut Lowered) {
    let Some(place) = read.design.context.field("stages").and_then(|f| f.loc) else {
        return;
    };
    let mut before: Vec<(&str, &str)> = Vec::new();
    for stage in stages {
        let Some(service) = &stage.service else { continue };
        let finding = if service.by != stage.by {
            let message = format!(
                "`{}` assembles in the stage `{}`, which names \"{}\", a service of `{}`",
                stage.by,
                stage.kind.name(),
                service.name,
                service.by
            );
            Finding::error(codes::STAGE_SERVICE, place, message)
                .with_hint("name a service of the provider, or none to get its usual one")
        } else if let Some((_, other)) = before
            .iter()
            .find(|(by, name)| *by == stage.by && *name != service.name)
        {
            let message = format!(
                "`{}` assembles the board once, and its stages name \"{other}\" and \"{}\"",
                stage.by, service.name
            );
            Finding::error(codes::STAGE_SERVICE, place, message).with_hint("name one service in all of them")
        } else {
            before.push((&stage.by, &service.name));
            continue;
        };
        out.found(read, 0, finding);
    }
}
/// A quote is for a number of boards.
fn quantity(read: &Read<'_, '_>, out: &mut Lowered) {
    let Some(loc) = read.design.context.field("quantity").and_then(|f| f.loc) else {
        return;
    };
    // What has no value has a finding already.
    if matches!(
        read.design.context.value("quantity").map(Value::plain),
        Some(Value::Error)
    ) {
        return;
    }
    let counts = production::quantities(read);
    if counts.is_empty() || counts.contains(&0) {
        let finding = Finding::error(codes::QUOTE_NO_QUANTITY, loc, "a quote is for at least one board")
            .with_hint("name the numbers of boards to quote: `quantity: 10 | 50`");
        out.found(read, 0, finding);
    }
}

/// The price lists the stages name, asked about one board: what is wrong with one is wrong for any request.
fn prices(read: &Read<'_, '_>, stages: &[Stage], out: &mut Lowered) {
    for stage in stages.iter().filter(|s| s.custom) {
        let count = stage.parts.len() as u64;
        let request = quote::Request {
            quantity: 1,
            sides: 1,
            layers: 2,
            parts: count,
            unique_parts: count,
            joints: count,
            width: Nm(50_000_000),
            height: Nm(50_000_000),
        };
        let (_, found) = quote::evaluated(read, &stage.by, stage.kind, &request).unzip();
        for finding in found.into_iter().flatten() {
            out.found(read, 0, finding);
        }
    }
}
