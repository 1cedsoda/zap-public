//! The first answer to a part that was moved: what is shown now with the part, its pads, the lines of its nets and the
//! tracks that led to it changed, and all else left. It takes from the new design where its parts are and nothing more;
//! the scene of the whole board follows and has the last word on everything.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_build::Build;
use zap_geom::board::{Placement, Placements};
use zap_geom::layers::Side;
use zap_model::Path;
use zap_protocol::scene::{Group, GroupKey, LayerDelta, LayerSnapshot, PlacedObject, SceneDelta, Splice};
use zap_scene::board::{Moved, RATSNEST, build_moved, mark_bodies};
use zap_scene::{Body, Item, PickId, Source, SourceId};

use super::BoardState;
use crate::editor::views::{Drawn, Shared, picked};

/// With more parts than this the whole scene takes little longer.
const FEW: usize = 500;

impl BoardState {
    /// What to change in `drawn`, which the clients see, to have the parts where `now` has them. `before` is the design
    /// it was drawn from, with `shared`. `None` where nothing moved, or where the whole scene is as good at once: at a
    /// board that is kept, and at one of several regions, whose copper goes by where a part is.
    /// one of several regions, whose copper goes by where a part is.
    pub(crate) fn moved(
        &mut self,
        drawn: &Drawn,
        (before, now): (&Build, &Build),
        shared: &Shared,
    ) -> Option<First> {
        let laid_out = &self.shown.as_ref()?.laid_out;
        let (board, solved) = (&laid_out.board, &laid_out.solution.moved);
        if board.is_divided() {
            return None;
        }
        let (was, is) = (&before.elaborated().placements, &now.elaborated().placements);
        // A part the solver moved is where the solver has it next, and not where its statement says.
        let changed: BTreeMap<Path, Placement> = is
            .iter()
            .filter(|(path, at)| was.get(*path).is_some_and(|was| was != *at))
            .map(|(path, at)| (path.clone(), Placement::from_placed(at)))
            .filter(|(path, at)| board.placements.get(path) != Some(at) && !solved.contains(path))
            .collect();
        if changed.is_empty() {
            return None;
        }
        let is_there = |kept: &Placements| changed.iter().all(|(path, at)| kept.get(path) == Some(at));
        if self.kept.iter().any(|(_, kept, _)| is_there(kept.placements())) {
            return None;
        }

        let mut placements = board.placements.clone();
        for (path, at) in &changed {
            placements.place(path.clone(), *at);
        }
        let design = &before.elaborated().design;
        let below = changed.keys().flat_map(|top| {
            let from = design.instances().range(top.clone()..);
            from.map(|(path, _)| path)
                .take_while(move |path| path.starts_with(top))
        });
        let moved: BTreeSet<&Path> = below
            .filter(|path| design.is_on_board(path))
            .filter(|path| placements.world(path) != board.placements.world(path))
            .collect();
        if moved.is_empty() || moved.len() > FEW {
            return None;
        }
        // What lies inside something that moved lies elsewhere on the board, too.
        let shown: BTreeMap<Path, Placement> = placements
            .iter()
            .map(|(path, _)| path)
            .filter(|path| changed.keys().any(|top| path.starts_with(top)))
            .filter_map(|path| Some((path.clone(), placements.on_board(path)?)))
            .collect();
        let with = (before.ready_footprints(), &*shared.colors);
        let mut moved = build_moved(design, board, placements, with, &moved, &mut self.scenes);
        mark_bodies(&mut moved.view.scene.bodies, &self.colliding);
        Some(first(drawn, &moved, &shown))
    }
}

/// What the first answer changes in what the clients see. It is told as it is, and put into the scene only when somebody
/// needs that: to copy a large scene takes as long as to find what moved.
#[derive(Debug)]
pub(crate) struct First {
    pub delta: SceneDelta,
    /// What made the new items, where the scene does not have it.
    sources: Vec<(SourceId, Source)>,
}

impl First {
    pub fn put(&self, drawn: &mut Drawn) {
        drawn.scene_mut().apply(&self.delta);
        if !self.sources.is_empty() {
            Arc::make_mut(&mut drawn.sources).extend(self.sources.iter().cloned());
        }
    }
}

/// What to change in `drawn` to have what `moved` has in the places of what it replaces, with the parts and blocks of
/// `shown` where these say.
fn first(drawn: &Drawn, moved: &Moved, shown: &BTreeMap<Path, Placement>) -> First {
    let scene = &drawn.scene;
    let view = &moved.view;
    let new_meshes = view.scene.meshes.iter().filter(|(id, _)| {
        let there = scene.meshes.binary_search_by_key(*id, |m| m.0);
        there.is_err()
    });
    let is_shown = |id: &PickId| moved.parts.contains(id) || moved.nets.contains(id);
    let picks = view.picks.iter().filter(|(id, _)| is_shown(id));
    let picks = picks.filter_map(|(id, pick)| {
        let at = scene.picks.binary_search_by_key(id, |p| p.0).err()?;
        let insert = vec![(*id, picked(pick, &BTreeMap::new()))];
        Some(Splice {
            at,
            remove: 0,
            insert,
        })
    });
    let objects = shown.iter().filter_map(|(path, place)| {
        let path = path.to_string();
        let at = scene
            .objects
            .binary_search_by(|o| o.path.as_str().cmp(&path))
            .ok()?;
        let object = PlacedObject {
            at: place.position,
            rotation: place.rotation,
            bottom: place.side == Side::Bottom,
            locked: place.locked,
            ..scene.objects.get(at)?.clone()
        };
        let insert = vec![object];
        Some(Splice {
            at,
            remove: 1,
            insert,
        })
    });
    // The order of the texts is not that of the paths.
    let mut objects: Vec<_> = objects.collect();
    objects.sort_by_key(|splice| splice.at);
    let sources = view
        .sources
        .iter()
        .filter(|(id, _)| !drawn.sources.contains_key(id));
    First {
        delta: SceneDelta {
            view: scene.view.clone(),
            header: None,
            layers: scene
                .layers
                .iter()
                .filter_map(|layer| items(layer, moved))
                .collect(),
            removed_layers: Vec::new(),
            meshes: new_meshes.map(|(id, mesh)| (*id, Arc::clone(mesh))).collect(),
            removed_meshes: Vec::new(),
            bodies: bodies(drawn, moved),
            picks: picks.collect(),
            objects,
            nets: None,
        },
        sources: sources.map(|(id, source)| (*id, source.clone())).collect(),
    }
}

fn items(layer: &LayerSnapshot, moved: &Moved) -> Option<LayerDelta> {
    let is_ratsnest = layer.id == RATSNEST;
    let goes = |id: PickId| moved.parts.contains(&id) || (is_ratsnest && moved.nets.contains(&id));
    let mut new: BTreeMap<PickId, Vec<Group>> = BTreeMap::new();
    let runs = moved.view.scene.layers.get(&layer.id);
    for run in runs.into_iter().flat_map(|l| l.items.runs()) {
        let Some(pick) = run.first().and_then(|item| item.pick).filter(|id| goes(*id)) else {
            continue;
        };
        let of = new.entry(pick).or_default();
        let n = u32::try_from(of.len()).unwrap_or(u32::MAX);
        of.push(Group {
            key: GroupKey { id: pick.0, n },
            items: Arc::clone(run),
        });
    }
    let stays = |item: &Item| match is_ratsnest {
        true => moved.is_line_elsewhere(item),
        false => Moved::stays(item),
    };
    let mut delta = LayerDelta {
        id: layer.id,
        info: None,
        order: None,
        upsert: Vec::new(),
        removed: Vec::new(),
    };
    let mut order = Vec::with_capacity(layer.groups.len());
    for group in &layer.groups {
        let id = PickId(group.key.id);
        if goes(id) {
            delta.removed.push(group.key);
            for group in new.remove(&id).into_iter().flatten() {
                order.push(group.key);
                delta.upsert.push(group);
            }
        } else if (moved.nets.contains(&id) || moved.large.contains(&id)) && !group.items.iter().all(stays) {
            let left: Vec<Item> = group.items.iter().filter(|item| stays(item)).cloned().collect();
            if left.is_empty() {
                delta.removed.push(group.key);
            } else {
                order.push(group.key);
                let (key, items) = (group.key, Arc::new(left));
                delta.upsert.push(Group { key, items });
            }
        } else {
            order.push(group.key);
        }
    }
    for group in new.into_values().flatten() {
        order.push(group.key);
        delta.upsert.push(group);
    }
    if delta.upsert.is_empty() && delta.removed.is_empty() {
        return None;
    }
    let is_new: BTreeSet<GroupKey> = delta.upsert.iter().map(|group| group.key).collect();
    delta.removed.retain(|key| !is_new.contains(key));
    let left = layer.groups.iter().map(|group| group.key);
    let gone: BTreeSet<GroupKey> = delta.removed.iter().copied().collect();
    let left = left.filter(|key| !gone.contains(key));
    if !left.eq(order.iter().copied()) {
        delta.order = Some(order);
    }
    Some(delta)
}

fn bodies(drawn: &Drawn, moved: &Moved) -> Vec<Splice<Body>> {
    let mut new: BTreeMap<PickId, Vec<Body>> = BTreeMap::new();
    for body in &moved.view.scene.bodies {
        if let Some(pick) = body.pick {
            new.entry(pick).or_default().push(*body);
        }
    }
    let is_area = |body: &Body| {
        let source = body.source.and_then(|id| drawn.sources.get(&id));
        matches!(source, Some(Source::Zone(_) | Source::Artwork(_)))
    };
    let mut out = Vec::new();
    let old = &drawn.scene.bodies;
    for (at, body) in old.iter().enumerate() {
        let Some(pick) = body.pick else { continue };
        let is_of_net = moved.nets.contains(&pick) || moved.large.contains(&pick);
        if moved.parts.contains(&pick) || (is_of_net && !is_area(body)) {
            let insert = new.remove(&pick).unwrap_or_default();
            out.push(Splice {
                at,
                remove: 1,
                insert,
            });
        }
    }
    let insert: Vec<Body> = new.into_values().flatten().collect();
    if !insert.is_empty() {
        let at = old.len();
        out.push(Splice {
            at,
            remove: 0,
            insert,
        });
    }
    out
}
