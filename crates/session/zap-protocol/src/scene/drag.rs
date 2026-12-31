//! What a client shows while parts are dragged, from the scene it has: nothing is asked of the server before the drop.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::Nm;
use zap_scene::drag::{Clearances, Lifted, Moving};
use zap_scene::{PickId, Scene};

use super::{PickKind, SceneSnapshot, ViewKey};

/// Parts of a scene that follow the pointer.
#[derive(Clone, Debug)]
pub struct DragPreview {
    lifted: Lifted,
    clearances: Option<Clearances>,
}

impl DragPreview {
    /// Shows in `scene` the parts moved by `by` from where the drag began.
    pub fn move_to(&mut self, scene: &mut Scene, by: (Nm, Nm)) {
        self.lifted.move_to(scene, by);
        if let Some(clearances) = &mut self.clearances {
            clearances.show(scene, by);
        }
    }

    /// What moves.
    pub fn lifted(&self) -> &Lifted {
        &self.lifted
    }

    /// How many pairs of copper shapes were compared so far.
    pub fn compared(&self) -> usize {
        self.clearances.as_ref().map_or(0, Clearances::compared)
    }
}

impl SceneSnapshot {
    /// Takes the parts at `paths` out of `scene`, made from this snapshot and dressed as it is shown, to be moved.
    pub fn drag(&self, scene: &mut Scene, paths: &[&str]) -> DragPreview {
        let (moving, nets) = self.moving(paths);
        let clearance = self.header.clearance.filter(|_| self.view == ViewKey::Board);
        DragPreview {
            clearances: clearance.map(|c| Clearances::new(&self.to_scene(), &moving, &nets, c)),
            lifted: Lifted::new(scene, &moving),
        }
    }

    /// Takes the parts at `paths` out of `scene`, without looking at clearances.
    pub fn lift(&self, scene: &mut Scene, paths: &[&str]) -> Lifted {
        Lifted::new(scene, &self.moving(paths).0)
    }

    /// What moves with the parts at `paths`, and on a board the net of every pad.
    fn moving(&self, paths: &[&str]) -> (Moving, BTreeMap<PickId, PickId>) {
        let mut moving = Moving::default();
        for (id, pick) in &self.picks {
            let is_part = matches!(pick.kind, PickKind::Instance | PickKind::Pad | PickKind::Pin);
            if is_part && paths.iter().any(|path| within(&pick.name, path)) {
                moving.rigid.insert(*id);
            }
        }
        let mut nets = BTreeMap::new();
        if self.view != ViewKey::Board {
            return (moving, nets);
        }
        let of_kind = |kind: PickKind| {
            let picks = self.picks.iter().filter(move |(_, pick)| pick.kind == kind);
            picks.map(|(id, pick)| (pick.name.as_str(), *id))
        };
        let drawn: BTreeMap<&str, PickId> = of_kind(PickKind::Net).collect();
        let pads: BTreeMap<&str, PickId> = of_kind(PickKind::Pad).collect();
        for net in &self.nets.nets {
            let Some(id) = drawn.get(net.name.as_str()) else {
                continue;
            };
            let on_net = net.pins.iter().filter_map(|pin| pads.get(pin.as_str()));
            let on_net: BTreeSet<PickId> = on_net.copied().collect();
            nets.extend(on_net.iter().map(|pad| (*pad, *id)));
            let ends: BTreeSet<PickId> = on_net.intersection(&moving.rigid).copied().collect();
            if !ends.is_empty() {
                moving.ends.insert(*id, ends);
            }
        }
        (moving, nets)
    }
}

/// Whether the design path `name` is `path` or inside it (`r1.a`, `led[2]` in `led`).
pub fn within(name: &str, path: &str) -> bool {
    name == path
        || name
            .strip_prefix(path)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
}
