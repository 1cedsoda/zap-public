//! Board editing from the canvas (`docs/07-layout.typ`): moving, turning, flipping and locking parts,
//! aligning and spacing them as constraints, `near` placement, the routing tools ([`routing`]), dragging and deleting
//! track nodes, zones and the outline, `route <net> auto`. Each gesture is one transaction of operations; what a gesture has
//! collected so far is a draft drawn into this client's board scene. What the tools show about the layout
//! (statements, tracks and their nodes) comes from [`Query::Layout`], asked again whenever the board
//! changes.

use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_protocol::op::{Area, Axis, LayoutStatement, Operation, Side};
use zap_protocol::query::{LayoutInfo, QueryResult};
use zap_protocol::scene::{Pick, PickKind, PlacedObject};
use zap_protocol::{Query, RequestId, Revision, SceneSnapshot, ViewKey};
use zap_scene::{Cap, HAlign, Item, Layer, LayerId, LayerRole, Polyline, Scene, Shape, Text, VAlign};

use crate::{Client, Connection, ConnectionError};

pub mod overlay;
pub mod routing;
pub mod walk;

/// A copper layer, from the top down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CopperSide {
    #[default]
    Top,
    /// By its position among the copper layers, 1 for the first below the top.
    Inner(u8),
    Bottom,
}

impl CopperSide {
    /// As the source names it.
    pub fn name(self) -> String {
        match self {
            CopperSide::Top => "top".to_owned(),
            CopperSide::Inner(n) => format!("inner({n})"),
            CopperSide::Bottom => "bottom".to_owned(),
        }
    }

    pub fn parse(name: &str) -> Option<CopperSide> {
        match name.trim() {
            "top" => Some(CopperSide::Top),
            "bottom" => Some(CopperSide::Bottom),
            inner => {
                let number = inner.strip_prefix("inner(")?.strip_suffix(')')?;
                number.trim().parse().ok().map(CopperSide::Inner)
            }
        }
    }

    /// The side of the board; `None` for an inner layer.
    fn side(self) -> Option<Side> {
        match self {
            CopperSide::Top => Some(Side::Top),
            CopperSide::Inner(_) => None,
            CopperSide::Bottom => Some(Side::Bottom),
        }
    }
}
/// A rectangle or polygon zone being drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZoneDraft {
    /// Polygon corners clicked so far, or the two corners of a dragged rectangle.
    pub points: Vec<Point2>,
    /// Dragged as a rectangle.
    pub rect: bool,
}

impl ZoneDraft {
    /// The area it has, the next corner of a polygon at `to`; `None` while it has none.
    fn area(&self, to: Option<Point2>) -> Option<Area> {
        if self.rect {
            let (a, b) = (self.points.first()?, self.points.get(1)?);
            let (w, h) = ((a.x.0 - b.x.0).abs(), (a.y.0 - b.y.0).abs());
            return (w > 0 && h > 0).then(|| Area::Rect {
                width_nm: w,
                height_nm: h,
                x_nm: a.x.0.min(b.x.0) + w / 2,
                y_nm: a.y.0.min(b.y.0) + h / 2,
            });
        }
        let mut points: Vec<(i64, i64)> = self.points.iter().map(|p| (p.x.0, p.y.0)).collect();
        points.extend(to.map(|p| (p.x.0, p.y.0)));
        points.dedup();
        (points.len() >= 3).then_some(Area::Polygon(points))
    }
}

/// A track node being dragged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeDrag {
    pub track: String,
    pub node: String,
    pub at: Point2,
    /// The nodes before and after it, where known.
    pub neighbours: Vec<Point2>,
}

/// The name of the layer with the marks of the layout statements.
pub(crate) const CONSTRAINTS_LAYER: &str = "layout constraints";
/// The name of the layer with the drafts of the layout tools.
const DRAFTS_LAYER: &str = "layout tools";

/// What a layout gesture has to say. A type and not a text: the editor says it in its language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The router found no way, and why.
    NoRoute(String),
    /// Aligning takes two parts or more.
    SelectToAlign,
    /// So does a row or a column, and they stand apart along it.
    SelectApart,
    /// The `near` tool has its part and waits for the pad it belongs next to.
    NearPad(String),
    NearStart,
    /// The name is another net's here: naming never joins.
    NameTaken(String),
    TrackStart,
    /// A bundle starts on two pads or more, of different nets.
    BundleStart,
    /// A bundle stays on its layer.
    BundleLayer,
    /// The tool acts on copper of a track.
    TrackPick,
    /// No via leads there from where the line is.
    NoVia(CopperSide),
    /// The drag ended without a change.
    NothingToWrite,
    /// No swap of pins or gates of the part makes its connections shorter.
    NoSwap,
    /// Zones are drawn on the outer layers.
    ZoneInside,
}

/// In English, for those without a window.
impl std::fmt::Display for Notice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Notice::NoRoute(why) => write!(f, "no route: {why}"),
            Notice::SelectToAlign => f.write_str("aligning takes two parts or more"),
            Notice::SelectApart => {
                f.write_str("a row or column takes two parts or more, apart along the axis")
            }
            Notice::NearPad(part) => write!(f, "near: now the pad `{part}` belongs next to"),
            Notice::NearStart => f.write_str("near: a part, then a pad of another part"),
            Notice::TrackStart => f.write_str("track: a pad or copper to start"),
            Notice::BundleStart => f.write_str("several tracks: two pads or more of different nets to start"),
            Notice::NoSwap => f.write_str("nothing to swap: no exchange of the pins or gates that `swappable(..)` names makes the connections shorter"),
            Notice::BundleLayer => f.write_str("several tracks change their layer one by one"),
            Notice::TrackPick => f.write_str("a track or a via to act on"),
            Notice::NoVia(to) => write!(f, "no via can lead to `{}` here", to.name()),
            Notice::NothingToWrite => f.write_str("nothing changes"),
            Notice::ZoneInside => f.write_str("zone: work on the top or the bottom layer"),
            Notice::NameTaken(name) => write!(
                f,
                "`{name}` is the name of another net here: join the two instead"
            ),
        }
    }
}
/// The state of the layout tools.
#[derive(Clone, Debug, Default)]
pub struct LayoutTools {
    /// The last answer to [`Query::Layout`].
    pub info: Option<LayoutInfo>,
    info_query: Option<RequestId>,
    info_revision: Option<Revision>,
    /// The copper layer the track and zone tools work on.
    pub layer: CopperSide,
    pub routing: routing::Routing,
    /// The part the `near` tool picked first.
    pub near_part: Option<String>,
    pub zone: Option<ZoneDraft>,
    pub node_drag: Option<NodeDrag>,
    /// What the rules say about the edit in hand.
    pub rules: overlay::Overlay,
    /// What the last gesture had to say (no pad there, no net for the zone, the router found no way).
    pub message: Option<Notice>,
}

fn dist2(a: Point2, b: Point2) -> i128 {
    let (dx, dy) = (i128::from(a.x.0 - b.x.0), i128::from(a.y.0 - b.y.0));
    dx * dx + dy * dy
}

fn point((x, y): (i64, i64)) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

/// The center of the pad `pad` as drawn in `snapshot`.
pub fn pad_center(snapshot: &SceneSnapshot, pad: &str) -> Option<Point2> {
    let points = crate::edit::points_of(snapshot, &[PickKind::Pad], pad);
    if points.is_empty() {
        return None;
    }
    let (min_x, max_x) = (
        points.iter().map(|p| p.x.0).min()?,
        points.iter().map(|p| p.x.0).max()?,
    );
    let (min_y, max_y) = (
        points.iter().map(|p| p.y.0).min()?,
        points.iter().map(|p| p.y.0).max()?,
    );
    Some(Point2::new(
        Nm(min_x + (max_x - min_x) / 2),
        Nm(min_y + (max_y - min_y) / 2),
    ))
}

/// How many connections the ratsnest of a board scene still shows (the copper does not make them).
pub fn unrouted(snapshot: &SceneSnapshot) -> usize {
    snapshot
        .layers
        .iter()
        .filter(|l| l.info.role == LayerRole::Custom("Ratsnest".into()))
        .flat_map(|l| l.groups.iter())
        .map(|g| g.items.len())
        .sum()
}

/// The ops that line up `objects` (sorted by path) along `axis`: one `align`.
pub fn align(objects: &[&PlacedObject], axis: Axis) -> Option<LayoutStatement> {
    (objects.len() >= 2).then(|| LayoutStatement::Align {
        axis,
        anchors: objects.iter().map(|o| o.path.clone()).collect(),
    })
}

/// A row (or column) of `objects` in the order they lie, at the mean spacing between the outer two, rounded
/// down to `step`.
pub fn distribute(objects: &[&PlacedObject], column: bool, step: Nm) -> Option<LayoutStatement> {
    if objects.len() < 2 {
        return None;
    }
    let mut sorted: Vec<&PlacedObject> = objects.to_vec();
    // A row runs along +x, a column along -y (spec 15.1.1).
    if column {
        sorted.sort_by_key(|o| (std::cmp::Reverse(o.at.y.0), o.path.clone()));
    } else {
        sorted.sort_by_key(|o| (o.at.x.0, o.path.clone()));
    }
    let (first, last) = (sorted.first()?, sorted.last()?);
    let span = if column {
        first.at.y.0 - last.at.y.0
    } else {
        last.at.x.0 - first.at.x.0
    };
    let steps = i64::try_from(sorted.len() - 1).ok()?;
    let step = step.0.max(1);
    let pitch = (span / steps).div_euclid(step) * step;
    (pitch > 0).then(|| LayoutStatement::Pattern {
        parts: sorted.iter().map(|o| o.path.clone()).collect(),
        column,
        pitch_nm: pitch,
    })
}

impl<C: Connection> Client<C> {
    /// `p` where the layout tools put it down: on the board's guides and snap step.
    fn board_snap(&self, p: Point2) -> Point2 {
        self.snap(&ViewKey::Board, p)
    }
    fn board(&self) -> Option<&SceneSnapshot> {
        self.replica.scenes.get(&ViewKey::Board)
    }

    fn set_layout(
        &mut self,
        replace: Option<String>,
        statement: LayoutStatement,
    ) -> Result<RequestId, ConnectionError> {
        let op = self.layout_op(replace, statement);
        self.apply(vec![op])
    }

    fn layout_op(&self, replace: Option<String>, statement: LayoutStatement) -> Operation {
        Operation::SetLayout {
            in_component: Some(self.root()),
            replace,
            statement,
        }
    }

    /// Asks the server for the layout again when the board changed since the last answer.
    pub fn refresh_layout(&mut self) -> Result<Option<RequestId>, ConnectionError> {
        let revision = self.replica.revision;
        if self.board().is_none()
            || self.layout.info_revision == Some(revision)
            || self.layout.info_query.is_some()
        {
            return Ok(None);
        }
        let id = self.query(Query::Layout)?;
        self.layout.info_query = Some(id);
        self.layout.info_revision = Some(revision);
        Ok(Some(id))
    }

    /// Takes the answers of the layout tools' queries; `true` when one was theirs.
    pub(crate) fn layout_answer(&mut self, id: RequestId, result: &QueryResult) -> bool {
        if self.layout.info_query == Some(id) {
            self.layout.info_query = None;
            if let QueryResult::Layout(info) = result {
                self.layout.info = Some((**info).clone());
            }
            // The board moved on while the query was out: ask again.
            let _ = self.refresh_layout();
            return true;
        }
        match result {
            QueryResult::RouteDrag(preview) => self.route_answer(id, preview),
            _ => false,
        }
    }

    // ---- placement --------------------------------------------------------------------------------------

    fn selected_objects(&self) -> Vec<PlacedObject> {
        self.board()
            .map(|s| {
                s.objects
                    .iter()
                    .filter(|o| self.view.selection.contains(&o.path))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Moves the selected parts to the other side of the board.
    pub fn flip_selection(&mut self) -> Result<Option<RequestId>, ConnectionError> {
        let ops: Vec<Operation> = self
            .selected_objects()
            .iter()
            .filter(|o| !o.locked)
            .map(|o| {
                let flipped = PlacedObject {
                    bottom: !o.bottom,
                    ..o.clone()
                };
                self.move_op(&ViewKey::Board, &flipped, o.at, o.rotation.0)
            })
            .collect();
        if ops.is_empty() {
            return Ok(None);
        }
        self.apply(ops).map(Some)
    }

    /// Locks the selected parts, or unlocks them when all are locked.
    pub fn lock_selection(&mut self) -> Result<Option<RequestId>, ConnectionError> {
        let objects = self.selected_objects();
        let lock = !objects.iter().all(|o| o.locked);
        let ops: Vec<Operation> = objects
            .iter()
            .map(|o| {
                let locked = PlacedObject {
                    locked: lock,
                    ..o.clone()
                };
                self.move_op(&ViewKey::Board, &locked, o.at, o.rotation.0)
            })
            .collect();
        if ops.is_empty() {
            return Ok(None);
        }
        self.apply(ops).map(Some)
    }

    /// An `align` along an axis over the selected parts.
    pub fn align_selection(&mut self, axis: Axis) -> Result<Option<RequestId>, ConnectionError> {
        let objects = self.selected_objects();
        let refs: Vec<&PlacedObject> = objects.iter().collect();
        match align(&refs, axis) {
            Some(statement) => self.set_layout(None, statement).map(Some),
            None => {
                self.layout.message = Some(Notice::SelectToAlign);
                Ok(None)
            }
        }
    }

    /// An `align` as a row (or a column) over the selected parts, evenly spaced between the outer two.
    pub fn distribute_selection(&mut self, column: bool) -> Result<Option<RequestId>, ConnectionError> {
        let objects = self.selected_objects();
        let refs: Vec<&PlacedObject> = objects.iter().collect();
        let step = self.view.grids.settings(crate::Canvas::Board).snap;
        match distribute(&refs, column, step) {
            Some(statement) => self.set_layout(None, statement).map(Some),
            None => {
                self.layout.message = Some(Notice::SelectApart);
                Ok(None)
            }
        }
    }

    /// The `near` tool: a click on a part picks it, then a click on a pad of another part writes
    /// `near(part, pin)`.
    pub fn near_click(
        &mut self,
        pick: Option<&Pick>,
        owner: Option<&str>,
    ) -> Result<Option<RequestId>, ConnectionError> {
        match (self.layout.near_part.clone(), pick) {
            (Some(part), Some(p))
                if matches!(p.kind, PickKind::Pad | PickKind::Pin) && owner != Some(part.as_str()) =>
            {
                self.layout.near_part = None;
                let statement = LayoutStatement::Near {
                    part,
                    anchor: p.name.clone(),
                    within_nm: None,
                };
                self.set_layout(None, statement).map(Some)
            }
            (None, Some(_)) => {
                self.layout.near_part = owner.map(str::to_owned);
                self.layout.message = owner.map(|part| Notice::NearPad(part.to_owned()));
                Ok(None)
            }
            _ => {
                self.layout.message = Some(Notice::NearStart);
                Ok(None)
            }
        }
    }

    // ---- tracks -----------------------------------------------------------------------------------------

    /// The track node (not a pad) nearest to `at` within `tolerance`: `(track, node, position)`.
    pub fn node_at(&self, at: Point2, tolerance: Nm) -> Option<(String, String, Point2)> {
        let limit = i128::from(tolerance.0) * i128::from(tolerance.0);
        self.layout
            .info
            .as_ref()?
            .tracks
            .iter()
            .flat_map(|t| {
                t.nodes
                    .iter()
                    .filter(|n| !n.pad)
                    .filter_map(move |n| Some((t.name.clone(), n.name.clone(), point(n.at?))))
            })
            .map(|(t, n, p)| (dist2(p, at), t, n, p))
            .filter(|(d, ..)| *d <= limit)
            .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
            .map(|(_, t, n, p)| (t, n, p))
    }

    /// Starts dragging the node `node` of `track`.
    pub fn begin_node_drag(&mut self, track: &str, node: &str) -> bool {
        let Some(t) = self
            .layout
            .info
            .as_ref()
            .and_then(|i| i.tracks.iter().find(|t| t.name == track))
        else {
            return false;
        };
        let Some(k) = t.nodes.iter().position(|n| n.name == node && !n.pad) else {
            return false;
        };
        let Some(at) = t.nodes[k].at.map(point) else {
            return false;
        };
        let neighbours = [k.checked_sub(1), Some(k + 1)]
            .into_iter()
            .flatten()
            .filter_map(|i| t.nodes.get(i)?.at.map(point))
            .collect();
        self.layout.node_drag = Some(NodeDrag {
            track: track.to_owned(),
            node: node.to_owned(),
            at,
            neighbours,
        });
        true
    }

    pub fn node_drag_to(&mut self, at: Point2) {
        let at = self.board_snap(at);
        if let Some(drag) = self.layout.node_drag.as_mut() {
            drag.at = at;
        }
    }

    /// Ends the node drag: `set_track_node` with where it was let go.
    pub fn end_node_drag(&mut self) -> Result<Option<RequestId>, ConnectionError> {
        let Some(drag) = self.layout.node_drag.take() else {
            return Ok(None);
        };
        let op = self.node_op(&drag);
        self.apply(vec![op]).map(Some)
    }

    fn node_op(&self, drag: &NodeDrag) -> Operation {
        Operation::SetTrackNode {
            in_component: Some(self.root()),
            track: drag.track.clone(),
            node: drag.node.clone(),
            x_nm: drag.at.x.0,
            y_nm: drag.at.y.0,
        }
    }

    /// Removes the track `track`.
    pub fn remove_track(&mut self, track: &str) -> Result<RequestId, ConnectionError> {
        let op = Operation::RemoveTrack {
            in_component: Some(self.root()),
            track: track.to_owned(),
        };
        self.apply(vec![op])
    }

    /// Removes every stated track of the net `net`; `None` when it has none.
    pub fn remove_tracks_of(&mut self, net: &str) -> Result<Option<RequestId>, ConnectionError> {
        let root = self.root();
        let ops: Vec<Operation> = self
            .layout
            .info
            .as_ref()
            .map(|i| {
                i.tracks
                    .iter()
                    .filter(|t| t.net.as_deref() == Some(net))
                    .map(|t| Operation::RemoveTrack {
                        in_component: Some(root.clone()),
                        track: t.name.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if ops.is_empty() {
            return Ok(None);
        }
        self.apply(ops).map(Some)
    }

    /// `route(<net>)`, or `route(all)` without one: the router joins the net with tracks as wide and as far from other
    /// copper as is given, by the rules of the design where nothing is.
    pub fn route_net_auto(
        &mut self,
        net: Option<&str>,
        width_nm: Option<i64>,
        clearance_nm: Option<i64>,
    ) -> Result<RequestId, ConnectionError> {
        self.set_layout(
            None,
            LayoutStatement::Route {
                net: net.map(str::to_owned),
                width_nm,
                clearance_nm,
            },
        )
    }

    // ---- zones and the outline --------------------------------------------------------------------------

    /// Where the pointer is on the board (for drawing a zone to it), on its snap step.
    pub fn board_cursor(&mut self, at: Option<Point2>) {
        self.cursor = at.map(|p| self.board_snap(p));
    }

    /// Starts a zone at `at` (a press of the zone tool).
    pub fn zone_press(&mut self, at: Point2) {
        let at = self.board_snap(at);
        match self.layout.zone.as_mut() {
            Some(zone) if !zone.rect => zone.points.push(at),
            _ => {
                self.layout.zone = Some(ZoneDraft {
                    points: vec![at],
                    rect: false,
                })
            }
        }
    }

    /// The pointer dragged from the press: the zone is a rectangle to `at`.
    pub fn zone_drag(&mut self, at: Point2) {
        let at = self.board_snap(at);
        if let Some(zone) = self.layout.zone.as_mut() {
            let first = zone.points.first().copied().unwrap_or(at);
            zone.points = vec![first, at];
            zone.rect = true;
        }
    }

    /// Ends a dragged rectangle zone, or a polygon (three clicks or more), for `net` on the tool's layer.
    pub fn zone_finish(&mut self, net: &str) -> Result<Option<RequestId>, ConnectionError> {
        let Some(side) = self.layout.layer.side() else {
            self.layout.message = Some(Notice::ZoneInside);
            return Ok(None);
        };
        let Some(zone) = self.layout.zone.take() else {
            return Ok(None);
        };
        let Some(area) = zone.area(None) else {
            // A polygon goes on.
            self.layout.zone = Some(zone).filter(|z| !z.rect);
            return Ok(None);
        };
        let statement = LayoutStatement::Zone {
            net: net.to_owned(),
            side,
            area,
            clearance_nm: None,
        };
        self.set_layout(None, statement).map(Some)
    }

    /// The `board_outline`, in place of the one that is there.
    pub fn set_outline(&mut self, area: Area, radius_nm: i64) -> Result<RequestId, ConnectionError> {
        self.set_layout(None, LayoutStatement::Outline { area, radius_nm })
    }

    /// Writes `statement` (a layout statement's text) with its length set to `value_nm`; `None` when it
    /// states no length the tools can edit.
    pub fn set_statement_length(
        &mut self,
        statement: &str,
        value_nm: i64,
    ) -> Result<Option<RequestId>, ConnectionError> {
        let Some(text) = zap_syntax::layout::with_length(statement, value_nm) else {
            return Ok(None);
        };
        self.set_layout(Some(statement.to_owned()), LayoutStatement::Text(text))
            .map(Some)
    }

    /// Removes the layout statement `statement`.
    pub fn remove_statement(&mut self, statement: &str) -> Result<RequestId, ConnectionError> {
        let op = Operation::RemoveLayout {
            in_component: Some(self.root()),
            statement: statement.to_owned(),
        };
        self.apply(vec![op])
    }

    /// Removes every placement constraint that names the part `path`; `None` when there is none.
    pub fn remove_constraints_of(&mut self, path: &str) -> Result<Option<RequestId>, ConnectionError> {
        let root = self.root();
        let ops: Vec<Operation> = self
            .layout
            .info
            .as_ref()
            .map(|i| {
                i.statements
                    .iter()
                    .filter(|s| matches!(s.kind.as_str(), "near" | "dist" | "align" | "pattern"))
                    .filter(|s| s.names.iter().any(|n| n == path))
                    .map(|s| Operation::RemoveLayout {
                        in_component: Some(root.clone()),
                        statement: s.text.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if ops.is_empty() {
            return Ok(None);
        }
        self.apply(ops).map(Some)
    }

    /// Drops every layout draft; `false` when there was none.
    pub fn cancel_layout(&mut self) -> bool {
        let had = self.cancel_track()
            || self.layout.zone.take().is_some()
            || self.layout.near_part.take().is_some()
            || self.layout.node_drag.take().is_some();
        self.layout.message = None;
        had
    }

    /// Draws the layout overlays and drafts into the board scene: constraint lines (red in conflict) with
    /// their lengths, what the routing tools do, a node being dragged, a zone being drawn.
    pub(crate) fn draw_layout(&self, scene: &mut Scene) {
        let nm = self
            .view
            .cameras
            .get(&ViewKey::Board)
            .map_or(20_000, |c| c.nm_per_pixel.0.max(1));
        let mut marks = Vec::new();
        let mut items = Vec::new();
        let line = |points: Vec<Point2>, width: i64, color: Rgba, closed: bool| {
            let mut item = Item::new(Polyline {
                points,
                width: Nm(width),
                cap: Cap::Round,
                closed,
            });
            item.style.color = Some(color);
            item
        };
        let text = |at: Point2, text: String, color: Rgba| {
            let mut item = Item::new(Shape::Text(Text {
                anchor: at,
                text,
                height: Nm(nm * 11),
                rotation: zap_base::num::Angle(0),
                h_align: HAlign::Center,
                v_align: VAlign::Bottom,
                mirrored: false,
                italic: false,
            }));
            item.style.color = Some(color);
            item
        };
        const CONSTRAINT: Rgba = Rgba {
            r: 0x9b,
            g: 0x6b,
            b: 0xf0,
            a: 230,
        };
        const CONFLICT: Rgba = Rgba {
            r: 0xe5,
            g: 0x48,
            b: 0x4d,
            a: 240,
        };
        const DRAFT: Rgba = Rgba {
            r: 0x2f,
            g: 0xc0,
            b: 0x8d,
            a: 220,
        };
        let layer_color = |side: CopperSide| {
            let board = self.board();
            let of = |board: &SceneSnapshot| {
                let id = crate::look::copper_layer(board, side)?;
                let layer = board.layers.iter().find(|l| l.id == id)?;
                Some(Rgba {
                    a: 235,
                    ..layer.info.color
                })
            };
            board.and_then(of).unwrap_or(DRAFT)
        };
        if let Some(info) = &self.layout.info {
            for s in &info.statements {
                if !matches!(s.kind.as_str(), "near" | "dist" | "align" | "pattern") || s.points.len() < 2 {
                    continue;
                }
                let color = if s.conflict { CONFLICT } else { CONSTRAINT };
                let points: Vec<Point2> = s.points.iter().copied().map(point).collect();
                marks.push(line(points.clone(), nm * 2, color, false));
                if let (Some(v), [a, b, ..]) = (s.value_nm, points.as_slice()) {
                    let mid = Point2::new(Nm(a.x.0 + (b.x.0 - a.x.0) / 2), Nm(a.y.0 + (b.y.0 - a.y.0) / 2));
                    marks.push(text(mid, format!("{}{}", s.kind, mm_text(v)), color));
                }
            }
        }
        items.extend(self.draw_routing(nm, layer_color));
        if let Some(drag) = &self.layout.node_drag {
            for n in &drag.neighbours {
                items.push(line(vec![*n, drag.at], nm * 3, DRAFT, false));
            }
        }
        if let Some(zone) = &self.layout.zone {
            let mut points = zone.points.clone();
            if zone.rect && points.len() == 2 {
                let (a, b) = (points[0], points[1]);
                points = vec![a, Point2::new(b.x, a.y), b, Point2::new(a.x, b.y)];
            } else if let Some(c) = self.cursor {
                points.push(self.board_snap(c));
            }
            items.push(line(points, nm * 2, layer_color(self.layout.layer), true));
        }
        if let Some(broken) = self.broken() {
            items.extend(broken.markers.iter().map(|marker| overlay::frame(marker, nm)));
        }
        for (name, items) in [(CONSTRAINTS_LAYER, marks), (DRAFTS_LAYER, items)] {
            if items.is_empty() {
                continue;
            }
            let id = scene.layers.keys().map(|id| id.0).max().unwrap_or(0);
            let z = scene.layers.values().map(|l| l.z).max().unwrap_or(0);
            let elevation = scene.layers.values().map(|l| l.elevation).max();
            let mut layer = Layer::new(name, LayerRole::Drawing, DRAFT, z.saturating_add(1));
            layer.elevation = elevation.unwrap_or(Nm::ZERO);
            layer.items = items.into();
            scene.layers.insert(LayerId(id.saturating_add(1)), layer);
        }
    }
}

/// ` 2.5mm` for a length in nanometers.
fn mm_text(nm: i64) -> String {
    let um = (nm.abs() + 500) / 1000;
    let sign = if nm < 0 { "-" } else { "" };
    let frac = format!("{:03}", um % 1000);
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() {
        format!(" {sign}{}mm", um / 1000)
    } else {
        format!(" {sign}{}.{frac}mm", um / 1000)
    }
}

#[cfg(test)]
mod tests;
