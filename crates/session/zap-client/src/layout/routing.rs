//! The routing tools of the board: what a gesture has collected so far, and the question it makes of it
//! ([`Query::RouteDrag`]). The server computes every preview from the board as it is, so a draft holds only what the
//! person did. One question is out at a time; while it is, the pointer may move on, and the next one is about where it
//! is then.

use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_protocol::query::{Query, RouteEnd};
use zap_protocol::routing::{LobeShape, RouteLeg, RouteMode, RoutePreview, RouteStatus, RouteTool};
use zap_protocol::scene::{Pick, PickKind};
use zap_protocol::{RequestId, ViewKey};
use zap_scene::{Cap, Circle, Item, LayerRole, Polyline, Shape};

use super::{CopperSide, Notice, dist2, point};
use crate::focus::NetIndex;
use crate::{Client, Connection, ConnectionError, Tool};

/// What the tools keep from one line to the next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteSettings {
    /// What a line does about copper in its way.
    pub mode: RouteMode,
    /// The first bend goes the other way.
    pub flip: bool,
    /// The width of new copper; that of its net without one.
    pub width: Option<Nm>,
    /// The diameter and the drill of new vias; the target's without them.
    pub via: Option<(Nm, Nm)>,
    /// The kind of new vias; a through one where that leads there, without one.
    pub via_kind: Option<String>,
    /// The length tuned tracks get; the longest of them without one.
    pub length: Option<Nm>,
    pub tolerance: Option<Nm>,
    pub shape: LobeShape,
}

/// What a gesture of a routing tool has collected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteDraft {
    pub tool: RouteTool,
    /// Where it starts, or a place on each of the tracks to tune or to gloss.
    pub from: Vec<RouteEnd>,
    /// The nets of `from`, where they are known.
    pub nets: Vec<String>,
    /// Nets whose tracks are tuned or glossed, besides `from`.
    pub names: Vec<String>,
    /// The corners put down.
    pub legs: Vec<RouteLeg>,
    /// The layer it starts on.
    pub first: CopperSide,
    /// Where the pointer is.
    pub to: Option<RouteEnd>,
    /// What would come of it, as the server answered last.
    pub preview: Option<Box<RoutePreview>>,
    /// It is let go: the next answer brings what writes it.
    pub finishing: bool,
}

impl RouteDraft {
    /// A line that is drawn, rather than copper that is changed.
    pub fn draws(&self) -> bool {
        matches!(self.tool, RouteTool::Route | RouteTool::MultiRoute)
    }

    /// How many lines a bundle needs, one another tool.
    fn is_ready(&self) -> bool {
        match self.tool {
            RouteTool::Route | RouteTool::Drag => self.to.is_some(),
            RouteTool::MultiRoute => self.to.is_some() && self.from.len() > 1,
            RouteTool::Tune | RouteTool::Gloss => !(self.from.is_empty() && self.names.is_empty()),
        }
    }

    fn is_blocked(&self) -> bool {
        let blocked = |p: &RoutePreview| p.status == RouteStatus::Blocked || p.error.is_some();
        self.preview.as_deref().is_some_and(blocked)
    }
}

/// The state of the routing tools.
#[derive(Clone, Debug, Default)]
pub struct Routing {
    pub settings: RouteSettings,
    pub draft: Option<RouteDraft>,
    /// How many previews came so far.
    pub answers: u64,
    /// The question that is out.
    query: Option<RequestId>,
    /// What was asked last; the same is not asked twice.
    asked: Option<Query>,
    /// The draft changed while a question was out.
    stale: bool,
}

/// The routing tool a tool in hand is.
pub fn route_tool(tool: Tool) -> Option<RouteTool> {
    Some(match tool {
        Tool::Route => RouteTool::Route,
        Tool::MultiRoute => RouteTool::MultiRoute,
        Tool::Drag => RouteTool::Drag,
        Tool::Tune => RouteTool::Tune,
        Tool::Gloss => RouteTool::Gloss,
        _ => return None,
    })
}

/// The place on the segment `a b` nearest to `p`.
pub(crate) fn nearest_on(p: Point2, a: Point2, b: Point2) -> Point2 {
    let (dx, dy) = (i128::from(b.x.0 - a.x.0), i128::from(b.y.0 - a.y.0));
    let len = dx * dx + dy * dy;
    if len == 0 {
        return a;
    }
    let t = (i128::from(p.x.0 - a.x.0) * dx + i128::from(p.y.0 - a.y.0) * dy).clamp(0, len);
    let on = |from: Nm, d: i128| Nm(from.0 + i64::try_from(d * t / len).unwrap_or(0));
    Point2::new(on(a.x, dx), on(a.y, dy))
}

/// The square of how far `p` is from the segment `a b`.
fn dist2_segment(p: Point2, a: Point2, b: Point2) -> i128 {
    dist2(p, nearest_on(p, a, b))
}
fn end(p: Point2) -> RouteEnd {
    RouteEnd::Point {
        x_nm: p.x.0,
        y_nm: p.y.0,
    }
}

impl<C: Connection> Client<C> {
    fn net_of(&self, pick: &Pick) -> Option<String> {
        let index = NetIndex::new(&self.board()?.nets);
        index.of_pick(pick).map(|i| index.name(i).to_owned())
    }

    fn route_question(&self) -> Option<Query> {
        let draft = self.layout.routing.draft.as_ref().filter(|d| d.is_ready())?;
        let settings = &self.layout.routing.settings;
        let some = |v: &Vec<RouteEnd>| (!v.is_empty()).then(|| v.clone());
        let tunes = draft.tool == RouteTool::Tune;
        let nm = |v: Option<Nm>| v.map(|v| v.0);
        Some(Query::RouteDrag {
            tool: draft.tool,
            from: some(&draft.from),
            to: draft.to.clone(),
            legs: (!draft.legs.is_empty()).then(|| draft.legs.clone()),
            layer: Some(draft.first.name()),
            mode: Some(settings.mode),
            flip: settings.flip.then_some(true),
            width_nm: nm(settings.width.filter(|_| draft.draws())),
            gap_nm: None,
            via_nm: nm(settings.via.map(|(diameter, _)| diameter)),
            drill_nm: nm(settings.via.map(|(_, drill)| drill)),
            names: (!draft.names.is_empty()).then(|| draft.names.clone()),
            length_nm: nm(settings.length.filter(|_| tunes)),
            tolerance_nm: nm(settings.tolerance.filter(|_| tunes)),
            shape: tunes.then_some(settings.shape),
            amplitude_nm: None,
            spacing_nm: None,
            finish: draft.finishing.then_some(true),
        })
    }

    /// Asks what the draft would do, unless that was asked already.
    fn ask_route(&mut self) -> Result<Option<RequestId>, ConnectionError> {
        let question = self.route_question();
        let routing = &mut self.layout.routing;
        let Some(question) = question.filter(|q| routing.asked.as_ref() != Some(q)) else {
            routing.stale = false;
            return Ok(None);
        };
        if routing.query.is_some() {
            routing.stale = true;
            return Ok(None);
        }
        let id = self.query(question.clone())?;
        let routing = &mut self.layout.routing;
        (routing.query, routing.asked, routing.stale) = (Some(id), Some(question), false);
        Ok(Some(id))
    }

    /// Takes the answer to the question that is out; `true` when it was one.
    pub(super) fn route_answer(&mut self, id: RequestId, preview: &RoutePreview) -> bool {
        if self.layout.routing.query != Some(id) {
            return false;
        }
        let routing = &mut self.layout.routing;
        routing.query = None;
        routing.answers += 1;
        let written = matches!(
            &routing.asked,
            Some(Query::RouteDrag {
                finish: Some(true),
                ..
            })
        );
        let Some(draft) = routing.draft.as_mut() else {
            // Escape came before the answer.
            routing.asked = None;
            return true;
        };
        self.layout.message = preview.error.clone().map(Notice::NoRoute);
        if written && draft.finishing {
            if preview.ops.is_empty() {
                // Nothing to write: a line may go on from where it was, a drag is over.
                draft.finishing = false;
                draft.preview = Some(Box::new(preview.clone()));
                routing.asked = None;
                if preview.error.is_none() {
                    self.layout.message = Some(Notice::NothingToWrite);
                }
                if draft.tool == RouteTool::Drag {
                    routing.draft = None;
                }
            } else {
                routing.draft = None;
                routing.asked = None;
                routing.stale = false;
                // What the server says to it comes back as the answer to the transaction.
                let _ = self.apply(preview.ops.clone());
            }
            return true;
        }
        if !routing.stale
            && draft.draws()
            && let Some(layer) = preview.layer.as_deref().and_then(CopperSide::parse)
        {
            // A line starts where its pad has copper, not where the person was working.
            if draft.legs.is_empty() {
                draft.first = layer;
            }
            self.layout.layer = layer;
        }
        draft.preview = Some(Box::new(preview.clone()));
        if routing.stale {
            let _ = self.ask_route();
        }
        true
    }

    /// Whether a question about the draft is out.
    pub fn is_routing_asked(&self) -> bool {
        self.layout.routing.query.is_some()
    }

    fn begin_draft(&mut self, tool: RouteTool, from: Vec<RouteEnd>, nets: Vec<String>) -> &mut RouteDraft {
        self.layout.routing.asked = None;
        let first = self.layout.layer;
        self.layout.routing.draft.insert(RouteDraft {
            tool,
            from,
            nets,
            names: Vec::new(),
            legs: Vec::new(),
            first,
            to: None,
            preview: None,
            finishing: false,
        })
    }

    /// The pointer moved with a routing tool in hand.
    pub fn route_hover(
        &mut self,
        pick: Option<&Pick>,
        at: Point2,
    ) -> Result<Option<RequestId>, ConnectionError> {
        self.cursor = Some(at);
        let to = self.route_target(pick, at);
        let Some(draft) = self.layout.routing.draft.as_mut().filter(|d| !d.finishing) else {
            return Ok(None);
        };
        if matches!(draft.tool, RouteTool::Tune | RouteTool::Gloss) {
            return Ok(None);
        }
        draft.to = Some(to);
        self.ask_route()
    }

    /// The end the pointer means: the pad under it, else its place on the snap step. A drag ends at a place alone.
    fn route_target(&self, pick: Option<&Pick>, at: Point2) -> RouteEnd {
        let draft = self.layout.routing.draft.as_ref();
        let pad = pick.filter(|p| p.kind == PickKind::Pad && draft.is_some_and(RouteDraft::draws));
        let pin = pad.map(|p| RouteEnd::Pin { path: p.name.clone() });
        match pin.filter(|pin| !draft.is_some_and(|d| d.from.contains(pin))) {
            Some(pin) => pin,
            // On copper of its own net the line joins that, wherever the pointer is on it.
            None if self.on_own_copper(pick, at) => end(at),
            None => end(self.board_snap(at)),
        }
    }

    /// Whether a track of the line's net lies at `at`; a pour does not end a line, which may cross it.
    fn on_own_copper(&self, pick: Option<&Pick>, at: Point2) -> bool {
        let draft = self.layout.routing.draft.as_ref();
        let own = pick.is_some_and(|p| {
            p.kind == PickKind::Net
                && draft.is_some_and(|d| {
                    d.tool == RouteTool::Route && self.net_of(p).is_some_and(|n| d.nets.contains(&n))
                })
        });
        own && self.copper_at(at, Nm::ZERO).as_ref() == pick
    }

    /// The net of the track or via at `at` or within `tolerance` of it, on the layer worked on first. Parts drawn over it do
    /// not matter, and pours are no answer: the routing tools do nothing with them.
    pub fn copper_at(&self, at: Point2, tolerance: Nm) -> Option<Pick> {
        let board = self.board()?;
        let front = crate::look::copper_layer(board, self.layout.layer);
        let shown = self.view.shown(&ViewKey::Board, front);
        let mut layers: Vec<_> = board
            .layers
            .iter()
            .filter(|l| l.info.role == LayerRole::Copper && !shown.hides(l))
            .collect();
        layers.sort_by_key(|l| (Some(l.id) != front, std::cmp::Reverse(l.info.z)));
        let near = |square: i128, half: i64| square <= i128::from(half + tolerance.0).pow(2);
        let items = layers
            .into_iter()
            .flat_map(|l| &l.groups)
            .flat_map(|g| g.items.iter());
        let mut hits = items.filter(|item| match &item.shape {
            Shape::Polyline(line) => {
                let mut parts = line.points.windows(2);
                parts.any(|w| near(dist2_segment(at, w[0], w[1]), line.width.0 / 2))
            }
            Shape::Circle(via) => near(dist2(at, via.center), via.radius.0),
            // The pad of a via, or a teardrop. A zone and a drawn area have a color of their own.
            Shape::Polygon(area) => {
                let is_in = || {
                    crate::view::inside(&area.outer, at)
                        && !area.holes.iter().any(|hole| crate::view::inside(hole, at))
                };
                let mut edges = area.outer.iter().zip(area.outer.iter().cycle().skip(1));
                item.style.color.is_none()
                    && (is_in() || edges.any(|(a, b)| near(dist2_segment(at, *a, *b), 0)))
            }
            _ => false,
        });
        hits.find_map(|item| {
            board
                .pick(item.pick?)
                .filter(|p| p.kind == PickKind::Net)
                .cloned()
        })
    }
    /// A click with a routing tool in hand.
    pub fn route_click(
        &mut self,
        pick: Option<&Pick>,
        at: Point2,
    ) -> Result<Option<RequestId>, ConnectionError> {
        let Some(tool) = route_tool(self.view.tool) else {
            return Ok(None);
        };
        if self.layout.routing.draft.as_ref().is_some_and(|d| d.finishing) {
            return Ok(None);
        }
        self.layout.message = None;
        match tool {
            RouteTool::Route => self.draw_click(pick, at),
            RouteTool::MultiRoute => self.bundle_click(pick, at),
            RouteTool::Tune | RouteTool::Gloss => self.track_click(tool, pick, at),
            RouteTool::Drag => Ok(None),
        }
    }

    /// Where a line can start: a pad, or copper of a net.
    fn route_start(&self, pick: Option<&Pick>, at: Point2) -> Option<(RouteEnd, String)> {
        let pick = pick?;
        let from = match pick.kind {
            PickKind::Pad => RouteEnd::Pin {
                path: pick.name.clone(),
            },
            PickKind::Net => end(at),
            _ => return None,
        };
        // A pad without a net goes by its name: what is wrong with it, the server says.
        Some((from, self.net_of(pick).unwrap_or_else(|| pick.name.clone())))
    }

    /// A pad or copper starts a line, a pad or copper of its net ends it, elsewhere it gets a corner. A second click on
    /// a corner ends it there.
    fn draw_click(&mut self, pick: Option<&Pick>, at: Point2) -> Result<Option<RequestId>, ConnectionError> {
        if self.layout.routing.draft.is_none() {
            let Some((from, net)) = self.route_start(pick, at) else {
                self.layout.message = Some(Notice::TrackStart);
                return Ok(None);
            };
            self.begin_draft(RouteTool::Route, vec![from], vec![net]);
            return Ok(None);
        }
        let to = self.route_target(pick, at);
        let ends = matches!(to, RouteEnd::Pin { .. }) || self.on_own_copper(pick, at);
        self.corner_or_end(to, ends)
    }

    /// The leg to `to` is put down, or the line ends there.
    fn corner_or_end(&mut self, to: RouteEnd, ends: bool) -> Result<Option<RequestId>, ConnectionError> {
        let Some(draft) = self.layout.routing.draft.as_mut() else {
            return Ok(None);
        };
        let again = draft
            .legs
            .last()
            .is_some_and(|l| l.via_to.is_none() && end(Point2::new(Nm(l.x_nm), Nm(l.y_nm))) == to);
        if again {
            draft.legs.pop();
        }
        draft.to = Some(to.clone());
        if ends || again {
            draft.finishing = true;
            return self.ask_route();
        }
        // A corner in what cannot be passed would leave the line without a way on.
        if draft.is_blocked() {
            return self.ask_route();
        }
        if let RouteEnd::Point { x_nm, y_nm } = to {
            draft.legs.push(RouteLeg {
                x_nm,
                y_nm,
                via_to: None,
                via_kind: None,
            });
        }
        self.ask_route()
    }

    /// Clicks on pads of different nets gather the lines, one on a pad again puts it back; then as with one line, and a
    /// pad of one of the nets ends them all.
    fn bundle_click(
        &mut self,
        pick: Option<&Pick>,
        at: Point2,
    ) -> Result<Option<RequestId>, ConnectionError> {
        let start = self.route_start(pick, at);
        let Some(draft) = self.layout.routing.draft.as_mut() else {
            let Some((from, net)) = start else {
                self.layout.message = Some(Notice::BundleStart);
                return Ok(None);
            };
            self.begin_draft(RouteTool::MultiRoute, vec![from], vec![net]);
            return Ok(None);
        };
        let gathering = draft.legs.is_empty();
        if let Some((from, net)) = start {
            let known = draft.nets.iter().position(|n| *n == net);
            match known {
                Some(i) if gathering && draft.from.get(i) == Some(&from) => {
                    draft.from.remove(i);
                    draft.nets.remove(i);
                    if draft.from.is_empty() {
                        self.layout.routing.draft = None;
                    }
                    return self.ask_route();
                }
                None if gathering => {
                    draft.from.push(from);
                    draft.nets.push(net);
                    return self.ask_route();
                }
                Some(_) if draft.from.len() > 1 => return self.corner_or_end(from, true),
                _ => {}
            }
        }
        if draft.from.len() < 2 {
            self.layout.message = Some(Notice::BundleStart);
            return Ok(None);
        }
        let to = end(self.board_snap(at));
        self.corner_or_end(to, false)
    }

    /// A click on a track takes it in, one on a track that is in writes what is shown.
    fn track_click(
        &mut self,
        tool: RouteTool,
        pick: Option<&Pick>,
        at: Point2,
    ) -> Result<Option<RequestId>, ConnectionError> {
        let net = pick
            .filter(|p| p.kind == PickKind::Net)
            .and_then(|p| self.net_of(p));
        let Some(net) = net else {
            self.layout.message = Some(Notice::TrackPick);
            return Ok(None);
        };
        match self.layout.routing.draft.as_mut() {
            Some(draft) if draft.nets.contains(&net) || draft.names.contains(&net) => {
                return self.route_finish();
            }
            Some(draft) => {
                draft.from.push(end(at));
                draft.nets.push(net);
            }
            None => {
                self.begin_draft(tool, vec![end(at)], vec![net]);
            }
        }
        self.ask_route()
    }

    /// Takes the selected nets in hand for tuning or glossing.
    pub fn take_selected_tracks(&mut self) -> Result<Option<RequestId>, ConnectionError> {
        let Some(tool @ (RouteTool::Tune | RouteTool::Gloss)) = route_tool(self.view.tool) else {
            return Ok(None);
        };
        let names: Vec<String> = match self.board() {
            Some(board) => {
                let index = NetIndex::new(&board.nets);
                let selected = self.view.selection.iter().filter_map(|n| index.at(n));
                selected.map(|i| index.name(i).to_owned()).collect()
            }
            None => Vec::new(),
        };
        if names.is_empty() {
            return Ok(None);
        }
        self.begin_draft(tool, Vec::new(), Vec::new()).names = names;
        self.ask_route()
    }

    /// Writes what the draft shows; a line ends where the pointer is.
    pub fn route_finish(&mut self) -> Result<Option<RequestId>, ConnectionError> {
        let Some(draft) = self.layout.routing.draft.as_mut().filter(|d| d.is_ready()) else {
            return Ok(None);
        };
        // Enter right after the click that put down a corner: the line ends in that corner, not in a leg of no length.
        let corner = draft.legs.last().filter(|l| l.via_to.is_none());
        if draft.to == corner.map(|l| end(Point2::new(Nm(l.x_nm), Nm(l.y_nm)))) {
            draft.legs.pop();
        }
        draft.finishing = true;
        self.ask_route()
    }

    /// Whether Enter has something to write.
    pub fn is_route_ready(&self) -> bool {
        let draft = self.layout.routing.draft.as_ref();
        draft.is_some_and(|d| !d.draws() && d.is_ready() && !d.finishing)
    }

    /// The drag tool takes hold of the copper at `at`; `false` where none is.
    pub fn route_grab(&mut self, pick: Option<&Pick>, at: Point2) -> bool {
        self.layout.message = None;
        if !pick.is_some_and(|p| p.kind == PickKind::Net) {
            self.layout.message = Some(Notice::TrackPick);
            return false;
        }
        let net = pick.and_then(|p| self.net_of(p));
        self.begin_draft(RouteTool::Drag, vec![end(at)], net.into_iter().collect());
        true
    }

    /// Takes back the corner put down last; `false` when there is none.
    pub fn route_step_back(&mut self) -> Result<bool, ConnectionError> {
        let Some(draft) = self.layout.routing.draft.as_mut().filter(|d| !d.finishing) else {
            return Ok(false);
        };
        let Some(leg) = draft.legs.pop() else {
            return Ok(false);
        };
        if leg.via_to.is_some() {
            let before = draft.legs.iter().rev().find_map(|l| l.via_to.as_deref());
            self.layout.layer = before.and_then(CopperSide::parse).unwrap_or(draft.first);
        }
        self.ask_route()?;
        Ok(true)
    }

    /// Changes how the tools route; what is being drawn follows.
    pub fn set_route(
        &mut self,
        change: impl FnOnce(&mut RouteSettings),
    ) -> Result<Option<RequestId>, ConnectionError> {
        change(&mut self.layout.routing.settings);
        self.ask_route()
    }

    /// The copper layer the tools work on becomes `to`. While a line is drawn the leg so far ends in a via there, of
    /// `kind` or of the kind chosen before.
    pub fn go_to_layer(
        &mut self,
        to: CopperSide,
        kind: Option<&str>,
    ) -> Result<Option<RequestId>, ConnectionError> {
        if to == self.layout.layer {
            return Ok(None);
        }
        let at = self.cursor.map(|p| self.board_snap(p));
        let settings = self.layout.routing.settings.via_kind.clone();
        let Some(draft) = self.layout.routing.draft.as_mut().filter(|d| d.draws()) else {
            self.layout.layer = to;
            return Ok(None);
        };
        if draft.finishing {
            return Ok(None);
        }
        if draft.tool == RouteTool::MultiRoute {
            if draft.legs.is_empty() {
                (draft.first, self.layout.layer) = (to, to);
                return self.ask_route();
            }
            self.layout.message = Some(Notice::BundleLayer);
            return Ok(None);
        }
        let Some(at) = at.filter(|_| draft.to.is_some()) else {
            // Nothing is drawn yet: the pad may have copper there.
            (draft.first, self.layout.layer) = (to, to);
            return self.ask_route();
        };
        let changes = draft.preview.as_deref().map_or(&[][..], |p| &p.changes);
        let legal = |kind: Option<&str>| {
            let mut there = changes.iter().filter(|c| c.to == to.name());
            there.any(|c| kind.is_none_or(|k| c.kind == k))
        };
        let kind = kind.map(str::to_owned).or(settings.filter(|k| legal(Some(k))));
        if draft.is_blocked() || !legal(kind.as_deref()) {
            self.layout.message = Some(Notice::NoVia(to));
            return Ok(None);
        }
        draft.legs.push(RouteLeg {
            x_nm: at.x.0,
            y_nm: at.y.0,
            via_to: Some(to.name()),
            via_kind: kind,
        });
        draft.to = Some(end(at));
        self.layout.layer = to;
        self.ask_route()
    }

    /// The next copper layer down, after the last one the first: of those a via leads to while a line is drawn.
    pub fn switch_layer(&mut self) -> Result<Option<RequestId>, ConnectionError> {
        let drawn = self.layout.routing.draft.as_ref().filter(|d| d.draws());
        let changes = drawn.and_then(|d| Some(&d.preview.as_deref()?.changes));
        let mut layers = match changes.filter(|c| !c.is_empty()) {
            Some(changes) => changes.iter().filter_map(|c| CopperSide::parse(&c.to)).collect(),
            None => self.copper_sides(),
        };
        let now = self.layout.layer;
        layers.retain(|l| *l != now);
        layers.sort();
        let next = layers.iter().find(|l| **l > now).or(layers.first()).copied();
        match next {
            Some(next) => self.go_to_layer(next, None),
            None => Ok(None),
        }
    }

    /// The copper layers of the board from the top.
    pub fn copper_sides(&self) -> Vec<CopperSide> {
        let info = self.layout.info.as_ref();
        let layers = info.map_or(&[][..], |i| &i.layers);
        let mut out: Vec<CopperSide> = layers.iter().filter_map(|l| CopperSide::parse(l)).collect();
        if out.is_empty() {
            out = vec![CopperSide::Top, CopperSide::Bottom];
        }
        out
    }

    /// Drops what is being routed; `false` if there was nothing.
    pub fn cancel_track(&mut self) -> bool {
        // The answer to a question that is out finds no draft and is dropped.
        self.layout.routing.stale = false;
        self.layout.routing.draft.take().is_some()
    }

    /// The preview over the board: moved copper leaves its old place, new and moved copper lies in the color of its
    /// layer, what the router laid and the drag makes hand copper in that of a proposal, breaks of rules are framed.
    pub(super) fn draw_routing(&self, nm: i64, layer_color: impl Fn(CopperSide) -> Rgba) -> Vec<Item> {
        const PROPOSED: Rgba = Rgba {
            r: 0x2f,
            g: 0xc0,
            b: 0x8d,
            a: 235,
        };

        let mut items = Vec::new();
        let Some(draft) = &self.layout.routing.draft else {
            return items;
        };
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
        let disc = |at: Point2, radius: i64, color: Rgba| {
            let mut item = Item::new(Circle {
                center: at,
                radius: Nm(radius),
            });
            item.style.color = Some(color);
            item
        };
        let background = self.board().map_or(Rgba::WHITE, |b| b.header.background);
        let faded = Rgba { a: 190, ..background };
        for start in draft.from.iter().filter(|_| draft.tool != RouteTool::Drag) {
            if let Some(at) = self.place_of(start) {
                items.push(disc(at, nm * 5, PROPOSED));
            }
        }
        let Some(preview) = draft.preview.as_deref() else {
            return items;
        };
        let points = |line: &[(i64, i64)]| line.iter().copied().map(point).collect::<Vec<_>>();
        for l in preview.lines.iter().filter(|l| l.was.len() > 1) {
            items.push(line(points(&l.was), l.width_nm, faded, false));
        }
        for via in preview.vias.iter().filter_map(|v| Some((v, v.was?))) {
            items.push(disc(point(via.1), via.0.diameter_nm / 2, faded));
        }
        for l in preview.lines.iter().filter(|l| l.points.len() > 1) {
            let proposed = l.net.as_ref().is_some_and(|n| preview.automatic.contains(n));
            let color = match CopperSide::parse(&l.layer) {
                _ if proposed && !l.was.is_empty() => PROPOSED,
                Some(side) => layer_color(side),
                None => PROPOSED,
            };
            items.push(line(points(&l.points), l.width_nm, color, false));
        }
        for via in &preview.vias {
            items.push(disc(point(via.at), via.diameter_nm / 2, PROPOSED));
            items.push(disc(point(via.at), via.drill_nm / 2, background));
        }
        // Where the copper stops short of the pointer, or finds no way at all, a thin line goes on.
        if draft.draws()
            && preview.status != RouteStatus::Reached
            && let Some(to) = draft.to.as_ref().and_then(|to| self.place_of(to))
        {
            let ends = preview.lines.iter().filter(|l| l.was.is_empty());
            let last = ends.filter_map(|l| l.points.last().copied().map(point));
            let last = last.min_by_key(|p| dist2(*p, to));
            let from = last.or_else(|| self.place_of(draft.from.first()?));
            items.extend(from.map(|from| line(vec![from, to], nm * 2, super::overlay::BROKEN, false)));
        }
        items
    }

    fn place_of(&self, end: &RouteEnd) -> Option<Point2> {
        match end {
            RouteEnd::Pin { path } => super::pad_center(self.replica.scenes.get(&ViewKey::Board)?, path),
            RouteEnd::Point { x_nm, y_nm } => Some(Point2::new(Nm(*x_nm), Nm(*y_nm))),
        }
    }
}
