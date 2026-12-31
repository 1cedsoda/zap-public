//! The copies of a module. Its layout is stated once and holds in each of them; what is solved in it, open places and
//! automatic wires, is solved for each copy on its own, and starts from what the first one got (spec section 12.7). So
//! the channels of a board look alike wherever nothing around them is in the way.

use std::collections::BTreeMap;

use zap_geom::board::Placements;
use zap_geom::sketch::Frame;
use zap_model::{Design, Path};

/// Of each copy of a module, the first instance of it.
#[derive(Debug, Default)]
pub(super) struct Copies {
    first: BTreeMap<Path, Path>,
}

impl Copies {
    /// Instances are copies of each other where they have the same module and the same arguments. The first is the first
    /// one in path order that is not mirrored.
    pub fn of(design: &Design, placements: &Placements) -> Copies {
        let mut alike: BTreeMap<String, Vec<&Path>> = BTreeMap::new();
        for (path, instance) in design.instances() {
            let is_part = design.component(&instance.def).is_none_or(|def| def.part);
            if !path.is_root() && !is_part {
                let kind = format!("{} {:?}", instance.def, instance.params);
                alike.entry(kind).or_default().push(path);
            }
        }
        let mut first = BTreeMap::new();
        for group in alike.values() {
            let plain = group.iter().find(|p| !placements.is_mirrored(p));
            let Some(one) = plain.or(group.first()) else {
                continue;
            };
            // A module inside its own copy cannot be; one inside another copy of its parent is found with it.
            let others = group.iter().filter(|p| *p != one);
            first.extend(others.map(|p| ((*p).clone(), (*one).clone())));
        }
        Copies { first }
    }

    pub fn is_empty(&self) -> bool {
        self.first.is_empty()
    }

    /// The innermost copy that holds all of `paths`, with the first instance of its module.
    pub fn around(&self, paths: &[Path]) -> Option<(&Path, &Path)> {
        let mut at = paths.first()?.parent();
        while let Some(path) = at {
            if paths.iter().all(|p| p.starts_with(&path))
                && let Some((copy, first)) = self.first.get_key_value(&path)
            {
                return Some((copy, first));
            }
            at = path.parent();
        }
        None
    }
}

/// `path`, which lies in `copy`, in the first instance.
pub(super) fn in_first(path: &Path, copy: &Path, first: &Path) -> Option<Path> {
    Some(first.join(&path.below(copy)?))
}

/// The way from the board where `first` lies to where `copy` does. `None` where one of them has no place, or lies on the
/// other side.
pub(super) fn way(placements: &Placements, first: &Path, copy: &Path) -> Option<Frame> {
    let (from, to) = (placements.frame(first)?, placements.frame(copy)?);
    let turned = |path: &Path, frame: &Frame| frame.mirror != placements.is_mirrored(path);
    if turned(first, &from) != turned(copy, &to) {
        return None;
    }
    from.inverse()?.then(&to)
}
