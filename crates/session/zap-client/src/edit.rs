//! Schematic editing from the canvas (docs 00, "by hand"): placing a new part, drawing a wire from pin to
//! pin, rotating, deleting, renaming, naming nets, labels and `nc` marks. Each gesture becomes one
//! transaction of operations (`zap_session::ops` writes the source and the schematic file); what the gesture has
//! collected so far (a wire being drawn) is a draft of this client, drawn into its scene until it is sent.

use std::collections::BTreeSet;

use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_protocol::op::{ObjectPath, Operation};
use zap_protocol::scene::{OpenSheet, Pick, PickKind, within};
use zap_protocol::{RequestId, SceneSnapshot, ViewKey};
use zap_scene::{Cap, Item, Layer, LayerId, LayerRole, Polyline, Scene, Shape};

use crate::focus::{FocusTarget, NetIndex};
use crate::{Client, Connection, ConnectionError, Tool};

/// What a net is typed with.
pub(crate) const NET: &str = "std::electrical::Net";

/// A square of a sheet (`zap_model::schematic` draws on 100 mil).
pub const GRID: i64 = 2_540_000;

/// A part waiting to be put down: the next click on the sheet places it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceDraft {
    /// The qualified component (`std::passive::Resistor`); `zap_session::ops` imports it.
    pub component: String,
    pub name: String,
    /// `(parameter, value text)`, as the instance's arguments.
    pub args: Vec<(String, String)>,
}

/// A wire being drawn from a pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireDraft {
    /// The sheet it is drawn on, which may be one drawn open on another.
    pub sheet: ViewKey,
    /// The pin it starts at (`r1.b`).
    pub from: String,
    /// Where it starts, on the grid.
    pub start: Point2,
    /// The corners clicked so far, on the grid.
    pub points: Vec<Point2>,
}

/// The name prefix of a new instance of `component` (`std::passive::Resistor` → `r`): the usual reference
/// letters, else the component's initial in lower case.
pub fn name_prefix(component: &str) -> String {
    let name = component.rsplit("::").next().unwrap_or(component);
    let known = [
        ("Resistor", "r"),
        ("Capacitor", "c"),
        ("PolarizedCapacitor", "c"),
        ("Inductor", "l"),
        ("Ferrite", "fb"),
        ("Diode", "d"),
        ("Zener", "d"),
        ("Tvs", "d"),
        ("Led", "d"),
        ("Crystal", "y"),
        ("PinHeader", "j"),
    ];
    if let Some((_, p)) = known.iter().find(|(n, _)| *n == name) {
        return (*p).to_owned();
    }
    name.chars()
        .next()
        .map(|c| c.to_lowercase().collect())
        .unwrap_or_else(|| "u".to_owned())
}

/// The corners of an axis-parallel route from `start` through `clicks` to `end`: each step goes
/// horizontally first, then vertically; repeated and straight-through points are dropped. These are the
/// `via` points of `wire(a, to: b, via: ..)` (the ends are the pins).
pub fn route(start: Point2, clicks: &[Point2], end: Point2) -> Vec<Point2> {
    let mut path = vec![start];
    for target in clicks.iter().chain(std::iter::once(&end)) {
        let Some(&last) = path.last() else { continue };
        let corner = Point2 {
            x: target.x,
            y: last.y,
        };
        path.push(corner);
        path.push(*target);
    }
    path.dedup();
    // Drop points that lie on the straight line between their neighbours.
    let mut out: Vec<Point2> = Vec::new();
    for p in path {
        while out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            let straight = (a.x == b.x && b.x == p.x) || (a.y == b.y && b.y == p.y);
            if straight {
                out.pop();
            } else {
                break;
            }
        }
        out.push(p);
    }
    // Without the ends: the pins.
    if out.len() <= 2 {
        return Vec::new();
    }
    out[1..out.len() - 1].to_vec()
}

/// Whether a net name is a declared name (`vout`) rather than one derived from a pin (`r1.b`).
fn declared(net: &str) -> bool {
    !net.contains(['.', '['])
}

/// The corner and end points of the items picked as `name` (of `kinds`).
pub(crate) fn points_of(snapshot: &SceneSnapshot, kinds: &[PickKind], name: &str) -> Vec<Point2> {
    let mut out = Vec::new();
    for layer in &snapshot.layers {
        for group in &layer.groups {
            for item in group.items.iter() {
                let hit = item
                    .pick
                    .and_then(|id| snapshot.pick(id))
                    .is_some_and(|p| kinds.contains(&p.kind) && p.name == name);
                if !hit {
                    continue;
                }
                match &item.shape {
                    Shape::Polyline(l) => out.extend(l.points.iter().copied()),
                    Shape::Polygon(p) => out.extend(p.outer.iter().copied()),
                    Shape::Circle(c) => out.push(c.center),
                    Shape::Arc(a) => out.push(a.center),
                    Shape::Text(_) => {}
                }
            }
        }
    }
    out
}

fn dist2(a: Point2, b: Point2) -> i128 {
    let (dx, dy) = (i128::from(a.x.0 - b.x.0), i128::from(a.y.0 - b.y.0));
    dx * dx + dy * dy
}

fn mean(points: &[Point2]) -> Point2 {
    let n = points.len().max(1) as i64;
    Point2 {
        x: Nm(points.iter().map(|p| p.x.0).sum::<i64>() / n),
        y: Nm(points.iter().map(|p| p.y.0).sum::<i64>() / n),
    }
}

/// Where a wire attaches to the pin (or port) `pin`: of the points of its drawing, the one farthest from
/// the middle of its symbol (the outer end of the lead).
pub fn pin_anchor(snapshot: &SceneSnapshot, pin: &Pick) -> Option<Point2> {
    let points = points_of(snapshot, &[pin.kind], &pin.name);
    // The tab a port stands on is no body of its own; the block of that name may be drawn open around it.
    let body = match pin.kind {
        PickKind::Port => Vec::new(),
        _ => {
            let owner = pin.name.rsplit_once('.').map_or(pin.name.as_str(), |(o, _)| o);
            points_of(snapshot, &[PickKind::Instance, PickKind::Port], owner)
        }
    };
    let middle = if body.is_empty() {
        mean(&points)
    } else {
        mean(&body)
    };
    // A lead starts at its outer end; without a body to tell its ends apart, the first one counts.
    points.into_iter().rev().max_by_key(|p| dist2(*p, middle))
}

/// The pin (or port) whose anchor lies nearest to `at`, within `within`.
pub fn nearest_pin(snapshot: &SceneSnapshot, at: Point2, within: Nm) -> Option<&Pick> {
    let limit = i128::from(within.0) * i128::from(within.0);
    snapshot
        .picks
        .iter()
        .filter(|(_, p)| matches!(p.kind, PickKind::Pin | PickKind::Port))
        .filter_map(|(_, p)| Some((p, dist2(pin_anchor(snapshot, p)?, at))))
        .filter(|(_, d)| *d <= limit)
        .min_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.name.cmp(&b.0.name)))
        .map(|(pin, _)| pin)
}

/// The sheets of `snapshot` that a wire can reach `pick` at `at` on, the one it is drawn on first. A port of an open
/// block stands on the sheet around the block and on the one inside.
fn sheets_of<'a>(snapshot: &'a SceneSnapshot, pick: Option<&Pick>, at: Point2) -> Vec<Option<&'a OpenSheet>> {
    let here = || vec![snapshot.sheet_at(at)];
    match pick {
        Some(pin) if pin.kind == PickKind::Pin => {
            let owners = snapshot.objects.iter().filter(|o| within(&pin.name, &o.path));
            let Some(owner) = owners.max_by_key(|o| o.path.len()) else {
                return here();
            };
            let inside = snapshot.header.open.iter().find(|s| s.sheet == owner.path);
            let mut out = vec![snapshot.sheet_of(&owner.path)];
            out.extend(inside.map(Some));
            out
        }
        Some(port) if port.kind == PickKind::Port => match snapshot.sheet_of(&port.name) {
            Some(inside) => vec![Some(inside), snapshot.sheet_of(&inside.sheet)],
            None => vec![None],
        },
        _ => here(),
    }
}

/// The key of `sheet`, drawn open in `view`; without one that of `view`.
fn key_of(view: &ViewKey, sheet: Option<&OpenSheet>) -> ViewKey {
    sheet.map_or_else(
        || view.clone(),
        |open| ViewKey::Schematic {
            sheet: open.sheet.clone(),
        },
    )
}

/// Where the edits made on one schematic sheet go: the component whose body the sheet shows (the root's,
/// or a block's for the sheet of an instance of it) and how the sheet's design paths read in that body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetScope {
    /// `Main` on the root sheet, the block's component (`LedBar`) on a block's sheet.
    pub component: String,
    /// What the sheet's design paths start with: `bar.` on the sheet of `bar`, nothing on the root's.
    pub prefix: String,
    /// The file that declares the component, as the replica names it (where its `use`s go).
    pub file: Option<String>,
}

impl SheetScope {
    /// The design path `name` of the sheet as written in the component's body (`bar.r1.a` → `r1.a`);
    /// `None` for a name from outside the block (the net of an enclosing sheet a port is connected to).
    pub fn local<'a>(&self, name: &'a str) -> Option<&'a str> {
        name.strip_prefix(self.prefix.as_str()).filter(|n| !n.is_empty())
    }

    /// The operation path of `local` (`r1` → `LedBar.r1`).
    pub fn path(&self, local: &str) -> ObjectPath {
        let mut segments = vec![self.component.clone()];
        segments.extend(ObjectPath::parse(local).segments);
        ObjectPath::new(segments)
    }

    /// The design path on the sheet of `local` (`r1` → `bar.r1`).
    pub fn design(&self, local: &str) -> String {
        format!("{}{local}", self.prefix)
    }
}

/// Whether the source `text` imports `path` (`std::passive::Resistor`, `std::units::*`): written as is, through a
/// glob of its module (`std::passive::*`) or in a list (`use std::passive::{ Resistor, Capacitor }`).
pub fn imported(text: &str, path: &str) -> bool {
    let Some((module, name)) = path.rsplit_once("::") else {
        return false;
    };
    text.split("use ").skip(1).any(|rest| {
        // One `use`: to the end of its line, or of its `{ .. }` list when that opens on the line.
        let line_end = rest.find('\n').unwrap_or(rest.len());
        let end = match rest.get(..line_end).and_then(|l| l.find('{')) {
            Some(_) => rest.find('}').map_or(rest.len(), |i| i + 1),
            None => line_end,
        };
        let tree: String = rest
            .get(..end)
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let tree = tree.split("//").next().unwrap_or("");
        let Some(after) = tree.strip_prefix(module).and_then(|t| t.strip_prefix("::")) else {
            return false;
        };
        if after == "*" {
            return true;
        }
        if let Some(list) = after.strip_prefix('{').and_then(|l| l.strip_suffix('}')) {
            return list.split(',').any(|n| n == name);
        }
        after == name
    })
}
impl<C: Connection> Client<C> {
    /// Switches the tool; drafts of other tools are dropped.
    pub fn set_tool(&mut self, tool: Tool) {
        let is_other = std::mem::replace(&mut self.view.tool, tool) != tool;
        if tool != Tool::Wire {
            self.wire = None;
        }
        if tool != Tool::Place {
            self.placing = None;
        }
        if tool != Tool::Measure {
            self.view.measuring.put_down();
        }
        self.cancel_track();
        if is_other || !matches!(tool, Tool::Near | Tool::Zone) {
            self.cancel_layout();
        }
    }

    /// Escape: puts back what is being dragged, else drops what is being drawn, else goes back to selecting.
    pub fn cancel(&mut self) {
        let has_measured = self.view.tool == Tool::Measure && self.view.measuring.cancel();
        if !has_measured
            && self.drag.take().is_none()
            && self.wire.take().is_none()
            && !self.route_step_back().unwrap_or(false)
            && !self.cancel_layout()
        {
            self.set_tool(Tool::Select);
        }
    }

    /// Where the pointer is on the sheet `view` (for drawing the draft to it).
    pub fn set_cursor(&mut self, view: &ViewKey, at: Option<Point2>) {
        self.cursor = at.map(|p| self.snap(view, p));
    }

    pub fn placing(&self) -> Option<&PlaceDraft> {
        self.placing.as_ref()
    }

    pub fn wire_draft(&self) -> Option<&WireDraft> {
        self.wire.as_ref()
    }

    /// The first name `prefix1`, `prefix2`, .. that no instance of any sheet the replica holds has in its own
    /// component (so it is free on the root sheet and on every block sheet alike).
    pub fn next_name(&self, prefix: &str) -> String {
        let taken = |name: &str| {
            self.replica.scenes.values().any(|s| {
                let sheet = match &s.view {
                    ViewKey::Schematic { sheet } => sheet.as_str(),
                    _ => "",
                };
                let sheets = s.header.open.iter().map(|open| open.sheet.as_str());
                let mut sheets = sheets.chain([sheet]).map(|sheet| match sheet {
                    "" => name.to_owned(),
                    sheet => format!("{sheet}.{name}"),
                });
                sheets.any(|path| {
                    let mut picks = s.picks.iter().map(|(_, p)| p);
                    picks.any(|p| p.kind == PickKind::Instance && p.name == path)
                })
            })
        };
        (1..)
            .map(|n| format!("{prefix}{n}"))
            .find(|n| !taken(n))
            .unwrap_or_else(|| format!("{prefix}1"))
    }

    /// Where edits on the schematic sheet `view` go, shown by itself or open on another one; `None` for the board, and
    /// for a block's sheet the server has not said the component of (not shown yet, or a component outside the project).
    pub fn sheet_scope(&self, view: &ViewKey) -> Option<SheetScope> {
        let ViewKey::Schematic { sheet } = view else {
            return None;
        };
        if sheet.is_empty() {
            return Some(SheetScope {
                component: self.root(),
                prefix: String::new(),
                file: self.info.as_ref().map(|i| i.root.clone()),
            });
        }
        let own = self.replica.scenes.get(view).map(|s| &s.header.block);
        let open = || {
            self.scene_with(view)?
                .header
                .open
                .iter()
                .find(|s| s.sheet == *sheet)
        };
        let block = own.or_else(|| Some(&open()?.block))?.as_ref()?;
        Some(SheetScope {
            component: block.component.clone(),
            prefix: format!("{sheet}."),
            file: Some(block.file.clone()),
        })
    }

    /// The scene that draws the sheet `view`: its own, or one it is open on.
    fn scene_with(&self, view: &ViewKey) -> Option<&SceneSnapshot> {
        let ViewKey::Schematic { sheet } = view else {
            return self.replica.scenes.get(view);
        };
        let has = |s: &&SceneSnapshot| s.header.open.iter().any(|open| open.sheet == *sheet);
        let scenes = &self.replica.scenes;
        scenes.get(view).or_else(|| scenes.values().find(has))
    }

    /// The sheet that `view` draws at `at`: the innermost open block there, else its own.
    pub fn sheet_at(&self, view: &ViewKey, at: Point2) -> ViewKey {
        let scene = self.replica.scenes.get(view);
        key_of(view, scene.and_then(|scene| scene.sheet_at(at)))
    }

    /// The sheet of `view` that has the instance `path` on it: that of an open block, else its own.
    pub fn sheet_of(&self, view: &ViewKey, path: &str) -> ViewKey {
        let scene = self.replica.scenes.get(view);
        key_of(view, scene.and_then(|scene| scene.sheet_of(path)))
    }

    /// Draws the block `path` of the sheet `view` with its own sheet inside, or closed again; without `on` the other of
    /// what it is now. One `expand` in the schematic of the component that has the block, written or removed.
    pub fn expand(
        &mut self,
        view: &ViewKey,
        path: &str,
        on: Option<bool>,
    ) -> Result<Option<RequestId>, ConnectionError> {
        let Some(scene) = self.scene_with(view) else {
            return Ok(None);
        };
        let Some(block) = scene.objects.iter().find(|o| o.path == path) else {
            return Ok(None);
        };
        let on = on.unwrap_or(!block.open);
        if on == block.open || !scene.nets.blocks.iter().any(|b| b == path) {
            return Ok(None);
        }
        let Some(scope) = self.sheet_scope(&key_of(&scene.view, scene.sheet_of(path))) else {
            return Ok(None);
        };
        let Some(local) = scope.local(path) else {
            return Ok(None);
        };
        let in_component = Some(scope.component.clone());
        let op = if on {
            Operation::SetFact {
                in_component,
                facet: Some("schematic".to_owned()),
                statement: format!("expand({local})"),
            }
        } else {
            Operation::RemoveFact {
                in_component,
                fact: format!("schematic::expand@{local}"),
            }
        };
        self.apply(vec![op]).map(Some)
    }
    /// Adds the parts of the view that stand between the corners `a` and `b` to the selection.
    pub fn select_between(&mut self, view: &ViewKey, a: Point2, b: Point2) {
        let Some(scene) = self.replica.scenes.get(view) else {
            return;
        };
        let xs = a.x.min(b.x)..=a.x.max(b.x);
        let ys = a.y.min(b.y)..=a.y.max(b.y);
        let inside = scene
            .objects
            .iter()
            .filter(|o| xs.contains(&o.at.x) && ys.contains(&o.at.y));
        let paths: Vec<String> = inside.map(|o| o.path.clone()).collect();
        self.view.selection.extend(paths);
    }

    /// Begins with the next wire: what is drawn of one is dropped.
    pub fn new_wire(&mut self) {
        self.set_tool(Tool::Select);
        self.set_tool(Tool::Wire);
    }
    /// Takes `draft` into the hand: the next [`Client::place_at`] puts it down.
    pub fn begin_place(&mut self, draft: PlaceDraft) {
        self.wire = None;
        self.placing = Some(draft);
        self.view.tool = Tool::Place;
    }

    /// Puts the part in hand down at `at` (on the grid) on the sheet `view` or on the one open there: the instance in the body of the
    /// sheet's component (the root's, or the block's on a block's sheet) and its place in that component's
    /// schematic, one transaction. Back to selecting afterwards.
    pub fn place_at(&mut self, view: &ViewKey, at: Point2) -> Result<Option<RequestId>, ConnectionError> {
        let Some(scope) = self.sheet_scope(&self.sheet_at(view, at)) else {
            return Ok(None);
        };
        let Some(draft) = self.placing.take() else {
            return Ok(None);
        };
        self.view.tool = Tool::Select;
        let on = self.replica.scenes.get(view);
        let snapped = self.snap(view, at);
        let at = on.map_or(snapped, |scene| scene.home(scene.sheet_at(at), snapped));
        let mut ops = Vec::new();
        // Quantity arguments (`1kΩ`) need std's units in scope.
        if !draft.args.is_empty() && !self.imports(&scope, "std::units", "*") {
            ops.push(self.import(&scope, "std::units::*"));
        }
        let has_package = draft.args.iter().any(|(name, _)| name == "package");
        if has_package && !self.imports(&scope, "std::package", "*") {
            ops.push(self.import(&scope, "std::package::*"));
        }
        ops.extend([
            Operation::AddInstance {
                component: draft.component,
                name: draft.name.clone(),
                args: draft.args,
                in_component: Some(scope.component.clone()),
            },
            Operation::SetSymbolPlacement {
                instance: scope.path(&draft.name),
                x_nm: at.x.0,
                y_nm: at.y.0,
                rot_udeg: None,
                mirror: false,
            },
        ]);
        let id = self.apply(ops)?;
        self.view.select(Some(scope.design(&draft.name)));
        Ok(Some(id))
    }

    /// `use <path>` for the file of the sheet's component.
    fn import(&self, scope: &SheetScope, path: &str) -> Operation {
        Operation::AddImport {
            path: path.to_owned(),
            in_component: (scope.component != self.root()).then(|| scope.component.clone()),
        }
    }

    /// A click with the wire tool on `pick` at `at` on the sheet `view`: a pin starts a wire; with a wire
    /// started, another pin ends it (`connect a, b`, and `wire(a, to: b, via: ..)` when corners were clicked), a net ends
    /// it on that net (`a ~ net`), and empty sheet adds a corner. The statements go into the sheet's
    /// component; an end outside it (the net of an enclosing sheet) is not taken.
    pub fn wire_click(
        &mut self,
        view: &ViewKey,
        pick: Option<&Pick>,
        at: Point2,
    ) -> Result<Option<RequestId>, ConnectionError> {
        // A click near a pin's end means the pin, whatever lies on top there (its symbol's body).
        let sheet = self.replica.scenes.get(view);
        // A wire ends on a net where a net was clicked (its line, a label or rail symbol): it is written as the
        // sheet names the net (`rail.gnd` through the block's port), not as the pin that happens to be close.
        let on_net = self.wire.is_some() && pick.is_some_and(|p| p.kind == PickKind::Net);
        let pin_pick = pick
            .filter(|p| matches!(p.kind, PickKind::Pin | PickKind::Port))
            .cloned()
            .or_else(|| {
                if on_net {
                    return None;
                }
                sheet.and_then(|s| nearest_pin(s, at, Nm(GRID))).cloned()
            });
        let pick = pin_pick.as_ref().or(pick);
        let anchor = pin_pick
            .as_ref()
            .and_then(|p| sheet.and_then(|s| pin_anchor(s, p)));
        let at = anchor.unwrap_or_else(|| self.snap(view, at));
        let sheets = sheet.map_or_else(|| vec![None], |s| sheets_of(s, pick, at));
        let sheets: Vec<ViewKey> = sheets.into_iter().map(|s| key_of(view, s)).collect();
        let Some(draft) = self.wire.take() else {
            let on = sheets.first().and_then(|key| Some((key, self.sheet_scope(key)?)));
            let on = on.zip(pin_pick.as_ref());
            if let Some(((key, _), pin)) = on.filter(|((_, on), p)| on.local(&p.name).is_some()) {
                self.wire = Some(WireDraft {
                    sheet: key.clone(),
                    from: pin.name.clone(),
                    start: at,
                    points: Vec::new(),
                });
            }
            return Ok(None);
        };
        let Some(scope) = self.sheet_scope(&draft.sheet) else {
            return Ok(None);
        };
        let component = Some(scope.component.clone());
        let Some(from) = scope.local(&draft.from).map(str::to_owned) else {
            return Ok(None);
        };
        // What stands on another sheet of the view is no end of this wire.
        let is_end = pick.is_some_and(|p| matches!(p.kind, PickKind::Pin | PickKind::Port | PickKind::Net));
        if is_end && !sheets.contains(&draft.sheet) {
            self.wire = Some(draft);
            return Ok(None);
        }
        let ops = match pick {
            Some(p) if matches!(p.kind, PickKind::Pin | PickKind::Port) && p.name != draft.from => {
                let Some(to) = scope.local(&p.name) else {
                    self.wire = Some(draft);
                    return Ok(None);
                };
                // Ends that are connected already are only drawn: a bus or a wire the arrangement made.
                let joined = self.joined(view, &draft.from, &p.name);
                let mut ops = Vec::new();
                if !(joined && !draft.points.is_empty()) {
                    ops.push(Operation::Connect {
                        a: from.clone(),
                        b: to.to_owned(),
                        in_component: component.clone(),
                    });
                }
                let via = route(draft.start, &draft.points, at);
                if !draft.points.is_empty() && !via.is_empty() {
                    ops.push(Operation::SetWire {
                        in_component: component,
                        a: from,
                        b: to.to_owned(),
                        via_nm: self.home(view, &draft.sheet, &via),
                    });
                }
                ops
            }
            Some(p) if p.kind == PickKind::Net => {
                let Some(net) = scope.local(&p.name) else {
                    self.wire = Some(draft);
                    return Ok(None);
                };
                vec![Operation::Connect {
                    a: from,
                    b: net.to_owned(),
                    in_component: component,
                }]
            }
            _ => {
                let mut draft = draft;
                draft.points.push(at);
                self.wire = Some(draft);
                return Ok(None);
            }
        };
        self.apply(ops).map(Some)
    }

    /// The points of `sheet` that `view` draws at `points`, in nanometres.
    fn home(&self, view: &ViewKey, sheet: &ViewKey, points: &[Point2]) -> Vec<(i64, i64)> {
        let scene = self.replica.scenes.get(view);
        let open = scene.and_then(|scene| {
            let mut open = scene.header.open.iter();
            open.find(|s| key_of(view, Some(s)) == *sheet)
        });
        let home = |at: &Point2| scene.map_or(*at, |scene| scene.home(open, *at));
        let mut out: Vec<(i64, i64)> = points.iter().map(home).map(|p| (p.x.0, p.y.0)).collect();
        out.dedup();
        out
    }
    /// Whether the pins `a` and `b` of the sheet `view` are connected: on one net, or as interface ports with every
    /// member of `a` that `b` has on one net.
    fn joined(&self, view: &ViewKey, a: &str, b: &str) -> bool {
        let Some(scene) = self.replica.scenes.get(view) else {
            return false;
        };
        let index = NetIndex::new(&scene.nets);
        if let (Some(a), Some(b)) = (index.at(a), index.at(b)) {
            return a == b;
        }
        let members = |port: &str| index.nets_of(&FocusTarget::Wiring(port.to_owned()));
        let (a, b) = (members(a), members(b));
        !a.is_empty() && !b.is_empty() && (a.is_subset(&b) || b.is_subset(&a))
    }
    /// Turns the selected symbols of `view` a quarter counterclockwise, in place.
    pub fn rotate_selection(&mut self, view: &ViewKey) -> Result<Option<RequestId>, ConnectionError> {
        let Some(scene) = self.replica.scenes.get(view) else {
            return Ok(None);
        };
        let ops: Vec<Operation> = scene
            .objects
            .iter()
            .filter(|o| self.view.selection.contains(&o.path) && !o.locked)
            .map(|o| self.move_op(view, o, o.at, o.rotation.0.saturating_add(90_000_000)))
            .collect();
        if ops.is_empty() {
            return Ok(None);
        }
        self.apply(ops).map(Some)
    }

    /// Mirrors the selected symbols of the schematic `view` left to right where they stand (the `mirror` pose
    /// word; a mirrored one goes back).
    pub fn mirror_selection(&mut self, view: &ViewKey) -> Result<Option<RequestId>, ConnectionError> {
        if !matches!(view, ViewKey::Schematic { .. }) {
            return Ok(None);
        }
        let Some(scene) = self.replica.scenes.get(view) else {
            return Ok(None);
        };
        let ops: Vec<Operation> = scene
            .objects
            .iter()
            .filter(|o| self.view.selection.contains(&o.path) && !o.locked)
            .map(|o| {
                let flipped = zap_protocol::scene::PlacedObject {
                    mirror: !o.mirror,
                    ..o.clone()
                };
                self.move_op(view, &flipped, o.at, o.rotation.0)
            })
            .collect();
        if ops.is_empty() {
            return Ok(None);
        }
        self.apply(ops).map(Some)
    }

    /// Removes the selected instances of the sheet `view` with their connections and schematic statements
    /// (on a block's sheet from the block, for every instance of it).
    pub fn delete_selection(&mut self, view: &ViewKey) -> Result<Option<RequestId>, ConnectionError> {
        {
            let removed = |path: &String| {
                let scope = self.sheet_scope(&self.sheet_of(view, path))?;
                let local = scope.local(path).filter(|local| !local.contains('.'))?;
                Some(Operation::RemoveInstance {
                    instance: scope.path(local),
                })
            };
            let ops: Vec<Operation> = self.view.selection.iter().filter_map(removed).collect();
            if ops.is_empty() {
                return Ok(None);
            }
            self.view.selection.clear();
            self.apply(ops).map(Some)
        }
    }

    /// Renames the instance, port or declared net `path` of the sheet `view`'s component everywhere.
    pub fn rename(
        &mut self,
        view: &ViewKey,
        path: &str,
        new_name: &str,
    ) -> Result<Option<RequestId>, ConnectionError> {
        let Some(scope) = self.sheet_scope(view) else {
            return Ok(None);
        };
        let Some(local) = scope.local(path) else {
            return Ok(None);
        };
        let id = self.apply(vec![Operation::RenameDeclaration {
            path: scope.path(local),
            new_name: new_name.to_owned(),
        }])?;
        if self.view.selection.remove(path) {
            self.view.selection.insert(scope.design(new_name));
        }
        Ok(Some(id))
    }

    /// Names the net `net` of the sheet `view`: a declared net is renamed; a net known by a pin (`r1.b`) gets
    /// a declared `net <name>: Net` in the sheet's component connected to that pin (importing `Net` when the
    /// component's file does not). It never joins: a name another net has ([`Client::joins`]) changes nothing.
    pub fn name_net(
        &mut self,
        view: &ViewKey,
        net: &str,
        name: &str,
    ) -> Result<Option<RequestId>, ConnectionError> {
        if self.joins(view, net, name).is_some() {
            self.layout.message = Some(crate::layout::Notice::NameTaken(name.to_owned()));
            return Ok(None);
        }
        let Some(scope) = self.sheet_scope(view) else {
            return Ok(None);
        };
        let Some(local) = scope.local(net).map(str::to_owned) else {
            return Ok(None);
        };
        if declared(&local) {
            return self.rename(view, net, name);
        }
        let component = Some(scope.component.clone());
        let mut ops = Vec::new();
        let net = NET;
        if !self.imports(&scope, net.trim_end_matches("::Net"), "Net") {
            ops.push(self.import(&scope, net));
        }
        ops.extend([
            Operation::AddPort {
                name: name.to_owned(),
                type_text: "Net".to_owned(),
                net: true,
                in_component: component.clone(),
            },
            Operation::Connect {
                a: name.to_owned(),
                b: local,
                in_component: component,
            },
        ]);
        self.apply(ops).map(Some)
    }

    /// The net other than `net` that `name` already stands for in the sheet's component, by its name in the design:
    /// typing `name` on a label of `net` would join the two, which only [`Client::join_nets`] does. `None` when the
    /// name is free, so that [`Client::name_net`] names or renames.
    pub fn joins(&self, view: &ViewKey, net: &str, name: &str) -> Option<String> {
        let scope = self.sheet_scope(view)?;
        let nets = NetIndex::new(&self.scene_with(view)?.nets);
        let other = nets.at(&scope.design(name))?;
        (nets.at(net) != Some(other)).then(|| nets.name(other).to_owned())
    }

    /// Joins the net `net` of the sheet `view` with the one called `name` there: writes a connection of the two into
    /// the sheet's component. Nothing when `name` names no other net.
    pub fn join_nets(
        &mut self,
        view: &ViewKey,
        net: &str,
        name: &str,
    ) -> Result<Option<RequestId>, ConnectionError> {
        let Some(scope) = self.sheet_scope(view) else {
            return Ok(None);
        };
        let (Some(local), Some(_)) = (scope.local(net), self.joins(view, net, name)) else {
            return Ok(None);
        };
        self.apply(vec![Operation::Connect {
            a: local.to_owned(),
            b: name.to_owned(),
            in_component: Some(scope.component.clone()),
        }])
        .map(Some)
    }
    /// Whether the file of the sheet's component (as the replica holds it) imports `name` (or everything,
    /// `*`) of `module`.
    fn imports(&self, scope: &SheetScope, module: &str, name: &str) -> bool {
        let text = scope.file.as_deref().and_then(|f| self.replica.text(f));
        text.is_some_and(|text| imported(text, &format!("{module}::{name}")))
    }

    /// Marks the pin `pin` of the sheet `view` as intentionally unconnected (`pin ~ nc`).
    pub fn mark_nc(&mut self, view: &ViewKey, pin: &str) -> Result<Option<RequestId>, ConnectionError> {
        let pick = Pick {
            kind: PickKind::Pin,
            name: pin.to_owned(),
        };
        let scene = self.replica.scenes.get(view);
        let on = scene.and_then(|scene| *sheets_of(scene, Some(&pick), Point2::ORIGIN).first()?);
        let Some(scope) = self.sheet_scope(&key_of(view, on)) else {
            return Ok(None);
        };
        let Some(local) = scope.local(pin) else {
            return Ok(None);
        };
        self.apply(vec![Operation::Connect {
            a: local.to_owned(),
            b: "nc".to_owned(),
            in_component: Some(scope.component.clone()),
        }])
        .map(Some)
    }

    /// Chooses how the label of `target` (a net, port or pin of the sheet `view`) is drawn
    /// (`name`, `input`, `output`, `bidir`, `power`, `ground`), in the schematic of the sheet's component.
    pub fn label(
        &mut self,
        view: &ViewKey,
        target: &str,
        style: &str,
    ) -> Result<Option<RequestId>, ConnectionError> {
        let Some(scope) = self.sheet_scope(view) else {
            return Ok(None);
        };
        let Some(local) = scope.local(target) else {
            return Ok(None);
        };
        self.apply(vec![Operation::SetLabel {
            in_component: Some(scope.component.clone()),
            target: local.to_owned(),
            style: style.to_owned(),
        }])
        .map(Some)
    }

    /// Sets the argument `param` of the instance `path` (a design path, `bar.r[2]`) in the component that
    /// declares it: the root's, or a block's when a sheet of that block is known (`LedBar.r[2]`).
    pub fn set_argument(
        &mut self,
        path: &str,
        param: &str,
        value: &str,
    ) -> Result<RequestId, ConnectionError> {
        let instance = self.operation_path(path);
        self.apply(vec![Operation::SetArgument {
            instance,
            param: param.to_owned(),
            value_text: value.trim().to_owned(),
        }])
    }

    /// The operation path of the design path `path`: relative to the component of the deepest sheet the
    /// replica knows that holds it (`bar.r[2]` → `LedBar.r[2]` once `bar`'s sheet was shown), else to the root.
    pub fn operation_path(&self, path: &str) -> ObjectPath {
        let scenes = self.replica.scenes.iter();
        let views: BTreeSet<ViewKey> = scenes
            .flat_map(|(view, scene)| {
                let open = scene.header.open.iter().map(|open| key_of(view, Some(open)));
                open.chain([view.clone()])
            })
            .filter(|v| matches!(v, ViewKey::Schematic { sheet } if !sheet.is_empty()))
            .collect();
        views
            .iter()
            .filter_map(|v| self.sheet_scope(v))
            .filter(|s| {
                s.local(path)
                    .is_some_and(|l| !ObjectPath::parse(l).segments.is_empty())
            })
            .max_by_key(|s| s.prefix.len())
            .and_then(|s| s.local(path).map(|l| s.path(l)))
            .unwrap_or_else(|| self.root_path(path))
    }

    /// Draws the wire being drawn (to the pointer) into `scene`.
    pub(crate) fn draw_drafts(&self, view: &ViewKey, scene: &mut Scene) {
        if !matches!(view, ViewKey::Schematic { .. }) {
            return;
        }
        let Some(draft) = &self.wire else { return };
        let end = self
            .cursor
            .or_else(|| draft.points.last().copied())
            .unwrap_or(draft.start);
        let mut points = vec![draft.start];
        points.extend(route(draft.start, &draft.points, end));
        points.push(end);
        points.dedup();
        let id = LayerId(
            scene
                .layers
                .keys()
                .map(|id| id.0)
                .max()
                .unwrap_or(0)
                .saturating_add(1),
        );
        let z = scene
            .layers
            .values()
            .map(|l| l.z)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let mut layer = Layer::new(
            "wire draft",
            LayerRole::Drawing,
            Rgba {
                r: 0x2f,
                g: 0x80,
                b: 0xed,
                a: 255,
            },
            z,
        );
        layer.items.push(Item::new(Polyline {
            points,
            width: Nm(GRID / 10),
            cap: Cap::Round,
            closed: false,
        }));
        scene.layers.insert(id, layer);
    }
}

#[cfg(test)]
mod tests;
