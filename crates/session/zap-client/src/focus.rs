//! The focus: one net, or the wiring of one part or block, that the canvases show while everything else is
//! dimmed. A hover sets it until the pointer moves on, a double click makes it sticky until it is ended.
//!
//! There is one focus per session. It names a net of the design or an instance path, never what one view
//! calls it, so the board shows the focus set on a sheet and a sheet the one set on the board. A canvas
//! shows the focus set in the other one when it follows it ([`FocusState::set_following`]); what it is set
//! in always shows it. Which items that lights is computed from the replica's net table, without the server.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
use zap_protocol::ViewKey;
use zap_protocol::scene::{NetTable, Pick, PickKind, SceneSnapshot};
use zap_scene::{Item, LayerRole, PickId, Shape};

use crate::{view, within};

/// What the focus is on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FocusTarget {
    /// A net, by its name in the design's net table.
    Net(String),
    /// Every net at a pin of a part, or every net that crosses the ports of a block, by instance path.
    Wiring(String),
}

/// The kinds of canvas. Sheets count as one: the focus stays when another sheet is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Canvas {
    Schematic,
    Board,
    /// The images of fabrication files and of comparisons.
    File,
}

impl From<&ViewKey> for Canvas {
    fn from(view: &ViewKey) -> Canvas {
        match view {
            ViewKey::Schematic { .. } => Canvas::Schematic,
            ViewKey::Board => Canvas::Board,
            ViewKey::File { .. } | ViewKey::Diff { .. } => Canvas::File,
        }
    }
}

/// The focus of the session and which canvases follow the one set in the other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FocusState {
    hover: Option<(FocusTarget, Canvas)>,
    /// Without a canvas it was set by a command, and every canvas shows it.
    sticky: Option<(FocusTarget, Option<Canvas>)>,
    following: BTreeSet<Canvas>,
    /// Who pointed at the sticky focus, when it was not the person at this window.
    by: Option<String>,
}

impl FocusState {
    /// What `canvas` shows in focus: the sticky focus, else the hovered one.
    pub fn shown(&self, canvas: Canvas) -> Option<&FocusTarget> {
        self.sticky(canvas).or_else(|| {
            self.hover
                .as_ref()
                .filter(|(_, from)| self.sees(canvas, *from))
                .map(|(target, _)| target)
        })
    }

    /// The sticky focus as `canvas` shows it.
    pub fn sticky(&self, canvas: Canvas) -> Option<&FocusTarget> {
        self.sticky
            .as_ref()
            .filter(|(_, from)| from.is_none_or(|from| self.sees(canvas, from)))
            .map(|(target, _)| target)
    }

    fn sees(&self, canvas: Canvas, from: Canvas) -> bool {
        canvas == from || self.following.contains(&canvas)
    }

    /// The pointer in `canvas` is over `target`, or over nothing to focus. A canvas that shows a sticky focus
    /// takes no hover. Returns whether anything changed.
    pub fn hover(&mut self, canvas: Canvas, target: Option<FocusTarget>) -> bool {
        let next = target
            .filter(|_| self.sticky(canvas).is_none())
            .map(|target| (target, canvas));
        // Leaving one canvas does not end what is hovered in the other.
        if next == self.hover || (next.is_none() && self.hover.as_ref().is_some_and(|(_, c)| *c != canvas)) {
            return false;
        }
        self.hover = next;
        true
    }

    /// Makes `target` the sticky focus, set in `canvas` or, by a command, everywhere.
    pub fn stick(&mut self, target: FocusTarget, canvas: Option<Canvas>) {
        self.hover = None;
        self.by = None;
        self.sticky = Some((target, canvas));
    }

    /// Says that `who` set the sticky focus, for the person who sees it.
    pub fn set_by(&mut self, who: &str) {
        self.by = self.sticky.is_some().then(|| who.to_owned());
    }

    /// Who pointed at the sticky focus, if someone else did.
    pub fn by(&self) -> Option<&str> {
        self.by.as_deref()
    }
    /// Ends the focus, sticky or hovered; whether a sticky one ended.
    pub fn clear(&mut self) -> bool {
        self.hover = None;
        self.by = None;
        self.sticky.take().is_some()
    }

    pub fn following(&self, canvas: Canvas) -> bool {
        self.following.contains(&canvas)
    }

    /// Whether `canvas` shows the focus set in the other canvas too.
    pub fn set_following(&mut self, canvas: Canvas, follow: bool) {
        if follow {
            self.following.insert(canvas);
        } else {
            self.following.remove(&canvas);
        }
    }
}

/// The nets of a table by every name and pin path they go by.
#[derive(Debug)]
pub struct NetIndex<'a> {
    table: &'a NetTable,
    by_path: BTreeMap<&'a str, usize>,
}

impl<'a> NetIndex<'a> {
    pub fn new(table: &'a NetTable) -> NetIndex<'a> {
        let mut by_path = BTreeMap::new();
        for (i, net) in table.nets.iter().enumerate() {
            for path in net.pins.iter().chain(&net.names) {
                by_path.insert(path.as_str(), i);
            }
        }
        // A net's own name wins over whatever else goes by it.
        by_path.extend(
            table
                .nets
                .iter()
                .enumerate()
                .map(|(i, net)| (net.name.as_str(), i)),
        );
        NetIndex { table, by_path }
    }

    /// The index in the table of the net called or joining `path`.
    pub fn at(&self, path: &str) -> Option<usize> {
        self.by_path.get(path).copied()
    }

    /// The name of the net at `index` of the table.
    pub fn name(&self, index: usize) -> &'a str {
        self.table.nets.get(index).map_or("", |net| net.name.as_str())
    }
    /// The net of a picked net, pin, pad or port.
    pub fn of_pick(&self, pick: &Pick) -> Option<usize> {
        match pick.kind {
            PickKind::Net | PickKind::Pin | PickKind::Pad | PickKind::Port => self.at(&pick.name),
            PickKind::Instance | PickKind::Bus | PickKind::Board | PickKind::Affinity => None,
        }
    }

    /// The nets in focus with `target`, as indices into the table.
    pub fn nets_of(&self, target: &FocusTarget) -> BTreeSet<usize> {
        match target {
            FocusTarget::Net(name) => self.at(name).into_iter().collect(),
            FocusTarget::Wiring(path) => {
                let block = self.table.blocks.iter().any(|b| b == path);
                self.table
                    .nets
                    .iter()
                    .enumerate()
                    .filter(|(_, net)| {
                        let mut members = net.pins.iter().chain(&net.names);
                        if block {
                            // A net wholly inside the block does not reach its ports.
                            let inside = members.clone().any(|m| within(m, path));
                            inside && members.any(|m| !within(m, path))
                        } else {
                            members.any(|m| within(m, path))
                        }
                    })
                    .map(|(i, _)| i)
                    .collect()
            }
        }
    }

    /// The target of a click or hover on `pick`: a net, for a pin the net it is on, else the instance.
    pub fn target(&self, pick: &Pick) -> Option<FocusTarget> {
        let net = |i: usize| self.table.nets.get(i).map(|n| FocusTarget::Net(n.name.clone()));
        match pick.kind {
            PickKind::Net | PickKind::Port | PickKind::Pin | PickKind::Pad => match self.of_pick(pick) {
                Some(i) => net(i),
                // A bus pin is on no net: every net of its members.
                None => self.bus(&pick.name),
            },
            PickKind::Bus => self.bus(&pick.name),
            PickKind::Instance => Some(FocusTarget::Wiring(self.instance_of(&pick.name).to_owned())),
            PickKind::Board | PickKind::Affinity => None,
        }
    }

    /// The members of the interface port `port` as a target, if it has any on a net.
    fn bus(&self, port: &str) -> Option<FocusTarget> {
        let target = FocusTarget::Wiring(port.to_owned());
        (!self.nets_of(&target).is_empty()).then_some(target)
    }
    /// The instance a symbol stands for: its own path, or for one unit of a part (`u1.a`) the part's.
    fn instance_of<'p>(&self, path: &'p str) -> &'p str {
        let known = |p: &str| {
            self.table.blocks.iter().any(|b| b == p)
                || self
                    .table
                    .nets
                    .iter()
                    .any(|n| n.pins.iter().any(|pin| within(pin, p)))
        };
        match path.rsplit_once('.') {
            Some((parent, _)) if !known(path) && known(parent) => parent,
            _ => path,
        }
    }
}

/// What a focus lights in one view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lit {
    /// The nets, as indices into the view's net table.
    pub nets: BTreeSet<usize>,
    /// The items: the nets' wires, labels, copper and pins, and for a wiring the instance itself.
    pub picks: BTreeSet<PickId>,
}

/// What `target` lights in `snapshot`.
pub fn lit(snapshot: &SceneSnapshot, index: &NetIndex<'_>, target: &FocusTarget) -> Lit {
    let nets = index.nets_of(target);
    let picks = snapshot
        .picks
        .iter()
        .filter(|(_, pick)| {
            let own = match (target, pick.kind) {
                // A bus and its pins light with any net they carry.
                (_, PickKind::Bus | PickKind::Pin | PickKind::Port) if index.of_pick(pick).is_none() => {
                    let carried = index.nets_of(&FocusTarget::Wiring(pick.name.clone()));
                    carried.iter().any(|i| nets.contains(i))
                }
                (_, PickKind::Net | PickKind::Board | PickKind::Affinity) | (FocusTarget::Net(_), _) => false,
                (FocusTarget::Wiring(path), _) => within(&pick.name, path),
            };
            own || index.of_pick(pick).is_some_and(|i| nets.contains(&i))
        })
        .map(|(id, _)| *id)
        .collect();
    Lit { nets, picks }
}

/// What a pointer at `point` means for the focus. As [`view::pick_at`], but on the board the inside of a
/// part's courtyard is the part, also over a copper area: a part's drawing there is lines with nothing
/// between them. A copper area counts only with `areas`: one that fills the board lies under the pointer
/// nearly everywhere, and a hover over it means nothing.
pub fn pick_for_focus(
    snapshot: &SceneSnapshot,
    point: Point2,
    tolerance: Nm,
    shown: view::Shown<'_>,
    areas: bool,
) -> Option<Pick> {
    let pick = view::pick_at(snapshot, point, tolerance, shown);
    if snapshot.view != ViewKey::Board {
        return pick;
    }
    let area =
        |item: &Item| matches!(item.shape, Shape::Polygon(_)) && item.style.color.is_some_and(|c| c.a < 255);
    let on_wire = |pick: &Pick| {
        snapshot
            .layers
            .iter()
            .filter(|l| l.info.visible && !shown.hides(l))
            .flat_map(|l| l.groups.iter().flat_map(|g| g.items.iter()))
            .any(|item| {
                !area(item)
                    && item.pick.and_then(|id| snapshot.pick(id)) == Some(pick)
                    && view::hits(item, point, tolerance.0)
            })
    };
    match &pick {
        Some(p) if matches!(p.kind, PickKind::Pad | PickKind::Pin | PickKind::Instance) => return pick,
        Some(p) if p.kind == PickKind::Net && on_wire(p) => return pick,
        _ => {}
    }
    part_around(snapshot, point, shown)
        .cloned()
        .or(pick.filter(|p| areas || p.kind != PickKind::Net))
}

/// The part of the board whose courtyard is around `point`, whatever copper or open connection crosses it there; of several
/// the smallest.
pub fn part_around<'a>(
    snapshot: &'a SceneSnapshot,
    point: Point2,
    shown: view::Shown<'_>,
) -> Option<&'a Pick> {
    snapshot
        .layers
        .iter()
        .filter(|l| l.info.role == LayerRole::Courtyard && !shown.hides(l))
        .flat_map(|l| l.groups.iter().flat_map(|g| g.items.iter()))
        .filter_map(|item| match &item.shape {
            Shape::Polygon(polygon) if view::inside(&polygon.outer, point) => {
                Some((view::area2(&polygon.outer), snapshot.pick(item.pick?)?))
            }
            _ => None,
        })
        .min_by(|a, b| a.cmp(b))
        .map(|(_, pick)| pick)
}

#[cfg(test)]
mod tests;
