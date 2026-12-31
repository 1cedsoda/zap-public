//! The picture of a comparison: what is the same is grey, what is new green, what is gone red and drawn as an outline
//! where it was, what is another one amber, and what only a tool did anew blue. An arrow leads from the old place of a part
//! to its new one. Everything stays on its layer, so the layers of a board can be looked at one by one.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash as _;
use std::sync::Arc;

use zap_base::color::Rgba;
use zap_base::num::hash::Fnv1a64;
use zap_base::num::{Nm, Point2};
use zap_build::compare::{Change, Kind, Nature, Subject};
use zap_model::Path;
use zap_protocol::ViewKey;
use zap_protocol::compare::{Look, Marks};
use zap_protocol::scene::{Pick, PickKind, PlacedObject, SceneSnapshot};
use zap_scene::board::ZONE_ALPHA;
use zap_scene::board::affinity::AFFINITY_LAYER;
use zap_scene::{
    Cap, Fill, Item, Items, Layer, LayerId, LayerRole, PickId, Polyline, Scene, Shape, Style, faded,
};

use super::Drawn;

/// The layer of the arrows, above all others.
pub(super) const ARROWS: LayerId = LayerId(u32::MAX - 78);
/// A step shorter than this has no arrow: nobody would see it.
const SHORTEST: i64 = 100_000;

type Area = (Point2, Point2);

/// How something is marked, the most telling first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Mark {
    Removed,
    Added,
    Changed,
    Moved,
    Solved,
}

impl Mark {
    fn of(change: &Change) -> Option<Mark> {
        Some(match (change.kind, change.nature) {
            (_, Nature::Naming) => return None,
            (_, Nature::Solved) => Mark::Solved,
            (Kind::Added, _) => Mark::Added,
            (Kind::Removed, _) => Mark::Removed,
            (_, Nature::Electrical | Nature::Supply) => Mark::Changed,
            (_, Nature::Layout) => Mark::Moved,
        })
    }
}

#[derive(Clone, Copy)]
struct Palette {
    marks: Marks,
    /// How far what is the same is faded into the background.
    fade: u8,
    /// The width of the outline of what is gone, and of an arrow.
    line: Nm,
    arrow: Nm,
}

/// For a sheet, which is drawn in the light palette and themed by who shows it.
const SHEET: Palette = Palette {
    marks: Marks::SHEET,
    fade: 165,
    line: Nm(150_000),
    arrow: Nm(500_000),
};
const BOARD: Palette = Palette {
    marks: Marks::BOARD,
    fade: 175,
    line: Nm(50_000),
    arrow: Nm(100_000),
};

/// One state of a view.
#[derive(Debug)]
struct Half {
    scene: Scene,
    picks: HashMap<PickId, Pick>,
    objects: Vec<PlacedObject>,
    /// The changes that each thing in the view is about, by its pick.
    about: HashMap<PickId, Vec<usize>>,
}

/// A view in both states; one of them may lack it.
#[derive(Debug)]
pub(super) struct Both {
    old: Option<Half>,
    new: Option<Half>,
    /// The lines and areas of changed nets that both states have, by layer and shape.
    common: HashSet<(LayerId, u64)>,
}

/// The changes by what they name on one side.
#[derive(Default)]
struct Named<'c> {
    parts: BTreeMap<&'c str, Vec<usize>>,
    nets: BTreeMap<&'c str, Vec<usize>>,
    board: Vec<usize>,
}

impl<'c> Named<'c> {
    /// Those that `sheet` shows; the board without one.
    fn of(
        changes: &'c [Change],
        sheet: Option<&str>,
        name: impl Fn(&'c Change) -> Option<&'c str>,
    ) -> Named<'c> {
        let mut out = Named::default();
        for (at, change) in changes.iter().enumerate() {
            let is_shown = match change.subject {
                Subject::Part | Subject::Net => true,
                Subject::Symbol => sheet.is_some_and(|sheet| change.sheets.contains(sheet)),
                Subject::Board | Subject::Placement | Subject::Copper => sheet.is_none(),
                Subject::Bom => false,
            };
            let (true, Some(name)) = (is_shown, name(change)) else {
                continue;
            };
            match change.subject {
                Subject::Net | Subject::Copper => out.nets.entry(name).or_default().push(at),
                Subject::Board => out.board.push(at),
                _ => out.parts.entry(name).or_default().push(at),
            }
        }
        out
    }

    fn about(&self, pick: &Pick) -> Vec<usize> {
        match pick.kind {
            PickKind::Net => self.nets.get(pick.name.as_str()).cloned().unwrap_or_default(),
            PickKind::Board => self.board.clone(),
            PickKind::Affinity => Vec::new(),
            // What a part or a module that came or went holds came or went with it.
            PickKind::Instance | PickKind::Pin | PickKind::Pad | PickKind::Port | PickKind::Bus => {
                let path = Path::parse(&pick.name);
                let around = std::iter::successors(path, Path::parent);
                around
                    .filter_map(|p| self.parts.get(p.to_string().as_str()))
                    .flatten()
                    .copied()
                    .collect()
            }
        }
    }
}

impl Half {
    fn new(drawn: &Drawn, shift: (Nm, Nm)) -> Half {
        let snapshot = &drawn.scene;
        let mut scene = snapshot.flat().to_scene();
        scene.layers.remove(&AFFINITY_LAYER);
        let mut objects = snapshot.objects.clone();
        if shift != (Nm::ZERO, Nm::ZERO) {
            for layer in scene.layers.values_mut() {
                layer
                    .items
                    .change(|_| Some(()), |(), shape, _| shape.translate(shift.0, shift.1));
            }
            for object in &mut objects {
                object.at = Point2::new(plus(object.at.x, shift.0), plus(object.at.y, shift.1));
            }
        }
        Half {
            scene,
            picks: snapshot.picks.iter().cloned().collect(),
            objects,
            about: HashMap::new(),
        }
    }

    fn know(&mut self, named: &Named<'_>) {
        let about = self.picks.iter().map(|(id, pick)| (*id, named.about(pick)));
        self.about = about.filter(|(_, about)| !about.is_empty()).collect();
    }

    fn about(&self, pick: Option<PickId>) -> &[usize] {
        pick.and_then(|p| self.about.get(&p)).map_or(&[], Vec::as_slice)
    }

    fn is_net(&self, pick: Option<PickId>) -> bool {
        let pick = pick.and_then(|p| self.picks.get(&p));
        pick.is_some_and(|p| p.kind == PickKind::Net)
    }

    /// The layers with their runs of one pick.
    fn runs(&self) -> impl Iterator<Item = (LayerId, Option<PickId>, &Arc<Vec<Item>>)> {
        self.scene.layers.iter().flat_map(|(id, layer)| {
            let runs = layer.items.runs().iter();
            runs.map(|run| (*id, run.first().and_then(|item| item.pick), run))
        })
    }

    /// The middle of each part and symbol that some change is about, by its path.
    fn middles(&self) -> BTreeMap<&str, Point2> {
        let mut boxes: BTreeMap<&str, Area> = BTreeMap::new();
        for (_, pick, run) in self.runs().filter(|(_, pick, _)| !self.about(*pick).is_empty()) {
            let Some(pick) = pick.and_then(|p| self.picks.get(&p)) else {
                continue;
            };
            if pick.kind == PickKind::Instance {
                // A text is as long as its value.
                let shapes = run.iter().filter(|item| !matches!(item.shape, Shape::Text(_)));
                for area in shapes.filter_map(Item::bounds) {
                    let whole = around(boxes.get(pick.name.as_str()).copied(), area);
                    boxes.insert(&pick.name, whole);
                }
            }
        }
        let middle = |a: Nm, b: Nm| Nm(a.0 / 2 + b.0 / 2);
        let of = |(min, max): Area| Point2::new(middle(min.x, max.x), middle(min.y, max.y));
        boxes.into_iter().map(|(path, area)| (path, of(area))).collect()
    }
    /// The shapes of the nets that some change is about.
    fn shapes(&self) -> HashSet<(LayerId, u64)> {
        let runs = self
            .runs()
            .filter(|(_, pick, _)| self.is_net(*pick) && !self.about(*pick).is_empty());
        runs.flat_map(|(layer, _, run)| run.iter().map(move |item| (layer, fingerprint(&item.shape))))
            .collect()
    }
}

fn is_pour(item: &Item) -> bool {
    item.style.color.is_some_and(|c| c.a == ZONE_ALPHA)
}

fn outlined(item: &Item, color: Rgba, width: Nm) -> Item {
    let style = Style {
        color: Some(color),
        fill: match item.style.fill {
            Fill::Solid => Fill::Outline { width },
            outline @ Fill::Outline { .. } => outline,
        },
        ..Style::default()
    };
    Item {
        style,
        ..item.clone()
    }
}
fn fingerprint(shape: &Shape) -> u64 {
    let mut hash = Fnv1a64::default();
    shape.hash(&mut hash);
    hash.finish()
}

fn plus(a: Nm, b: Nm) -> Nm {
    Nm(a.0.saturating_add(b.0))
}

fn around(a: Option<Area>, b: Area) -> Area {
    let Some(a) = a else { return b };
    (
        Point2::new(a.0.x.min(b.0.x), a.0.y.min(b.0.y)),
        Point2::new(a.1.x.max(b.1.x), a.1.y.max(b.1.y)),
    )
}

impl Both {
    /// `old` is laid on `new` by `shift`.
    pub fn new(old: Option<Drawn>, new: Option<Drawn>, shift: (Nm, Nm)) -> Both {
        let mut old = old.map(|drawn| Half::new(&drawn, shift));
        let new = new.map(|drawn| Half::new(&drawn, (Nm::ZERO, Nm::ZERO)));
        if let (Some(old), Some(new)) = (&mut old, &new) {
            old.scene.layers = renumbered(std::mem::take(&mut old.scene.layers), &new.scene.layers);
        }
        Both {
            old,
            new,
            common: HashSet::new(),
        }
    }

    /// Finds what each of `changes` is about in this view; `sheet` is the path of its instance.
    pub fn know(&mut self, sheet: Option<&str>, changes: &[Change]) {
        if let Some(old) = &mut self.old {
            old.know(&Named::of(changes, sheet, |c| c.was.as_deref()));
        }
        if let Some(new) = &mut self.new {
            new.know(&Named::of(changes, sheet, |c| c.is.as_deref()));
        }
        if let (Some(old), Some(new)) = (&self.old, &self.new) {
            self.common = &old.shapes() & &new.shapes();
        }
    }

    /// The box around each change that this view shows.
    pub fn places(&self, changes: &[Change]) -> BTreeMap<usize, Area> {
        let mut out: BTreeMap<usize, Area> = BTreeMap::new();
        for half in [&self.old, &self.new].into_iter().flatten() {
            for (layer, pick, run) in half.runs() {
                for at in half.about(pick) {
                    let is_copper = changes.get(*at).is_some_and(|c| c.subject == Subject::Copper);
                    let shown = run.iter().filter(|item| !is_copper || self.is_lone(layer, item));
                    if let Some(area) = shown.filter_map(Item::bounds).reduce(|a, b| around(Some(a), b)) {
                        let whole = around(out.get(at).copied(), area);
                        out.insert(*at, whole);
                    }
                }
            }
        }
        out
    }

    /// Whether only one of the states has the line or area of a changed net.
    fn is_lone(&self, layer: LayerId, item: &Item) -> bool {
        !self.common.contains(&(layer, fingerprint(&item.shape)))
    }

    pub fn scene(&self, view: &ViewKey, look: Look, changes: &[Change]) -> SceneSnapshot {
        let is_board = matches!(view, ViewKey::Diff { sheet: None, .. });
        let colors = if is_board { BOARD } else { SHEET };
        let shown = match look {
            Look::Before => self.old.as_ref(),
            Look::Overlay | Look::After => self.new.as_ref(),
        };
        // The colours need the background even where the state in front lacks the view.
        let any = shown.or(self.old.as_ref()).or(self.new.as_ref());
        let mut scene = Scene::new(any.map_or(Rgba::BLACK, |half| half.scene.background));
        if let Some(any) = any {
            scene.fonts.clone_from(&any.scene.fonts);
            scene.font_weight = any.scene.font_weight;
            scene.grid = any.scene.grid;
        }
        let mut picks: BTreeMap<PickId, Pick> = BTreeMap::new();
        let mut layers: BTreeMap<LayerId, (Layer, [Items; 3])> = BTreeMap::new();
        let painter = Painter {
            both: self,
            colors,
            background: scene.background,
            changes,
        };
        if let Some(half) = shown {
            picks.extend(half.picks.iter().map(|(id, pick)| (*id, pick.clone())));
            for (id, layer) in &half.scene.layers {
                let [same, _, marked] = &mut layers
                    .entry(*id)
                    .or_insert_with(|| (bare(layer), Default::default()))
                    .1;
                for item in &layer.items {
                    match painter.mark(half, *id, item) {
                        None => same.push(painter.gray(layer, item)),
                        // A pour gives way to everything: only its edge says something, or most of the board
                        // would be marked.
                        Some(mark) if is_pour(item) => {
                            same.push(painter.gray(layer, item));
                            if mark != Mark::Changed {
                                marked.push(outlined(item, painter.color(mark, look), colors.line));
                            }
                        }
                        Some(mark) => marked.push(painter.marked((*id, layer), item, mark, look)),
                    }
                }
            }
        }
        if let (Look::Overlay, Some(old)) = (look, &self.old) {
            picks.extend(old.picks.iter().map(|(id, pick)| (*id, pick.clone())));
            for (id, layer) in &old.scene.layers {
                let mut gone = layer
                    .items
                    .iter()
                    .filter_map(|item| painter.gone(old, (*id, layer), item))
                    .peekable();
                if gone.peek().is_some() {
                    let entry = layers
                        .entry(*id)
                        .or_insert_with(|| (bare(layer), Default::default()));
                    entry.1[1].extend(gone);
                }
            }
            let arrows = painter.arrows(old);
            if !arrows.is_empty() {
                let z = layers
                    .values()
                    .map(|(l, _)| l.z)
                    .max()
                    .unwrap_or(0)
                    .saturating_add(1);
                let role = LayerRole::Custom("Diff".into());
                let mut layer = Layer::new("Moves", role, colors.marks.added, z);
                layer.elevation = layers
                    .values()
                    .map(|(l, _)| l.elevation)
                    .max()
                    .unwrap_or(Nm::ZERO);
                layers.insert(ARROWS, (layer, [Items::default(), Items::default(), arrows]));
            }
        }
        for (id, (mut layer, parts)) in layers {
            for run in parts.into_iter().flat_map(Items::into_runs) {
                layer.items.push_run(run);
            }
            scene.layers.insert(id, layer);
        }
        let objects = shown.map(|half| half.objects.clone()).unwrap_or_default();
        SceneSnapshot::new(view.clone(), &scene, picks.into_iter().collect(), objects)
    }
}

/// The layer without what is on it.
fn bare(layer: &Layer) -> Layer {
    Layer {
        items: Items::default(),
        ..layer.clone()
    }
}

/// The layers of the old state under the ids of the same ones in `new`: ids count the stackup, which may be another one.
fn renumbered(old: BTreeMap<LayerId, Layer>, new: &BTreeMap<LayerId, Layer>) -> BTreeMap<LayerId, Layer> {
    let is_same = |a: &Layer, b: &Layer| a.name == b.name && a.role == b.role;
    let mut taken: BTreeSet<LayerId> = new.keys().copied().collect();
    let mut out = BTreeMap::new();
    for (id, layer) in old {
        let same = new.get(&id).filter(|l| is_same(l, &layer)).map(|_| id);
        let same = same.or_else(|| new.iter().find(|(_, l)| is_same(l, &layer)).map(|(id, _)| *id));
        let to = same.unwrap_or_else(|| {
            let mut free = LayerId(id.0 | (1 << 30));
            while !taken.insert(free) {
                free = LayerId(free.0.wrapping_add(1));
            }
            free
        });
        out.insert(to, layer);
    }
    out
}

struct Painter<'s> {
    both: &'s Both,
    colors: Palette,
    background: Rgba,
    changes: &'s [Change],
}

impl Painter<'_> {
    /// What is different about `item` of the state in front.
    fn mark(&self, half: &Half, id: LayerId, item: &Item) -> Option<Mark> {
        let marks = half.about(item.pick).iter().filter_map(|at| {
            let change = self.changes.get(*at)?;
            let is_there = change.subject != Subject::Copper || self.both.is_lone(id, item);
            Mark::of(change).filter(|_| is_there)
        });
        marks.min()
    }

    fn color(&self, mark: Mark, look: Look) -> Rgba {
        match (mark, look) {
            (Mark::Removed, _) | (Mark::Moved, Look::Before) => self.colors.marks.removed,
            (Mark::Added | Mark::Moved, _) => self.colors.marks.added,
            (Mark::Changed, _) => self.colors.marks.changed,
            (Mark::Solved, _) => self.colors.marks.solved,
        }
    }

    fn marked(&self, (id, layer): (LayerId, &Layer), item: &Item, mark: Mark, look: Look) -> Item {
        let own = item.style.color.unwrap_or(layer.color);
        let mut color = self.color(mark, look);
        // The lines of a changed net that are as they were lead to the change and are not it.
        if mark == Mark::Changed && self.both.common.contains(&(id, fingerprint(&item.shape))) {
            color = faded(color, self.background, 140);
        }
        self.tinted(item, own, color)
    }

    fn gray(&self, layer: &Layer, item: &Item) -> Item {
        let gray = |c: Rgba| {
            let light = (u32::from(c.r) * 30 + u32::from(c.g) * 59 + u32::from(c.b) * 11) / 100;
            let light = u8::try_from(light).unwrap_or(u8::MAX);
            faded(
                Rgba::new(light, light, light, c.a),
                self.background,
                self.colors.fade,
            )
        };
        let style = Style {
            color: Some(gray(item.style.color.unwrap_or(layer.color))),
            fade_to: item.style.fade_to.map(gray),
            hatch: item.style.hatch.map(|(c, width)| (gray(c), width)),
            ..item.style
        };
        Item {
            style,
            ..item.clone()
        }
    }

    /// `item` in `color`; what hardly stands out from the background, as the body of a symbol, stays as pale.
    fn tinted(&self, item: &Item, own: Rgba, color: Rgba) -> Item {
        let color = match self.is_pale(own) {
            true => faded(color, self.background, 215),
            false => color,
        };
        let style = Style {
            color: Some(color.with_alpha(own.a)),
            fade_to: None,
            hatch: None,
            ..item.style
        };
        Item {
            style,
            ..item.clone()
        }
    }

    fn is_pale(&self, color: Rgba) -> bool {
        let far = |a: u8, b: u8| a.abs_diff(b);
        let bg = self.background;
        far(color.r, bg.r).max(far(color.g, bg.g)).max(far(color.b, bg.b)) < 70
    }

    /// `item` of the old state as what is no longer there; `None` when it still is, or another one is in its place.
    fn gone(&self, old: &Half, (id, layer): (LayerId, &Layer), item: &Item) -> Option<Item> {
        let mut color = None;
        let mut whole = false;
        for change in old.about(item.pick).iter().filter_map(|at| self.changes.get(*at)) {
            let is_line = matches!(change.subject, Subject::Net | Subject::Copper);
            if is_line && !self.both.is_lone(id, item) {
                continue;
            }
            // The pour of a net that has another pin now is not another pour for it.
            if change.subject == Subject::Net && change.kind == Kind::Changed && is_pour(item) {
                continue;
            }
            match (change.kind, change.nature) {
                (_, Nature::Naming) => {}
                // Where the router went before says nothing about the design, and a pour gives way to everything.
                (_, Nature::Solved) if is_line || change.subject == Subject::Board => {}
                (_, Nature::Solved) => color = color.or(Some(self.colors.marks.solved)),
                // Its place is what counts there, or its outline.
                (Kind::Changed, _) if change.subject == Subject::Part => {}
                (kind, _) => {
                    color = Some(self.colors.marks.removed);
                    whole |= kind == Kind::Removed;
                }
            }
        }
        let color = color?;
        let own = item.style.color.unwrap_or(layer.color);
        let is_area = matches!(item.shape, Shape::Polygon(_) | Shape::Circle(_));
        // The texts of a symbol that moved stand at its new place.
        if (is_area && self.is_pale(own)) || (!whole && matches!(item.shape, Shape::Text(_))) {
            return None;
        }
        Some(outlined(item, color, self.colors.line))
    }

    /// From the old place of everything that moved to the new one.
    fn arrows(&self, old: &Half) -> Items {
        let Some(new) = &self.both.new else {
            return Items::default();
        };
        let mut out = Vec::new();
        let (was, now) = (old.middles(), new.middles());
        let shown: BTreeSet<usize> = new.about.values().flatten().copied().collect();
        let moves = shown.into_iter().filter_map(|at| self.changes.get(at));
        for change in moves.filter(|c| c.kind == Kind::Moved) {
            let ends = change.was.as_deref().zip(change.is.as_deref());
            let ends = ends.and_then(|(a, b)| Some((*was.get(a)?, *now.get(b)?)));
            let Some((from, to)) = ends else { continue };
            let color = match change.nature {
                Nature::Solved => self.colors.marks.solved,
                _ => self.colors.marks.added,
            };
            out.extend(arrow(from, to, self.colors.arrow, color));
        }
        out.into()
    }
}

/// A line from `from` to `to` with a head there.
fn arrow(from: Point2, to: Point2, width: Nm, color: Rgba) -> Vec<Item> {
    #[allow(clippy::cast_precision_loss, reason = "a drawing, far below 2^53 nm")]
    let (dx, dy) = ((to.x.0 - from.x.0) as f64, (to.y.0 - from.y.0) as f64);
    let long = dx.hypot(dy);
    #[allow(clippy::cast_precision_loss, reason = "as above")]
    if long < SHORTEST as f64 {
        return Vec::new();
    }
    #[allow(clippy::cast_precision_loss, reason = "as above")]
    let head = (width.0 as f64 * 6.0).min(long / 2.0);
    let (ux, uy) = (dx / long, dy / long);
    #[allow(clippy::cast_possible_truncation, reason = "within the drawing")]
    let back = |side: f64| {
        Point2::new(
            Nm(to.x.0 - (head * (ux - side * uy * 0.5)).round() as i64),
            Nm(to.y.0 - (head * (uy + side * ux * 0.5)).round() as i64),
        )
    };
    let line = |points: Vec<Point2>| {
        Item::new(Polyline {
            points,
            width,
            cap: Cap::Round,
            closed: false,
        })
        .with_style(Style {
            color: Some(color),
            ..Style::default()
        })
    };
    vec![line(vec![from, to]), line(vec![back(1.0), to, back(-1.0)])]
}
