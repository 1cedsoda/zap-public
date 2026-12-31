//! The routing tools on the canvas: the menus of how they route, the drag of copper, and what the corner of the canvas
//! says about it.

use gpui::{App, Context, Pixels, Point, SharedString, Window};
use zap_base::grid::parse_step;
use zap_base::num::{Nm, Point2};
use zap_client::Tool;
use zap_client::layout::CopperSide;
use zap_client::layout::routing::{RouteDraft, RouteSettings};
use zap_protocol::command::text as argument;
use zap_protocol::routing::{LobeShape, RouteLength, RouteMarker, RouteMode, RouteTool};
use zap_protocol::scene::{Pick, PickKind};

use super::tools::Call;
use super::{CanvasEvent, CanvasView};
use crate::kit::MenuItem;
use crate::model::commands::{CommandId, short_title};
use crate::model::{copper_side, inspector::format_nm};

use CommandId as C;

/// The word for a value nobody chose: that of the net, of the target, or the longest track.
pub const AUTO: &str = "auto";
const WIDTHS: [&str; 9] = [
    "0.1mm", "0.15mm", "0.2mm", "0.25mm", "0.3mm", "0.5mm", "0.8mm", "1mm", "2mm",
];
/// Diameter and drill.
const VIAS: [&str; 5] = [
    "0.45mm 0.2mm",
    "0.5mm 0.25mm",
    "0.6mm 0.3mm",
    "0.8mm 0.4mm",
    "1mm 0.5mm",
];
const TOLERANCES: [&str; 4] = ["0.05mm", "0.1mm", "0.2mm", "0.5mm"];

/// A length, or [`AUTO`]; `None` for what is neither.
fn length(text: &str) -> Option<Option<Nm>> {
    if text.trim() == AUTO {
        return Some(None);
    }
    parse_step(text).map(Some)
}

/// The diameter and the drill of a via, or [`AUTO`].
fn via(text: &str) -> Option<Option<(Nm, Nm)>> {
    if text.trim() == AUTO {
        return Some(None);
    }
    let mut parts = text.split_whitespace().map(parse_step);
    let (diameter, drill) = (parts.next()??, parts.next()??);
    (drill < diameter && parts.next().is_none()).then_some(Some((diameter, drill)))
}

pub(super) fn mode_name(mode: RouteMode) -> SharedString {
    match mode {
        RouteMode::Walkaround => t!("route-walkaround"),
        RouteMode::Shove => t!("route-shove"),
        RouteMode::Hug => t!("route-hug"),
        RouteMode::Highlight => t!("route-highlight"),
    }
}

fn shape_name(shape: LobeShape) -> SharedString {
    match shape {
        LobeShape::Accordion => t!("lobe-accordion"),
        LobeShape::Trombone => t!("lobe-trombone"),
        LobeShape::Sawtooth => t!("lobe-sawtooth"),
    }
}

/// What a kind of via is called in a menu.
fn kind_name(kind: &str) -> SharedString {
    match kind {
        "through" => t!("via-through"),
        "blind" => t!("via-blind"),
        "buried" => t!("via-buried"),
        "micro" => t!("via-micro"),
        other => other.to_owned().into(),
    }
}

/// The value of a setting as its button shows it.
pub(super) fn setting(command: CommandId, settings: &RouteSettings) -> Option<SharedString> {
    let or_auto = |v: Option<Nm>, auto: SharedString| v.map_or(auto, |v| format_nm(v.0).into());
    Some(match command {
        C::RouteMode => mode_name(settings.mode),
        C::RouteWidth => or_auto(settings.width, t!("route-width-auto")),
        C::ViaSize => or_auto(settings.via.map(|(d, _)| d), t!("route-via-auto")),
        C::TuneLength => or_auto(settings.length, t!("route-length-auto")),
        C::TuneTolerance => or_auto(settings.tolerance, t!("route-tolerance-auto")),
        C::TuneShape => shape_name(settings.shape),
        _ => return None,
    })
}

type Change = Box<dyn FnOnce(&mut RouteSettings)>;
/// A wait of the pointer for its preview, in session milliseconds.
#[derive(Clone, Copy)]
pub(super) struct RouteClock {
    moved: f64,
    /// The preview that shows the place, by its number.
    answer: u64,
    answered: Option<f64>,
}
impl CanvasView {
    /// Runs a command about how the tools route.
    pub(super) fn route_command(
        &mut self,
        command: CommandId,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if command == C::FlipBend {
            let on = call.on();
            self.board_edit(cx, |c| c.set_route(|s| s.flip = on.unwrap_or(!s.flip)));
            return;
        }
        let given = command
            .spec()
            .args
            .first()
            .and_then(|a| argument(&call.args, a.name));
        let kind = argument(&call.args, "kind").map(str::to_owned);
        if given.is_none() && kind.is_none() {
            return self.route_menu(command, call, window, cx);
        }
        let given = given.unwrap_or(AUTO);
        let change: Option<Change> = match command {
            C::RouteMode => {
                RouteMode::parse(given).map(|v| Box::new(move |s: &mut RouteSettings| s.mode = v) as _)
            }
            C::RouteWidth => length(given).map(|v| Box::new(move |s: &mut RouteSettings| s.width = v) as _),
            C::ViaSize => via(given).map(|v| {
                Box::new(move |s: &mut RouteSettings| {
                    (s.via, s.via_kind) = (v, kind);
                }) as _
            }),
            C::TuneLength => length(given).map(|v| Box::new(move |s: &mut RouteSettings| s.length = v) as _),
            C::TuneTolerance => {
                length(given).map(|v| Box::new(move |s: &mut RouteSettings| s.tolerance = v) as _)
            }
            C::TuneShape => {
                LobeShape::parse(given).map(|v| Box::new(move |s: &mut RouteSettings| s.shape = v) as _)
            }
            _ => None,
        };
        match change {
            Some(change) => self.board_edit(cx, |c| c.set_route(change)),
            // Not understood: the person is asked again, with an example in sight.
            None if call.by_hand => cx.emit(CanvasEvent::Value(command)),
            None => {}
        }
    }

    /// The values a setting is mostly given, and one for any other.
    fn route_menu(&mut self, command: CommandId, call: &Call, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.menu_place(call);
        let settings = self.session.read(cx).client().layout.routing.settings.clone();
        let mut items = vec![MenuItem::Header(short_title(command))];
        let Some(arg) = command.spec().args.first().map(|a| a.name) else {
            return;
        };
        let mut add = |this: &Self, label: SharedString, value: &str, now: bool, cx: &mut Context<Self>| {
            let call = Call::by_hand(Some(at)).with(arg, value);
            items.push(this.entry(label, command, call, cx).checked(now));
        };
        let lengths = |values: &'static [&'static str], now: Option<Nm>| {
            values
                .iter()
                .map(move |v| (*v, now.is_some() && parse_step(v) == now))
        };
        match command {
            C::RouteMode => {
                for mode in RouteMode::ALL {
                    add(self, mode_name(mode), mode.name(), mode == settings.mode, cx);
                }
            }
            C::TuneShape => {
                for shape in LobeShape::ALL {
                    add(self, shape_name(shape), shape.name(), shape == settings.shape, cx);
                }
            }
            C::ViaSize => {
                add(self, t!("route-via-auto"), AUTO, settings.via.is_none(), cx);
                for size in VIAS {
                    let now = settings.via.is_some() && via(size) == Some(settings.via);
                    add(self, size.replace(' ', " / ").into(), size, now, cx);
                }
            }
            _ => {
                let (auto, values, now) = match command {
                    C::RouteWidth => (t!("route-width-auto"), &WIDTHS[..], settings.width),
                    C::TuneTolerance => (t!("route-tolerance-auto"), &TOLERANCES[..], settings.tolerance),
                    _ => (t!("route-length-auto"), &[][..], settings.length),
                };
                add(self, auto, AUTO, now.is_none(), cx);
                for (value, is_now) in lengths(values, now) {
                    add(self, value.into(), value, is_now, cx);
                }
            }
        }
        if !matches!(command, C::RouteMode | C::TuneShape) {
            items.push(MenuItem::Separator);
            let this = cx.entity().downgrade();
            items.push(MenuItem::action(t!("route-other"), move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(CanvasEvent::Value(command)));
            }));
        }
        self.show_menu(items, at, window, cx);
    }

    /// The copper layers; while a line is drawn those a via leads to, each with the holes it can have.
    pub(super) fn layer_menu(&mut self, call: &Call, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.menu_place(call);
        let client = self.session.read(cx).client();
        let now = client.layout.layer;
        let draft = client.layout.routing.draft.as_ref();
        let drawn = draft.filter(|d| d.tool == RouteTool::Route && d.to.is_some());
        let changes = drawn.and_then(|d| Some(d.preview.as_deref()?.changes.clone()));
        let layers = client.copper_sides();
        let mut items = vec![MenuItem::Header(short_title(C::ActiveLayer))];
        for layer in layers {
            let name = layer.name();
            let call = Call::by_hand(Some(at)).with("layer", &name);
            let Some(changes) = changes.as_ref().filter(|_| layer != now) else {
                let entry = self.entry(copper_side(layer), C::ActiveLayer, call, cx);
                items.push(entry.checked(layer == now));
                continue;
            };
            for change in changes.iter().filter(|c| c.to == name) {
                let word =
                    |name: &str| CopperSide::parse(name).map_or_else(|| name.to_owned().into(), copper_side);
                let label = t!(
                    "layer-through-via",
                    layer = copper_side(layer),
                    kind = kind_name(&change.kind),
                    from = word(&change.span.0),
                    to = word(&change.span.1)
                );
                let call = call.clone().with("via", &change.kind);
                items.push(self.entry(label, C::ActiveLayer, call, cx));
            }
        }
        self.show_menu(items, at, window, cx);
    }

    /// The pointer goes to `at` with a routing tool in hand.
    pub(super) fn route_to(&mut self, pick: Option<&Pick>, at: Point2, cx: &mut Context<Self>) {
        let sent = self
            .session
            .update(cx, |s, cx| s.edit(cx, |c| c.route_hover(pick, at)));
        let session = self.session.read(cx);
        if self.route_clock.is_none() && session.probing() && session.client().is_routing_asked() {
            // A question that is out already is about where the pointer was: the one after it shows this place.
            let next = if sent.flatten().is_some() { 1 } else { 2 };
            let answers = session.client().layout.routing.answers;
            self.route_clock = Some(RouteClock {
                moved: session.now_ms(),
                answer: answers + next,
                answered: None,
            });
        }
    }

    /// The session changed: notes when the preview arrived that the pointer waits for.
    pub(super) fn preview_came(&mut self, cx: &Context<Self>) {
        let session = self.session.read(cx);
        if let Some(clock) = &mut self.route_clock
            && clock.answered.is_none()
            && session.client().layout.routing.answers >= clock.answer
        {
            clock.answered = Some(session.now_ms());
        }
    }
    /// A frame is drawn: says how long the pointer waited for its preview.
    pub(super) fn preview_drawn(&mut self, cx: &mut Context<Self>) {
        let Some(clock) = self.route_clock else { return };
        let session = self.session.read(cx);
        if session.client().layout.routing.draft.is_none() {
            self.route_clock = None;
        } else if let Some(answered) = clock.answered {
            let (all, answer) = (session.now_ms() - clock.moved, answered - clock.moved);
            session.probe(&format!("{{\"preview_ms\":{all:.2},\"answer_ms\":{answer:.2}}}"));
            self.route_clock = None;
        }
    }
    /// The track or via under the pointer, within 4 pixels.
    pub(super) fn copper_under(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<Pick> {
        let copper = self.copper_stood_on(position, window, cx);
        if let Some(copper) = copper.filter(|p| p.kind == PickKind::Net) {
            return Some(copper.clone());
        }
        let at = self.world(position, window, cx)?;
        let tolerance = Nm(self.plan_camera(cx)?.nm_per_pixel.0.saturating_mul(4));
        self.session.read(cx).client().copper_at(at, tolerance)
    }

    /// What a routing tool takes under the pointer: for one that draws a pad first.
    pub(super) fn route_pick(
        &self,
        tool: Tool,
        position: Point<Pixels>,
        window: &Window,
        cx: &App,
    ) -> Option<Pick> {
        let draws = matches!(tool, Tool::Route | Tool::MultiRoute);
        if let Some(copper) = self.copper_stood_on(position, window, cx).filter(|_| draws) {
            return Some(copper.clone());
        }
        let pad = draws.then(|| self.pad_at(position, window, cx)).flatten();
        pad.or_else(|| self.copper_under(position, window, cx))
    }
    /// The drag tool takes hold of the copper under the pointer.
    pub(super) fn grab_copper(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pick = self.copper_under(position, window, cx);
        let Some(at) = self.world(position, window, cx) else {
            return false;
        };
        let grabbed = self
            .session
            .update(cx, |s, _| s.client_mut().route_grab(pick.as_ref(), at));
        self.changed(cx);
        grabbed
    }
}

/// `scl 41.2 mm of 42 mm`.
fn length_text(length: &RouteLength) -> String {
    // A hundredth of a millimetre is what a person reads while dragging.
    let rough = |nm: i64| format_nm((nm + 5_000).div_euclid(10_000) * 10_000);
    let now = rough(length.length_nm);
    match length.target_nm {
        Some(target) => t!(
            "route-length-of",
            track = length.track.as_str(),
            length = now,
            target = rough(target)
        )
        .to_string(),
        None => t!("route-length", track = length.track.as_str(), length = now).to_string(),
    }
}

/// What the routing tool in hand expects, or what the copper being drawn would be, line by line.
pub(super) fn hint(client: &zap_client::Client<crate::Link>, tool: RouteTool) -> Vec<SharedString> {
    let layout = &client.layout;
    let layer = copper_side(layout.layer);
    let mode = mode_name(layout.routing.settings.mode);
    let message = layout.message.as_ref().map(crate::model::layout_message);
    let Some(draft) = &layout.routing.draft else {
        let start = match tool {
            RouteTool::Route => t!("hint-track-start", layer = layer, mode = mode),
            RouteTool::MultiRoute => t!("hint-bundle-start", layer = layer, mode = mode),
            RouteTool::Drag => t!("hint-drag-start", mode = mode),
            RouteTool::Tune => t!("hint-tune-start"),
            RouteTool::Gloss => t!("hint-gloss-start"),
        };
        return [Some(start), Some(copper_keys(tool.into())), message]
            .into_iter()
            .flatten()
            .collect();
    };
    let mut lines = vec![SharedString::from(doing(draft, layer, mode))];
    if tool != RouteTool::Drag && draft.legs.is_empty() {
        lines.push(copper_keys(tool.into()));
    }
    lines.extend(found(draft).into_iter().map(SharedString::from));
    lines.extend(message);
    lines
}

/// What the keys do with the copper they find.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Taking {
    Select,
    Click,
    Hold,
}

impl From<RouteTool> for Taking {
    fn from(tool: RouteTool) -> Taking {
        match tool {
            RouteTool::Drag => Taking::Hold,
            RouteTool::Route | RouteTool::MultiRoute | RouteTool::Tune | RouteTool::Gloss => Taking::Click,
        }
    }
}

/// The keys that go from copper to copper, and the ones that take it.
pub(super) fn copper_keys(taking: Taking) -> SharedString {
    let key = |command: CommandId| command.canvas_keys().unwrap_or_default();
    let take = match taking {
        Taking::Select => t!("hint-copper-select"),
        Taking::Click => t!("hint-copper-click"),
        Taking::Hold => t!("hint-copper-hold"),
    };
    t!(
        "hint-copper",
        track = key(C::NextTrack),
        net = key(C::NextNet),
        pad = key(C::NextPad),
        name = key(C::GoToCopper),
        take = take
    )
}

fn doing(draft: &RouteDraft, layer: SharedString, mode: SharedString) -> String {
    let nets: Vec<&str> = draft
        .names
        .iter()
        .chain(&draft.nets)
        .map(String::as_str)
        .collect();
    let nets = nets.join(", ");
    let preview = draft.preview.as_deref();
    let mm = |v: Option<i64>| v.filter(|v| *v > 0).map_or("…".to_owned(), format_nm);
    let clearance = mm(preview.map(|p| p.clearance_nm));
    match draft.tool {
        RouteTool::Route => t!(
            "hint-track",
            net = nets,
            layer = layer,
            width = mm(preview.map(|p| p.width_nm)),
            clearance = clearance,
            mode = mode
        ),
        RouteTool::MultiRoute => t!("hint-bundle", nets = nets, layer = layer, mode = mode),
        RouteTool::Drag => t!("hint-drag", net = nets, clearance = clearance, mode = mode),
        RouteTool::Tune => t!("hint-tune", nets = nets),
        RouteTool::Gloss => t!("hint-gloss", nets = nets),
    }
    .to_string()
}

/// What the preview says: lengths, and what the router no longer lays.
fn found(draft: &RouteDraft) -> Vec<String> {
    use zap_protocol::routing::RouteStatus;
    let mut parts: Vec<String> = Vec::new();
    let Some(preview) = draft.preview.as_deref() else {
        return parts;
    };
    if preview.status == RouteStatus::Blocked && preview.error.is_none() {
        parts.push(t!("route-blocked").to_string());
    }
    if preview.fell_back {
        parts.push(t!("route-fell-back").to_string());
    }
    if !preview.lengths.is_empty() {
        parts.push(
            preview
                .lengths
                .iter()
                .map(length_text)
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    if !preview.automatic.is_empty() {
        parts.push(t!("route-proposal", nets = preview.automatic.join(", ")).to_string());
    }
    parts
}

/// How many rules are broken, and the first of them.
pub(super) fn marker_text(markers: &[RouteMarker]) -> Option<SharedString> {
    let first = markers.iter().find(|m| m.is_error).or(markers.first())?;
    Some(t!(
        "route-marker",
        count = markers.len(),
        message = first.message.as_str()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_read_with_their_units() {
        assert_eq!(length("auto"), Some(None));
        assert_eq!(length("0.25mm"), Some(Some(Nm(250_000))));
        assert_eq!(length("wide"), None);
        assert_eq!(via("0.6mm 0.3mm"), Some(Some((Nm(600_000), Nm(300_000)))));
        assert_eq!(via("0.3mm 0.6mm"), None);
        assert_eq!(via("0.6mm"), None);
        for size in VIAS {
            assert!(via(size).is_some_and(|v| v.is_some()), "{size}");
        }
        for text in WIDTHS.iter().chain(&TOLERANCES) {
            assert!(parse_step(text).is_some(), "{text}");
        }
    }
}
