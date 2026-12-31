//! `swappable(..)`: which connections of a part can take each other's place (spec section 9.5).

use zap_model::{Path, Segment, SwapGroup, SwapMember};

use super::super::codes as language;
use super::super::query::fragment::Finding;
use super::super::query::value::Value;
use super::Lowered;
use super::read::Read;

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    // One member alone, as in a part with a parameter for their number, has nobody to swap with.
    for (at, fact) in read.facts("electrical", "SwapGroup") {
        let Some(group) = fact.value.field("group") else {
            continue;
        };
        match members(read, at, group) {
            Ok((_, members)) if members.len() < 2 => {}
            Ok((part, members)) => out.swaps.push(SwapGroup {
                part,
                members,
                span: fact.loc.span(read.w.program),
            }),
            Err(message) => {
                out.found(
                    read,
                    at,
                    Finding::error(language::TYPE_MISMATCH, fact.loc, message),
                );
            }
        }
    }
}

fn members(read: &Read<'_, '_>, at: usize, group: &Value) -> Result<(Path, Vec<SwapMember>), &'static str> {
    const PART: &str = "`swappable` takes the pins or ports of one part";
    const ALIKE: &str = "the members of `swappable` have the same pins";
    let stated: Vec<Vec<(usize, u32)>> = match group.plain() {
        Value::List(items) => items.iter().map(|v| read.points(at, v)).collect(),
        one => vec![read.points(at, one)],
    };
    let instance = stated.iter().flatten().map(|(i, _)| *i).next().ok_or(PART)?;
    let is_of_part = |(i, _): &(usize, u32)| *i == instance && read.is_component(instance);
    if !stated.iter().flatten().all(is_of_part) {
        return Err(PART);
    }
    let part = read.path_of(instance);
    let mut found: Vec<SwapMember> = Vec::new();
    for points in &stated {
        let pins: Vec<Path> = points.iter().map(|(i, p)| read.point_path(*i, *p)).collect();
        let below: Vec<Path> = pins.iter().filter_map(|p| p.below(&part)).collect();
        let whole = common(&below).ok_or(PART)?;
        // A collection stands for its elements, like everywhere in a list.
        let depth = whole.segments().len();
        let element = |p: &Path| match p.segments().get(depth) {
            Some(Segment::Index(_) | Segment::Key(_)) => Some(Path::from_segments(
                p.segments().iter().take(depth + 1).cloned().collect(),
            )),
            _ => None,
        };
        for (pin, name) in pins.iter().zip(&below) {
            let name = element(name).unwrap_or_else(|| whole.clone());
            match found.iter_mut().find(|m| m.name == name) {
                Some(member) => member.pins.push(pin.clone()),
                None => found.push(SwapMember {
                    name,
                    pins: vec![pin.clone()],
                }),
            }
        }
    }
    let rest = |m: &SwapMember| -> Vec<Option<Path>> {
        let whole = part.join(&m.name);
        m.pins.iter().map(|p| p.below(&whole)).collect()
    };
    let first = found.first().map(rest);
    if found.iter().any(|m| Some(rest(m)) != first) {
        return Err(ALIKE);
    }
    Ok((part, found))
}

/// The longest path that all of `paths` begin with.
fn common(paths: &[Path]) -> Option<Path> {
    let mut out = paths.first()?.clone();
    while !paths.iter().all(|p| p.starts_with(&out)) {
        out = out.parent()?;
    }
    Some(out)
}
