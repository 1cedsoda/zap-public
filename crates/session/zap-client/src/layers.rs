//! Which layers the canvases show: those hidden by hand, the copper layer worked on alone, and named sets of both. The
//! sheets, the board and the images of files each have their own. A set names its layers, so it outlives a change of the
//! stackup.

use std::collections::{BTreeMap, BTreeSet};

use zap_protocol::ViewKey;
use zap_protocol::scene::SceneSnapshot;
use zap_scene::LayerId;

use crate::focus::Canvas;
use crate::layout::CopperSide;
use crate::{Client, Connection};

/// Layers under a name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerSet {
    pub name: String,
    /// The layers left out, by their names.
    pub hidden: BTreeSet<String>,
    /// The copper layer shown alone, the others dimmed.
    pub single: Option<CopperSide>,
}

/// The layers of every canvas.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layers {
    hidden: BTreeMap<Canvas, BTreeSet<LayerId>>,
    /// The board shows the copper layer worked on, and the others dimmed.
    pub single: bool,
    sets: BTreeMap<Canvas, Vec<LayerSet>>,
}

/// The canvas whose layers `view` has: a comparison those of what it compares.
pub fn canvas_of(view: &ViewKey) -> Canvas {
    match view {
        ViewKey::Diff { sheet: None, .. } => Canvas::Board,
        ViewKey::Diff { sheet: Some(_), .. } => Canvas::Schematic,
        other => Canvas::from(other),
    }
}

impl Layers {
    pub fn hidden(&self, view: &ViewKey) -> Option<&BTreeSet<LayerId>> {
        self.hidden.get(&canvas_of(view))
    }

    pub fn is_hidden(&self, view: &ViewKey, layer: LayerId) -> bool {
        self.hidden(view).is_some_and(|hidden| hidden.contains(&layer))
    }

    pub fn hide(&mut self, view: &ViewKey, layer: LayerId, hide: bool) {
        let hidden = self.hidden.entry(canvas_of(view)).or_default();
        if hide {
            hidden.insert(layer);
        } else {
            hidden.remove(&layer);
        }
    }

    pub fn show_all(&mut self, view: &ViewKey) {
        self.hidden.remove(&canvas_of(view));
    }

    /// The sets of the canvas of `view`, by name.
    pub fn sets(&self, view: &ViewKey) -> &[LayerSet] {
        self.sets.get(&canvas_of(view)).map_or(&[], Vec::as_slice)
    }

    /// Every set with its canvas, to be saved.
    pub fn all_sets(&self) -> impl Iterator<Item = (Canvas, &LayerSet)> {
        self.sets
            .iter()
            .flat_map(|(canvas, sets)| sets.iter().map(|set| (*canvas, set)))
    }

    /// Puts `set` among those of `canvas`, in place of the one of its name.
    pub fn put(&mut self, canvas: Canvas, set: LayerSet) {
        let sets = self.sets.entry(canvas).or_default();
        match sets.binary_search_by(|s| s.name.cmp(&set.name)) {
            Ok(at) => sets[at] = set,
            Err(at) => sets.insert(at, set),
        }
    }

    pub fn remove(&mut self, view: &ViewKey, name: &str) -> bool {
        let Some(sets) = self.sets.get_mut(&canvas_of(view)) else {
            return false;
        };
        let before = sets.len();
        sets.retain(|set| set.name != name);
        sets.len() < before
    }

    /// Forgets the sets of every canvas.
    pub fn clear_sets(&mut self) {
        self.sets.clear();
    }
}

fn names<'a>(scene: &'a SceneSnapshot, wanted: impl Fn(LayerId) -> bool + 'a) -> BTreeSet<String> {
    let layers = scene.layers.iter().filter(move |l| wanted(l.id));
    layers.map(|l| l.info.name.clone()).collect()
}

impl<C: Connection> Client<C> {
    /// What the canvas of `view` shows now, as a set called `name`; `None` before there is a scene.
    fn layers_now(&self, view: &ViewKey, name: &str) -> Option<LayerSet> {
        let scene = self.replica.scenes.get(view)?;
        let layers = &self.view.layers;
        let single = layers.single && canvas_of(view) == Canvas::Board;
        Some(LayerSet {
            name: name.to_owned(),
            hidden: names(scene, |id| layers.is_hidden(view, id)),
            single: single.then_some(self.layout.layer),
        })
    }

    /// Keeps what the canvas of `view` shows as the set `name`.
    pub fn save_layer_set(&mut self, view: &ViewKey, name: &str) -> bool {
        let name = name.trim();
        let Some(set) = self.layers_now(view, name).filter(|_| !name.is_empty()) else {
            return false;
        };
        self.view.layers.put(canvas_of(view), set);
        true
    }

    /// Shows the set `name`; `false` when the canvas of `view` has none of that name.
    pub fn show_layer_set(&mut self, view: &ViewKey, name: &str) -> bool {
        let sets = self.view.layers.sets(view).iter();
        let Some(set) = sets.clone().find(|set| set.name == name).cloned() else {
            return false;
        };
        let Some(scene) = self.replica.scenes.get(view) else {
            return false;
        };
        self.view.layers.show_all(view);
        for layer in scene.layers.iter().filter(|l| set.hidden.contains(&l.info.name)) {
            self.view.layers.hide(view, layer.id, true);
        }
        if canvas_of(view) == Canvas::Board {
            self.view.layers.single = set.single.is_some();
            // A layer the stackup lost leaves the one worked on.
            if let Some(side) = set.single.filter(|side| self.copper_sides().contains(side)) {
                self.layout.layer = side;
            }
        }
        true
    }

    /// The set that is what the canvas of `view` shows.
    pub fn layer_set_shown(&self, view: &ViewKey) -> Option<&str> {
        let scene = self.replica.scenes.get(view)?;
        let there = names(scene, |_| true);
        let now = self.layers_now(view, "")?;
        let is_shown = |set: &&LayerSet| {
            set.single == now.single && set.hidden.intersection(&there).eq(now.hidden.iter())
        };
        let found = self.view.layers.sets(view).iter().find(is_shown)?;
        Some(&found.name)
    }

    /// Shows only the layers of `view` called one of `wanted`. The names that no layer has come back, and then nothing
    /// changes.
    pub fn show_only_layers(&mut self, view: &ViewKey, wanted: &[String]) -> Vec<String> {
        let Some(scene) = self.replica.scenes.get(view) else {
            return wanted.to_vec();
        };
        let there = names(scene, |_| true);
        let unknown: Vec<String> = wanted.iter().filter(|w| !there.contains(*w)).cloned().collect();
        if unknown.is_empty() {
            for layer in &scene.layers {
                let is_wanted = wanted.contains(&layer.info.name);
                self.view.layers.hide(view, layer.id, !is_wanted);
            }
        }
        unknown
    }
}

#[cfg(test)]
mod tests;
