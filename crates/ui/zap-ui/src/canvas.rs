//! A canvas: one view of the design (a schematic sheet, the board in 2D or 3D) drawn by `zap_scene::render` on
//! GPUI's own wgpu device (the fork's embedder hook) into a texture GPUI
//! composites. Pan, zoom, hover and picking answer from the local replica (2D) or the GPU pick buffer
//! (3D); dragging a placed part (several when they are selected) is previewed by zap-client and sent as
//! `place` operations when the pointer is released.
//!
//! A toolbar along the top and a palette down the left edge offer the tools of the view ([`tools`]); their keys
//! work while the canvas has the focus. Shift-click adds to the selection.
//!
//! In 2D the canvas has rulers along its top and left edge ([`rulers`]); a drag out of one makes a guide
//! line. What a tool puts down snaps to the guides and to the view's snap step (`zap_client::grid`), set in
//! the canvas's toolbar.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use crate::i18n::Text;
use crate::kit::{Label, LabelSize, LoadingState, color, theme};
use gpui::AppContext as _;
use gpui::StatefulInteractiveElement as _;
use gpui::{
    App, Bounds, Context, DevicePixels, Entity, EventEmitter, ExternalTexture, FocusHandle,
    InteractiveElement, IntoElement, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, ParentElement, Pixels, Point, Render, ScrollEvent, SharedString, Styled, Subscription, Window,
    actions, canvas, div, prelude::FluentBuilder as _, px, surface,
};
use gpui_renderer_wgpu::{WgpuEmbedding, external_texture, wgpu};
use zap_base::color::Rgba;
use zap_base::diag::Location;
use zap_base::num::{Nm, Point2};
use zap_client::grid::GuideAxis;
use zap_client::layout::overlay::Broken;
use zap_client::layout::routing::route_tool;
use zap_client::source::Made;
use zap_client::{Tool, Viewport as ClientViewport};
use zap_protocol::ViewKey;
use zap_protocol::compare::Look;
use zap_protocol::scene::{DragPreview, Pick, PickKind, Provenance};
use zap_scene::render::{PickRequest, Renderer, Viewport};
use zap_scene::{Camera, LayerId, OrbitCamera, PickId, PlanCamera, Scene};

use crate::kit::{Range, Slider, SliderEvent};
use crate::model::commands::CommandId;
use crate::model::overlay;
use crate::model::{Selected, orbit, probe, within};
use crate::session::Session;

mod current;
mod focus;
mod keyboard;
mod layers;
mod measure;
mod routing;
mod rulers;
mod source;
mod swaps;
mod tools;

pub use tools::Call;
pub(crate) use tools::button_width;

actions!(zap_canvas, [FinishZone, OpenContextMenu]);

/// A key of the canvas: what it does is the command of the registry with this canvas key in the view shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = zap_canvas, no_json)]
struct CanvasKey(&'static str);

/// The key context of a focused canvas: its single-letter keys never reach text inputs.
pub const CONTEXT: &str = "ZapCanvas";

pub(crate) fn bind_keys(cx: &mut App) {
    keyboard::bind_keys(cx);
    let c = Some(CONTEXT);
    let keys: BTreeSet<&'static str> = CommandId::ALL
        .into_iter()
        .filter_map(CommandId::canvas_keys)
        .collect();
    cx.bind_keys(
        keys.into_iter()
            .map(|key| KeyBinding::new(key, CanvasKey(key), c)),
    );
    cx.bind_keys([
        // The menu key of Windows keyboards, and shift-F10 everywhere: the canvas's context menu.
        KeyBinding::new("shift-f10", OpenContextMenu, c),
        KeyBinding::new("menu", OpenContextMenu, c),
        // What a Mac calls delete.
        KeyBinding::new("backspace", CanvasKey("delete"), c),
    ]);
}

/// What the canvas asks the workspace for (dialogs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CanvasEvent {
    /// Run a command that is not the canvas's own, or that this person may not run (the workspace says so).
    Run(CommandId),
    /// Show this sheet (`""` the root's).
    Sheet(String),
    /// Ask for a new name of the instance or declared net.
    Rename(String),
    /// Ask for a name of the net.
    NameNet(String),
    /// Ask how the net's labels are drawn.
    Label(String),
    /// Ask for the net of the zone just drawn (the selected net, if any, as the suggestion).
    ZoneNet(Option<String>),
    /// Ask for the value of a setting of the tools: the command's first argument.
    Value(CommandId),
    /// Tell the person this, in passing.
    Say(SharedString),
    /// Ask for a net or a pad of the board, to put the crosshair on it.
    Copper,
    /// Show the statement in the code: in a pane beside the canvas, opened if need be, or only where code is
    /// on screen already, with the keyboard left on the canvas.
    Source { at: Location, beside: bool },
    /// The source of the selection was asked for, and this view shows nothing of it.
    NoSource,
    /// The grid settings or the guides changed: they are part of the saved arrangement.
    Arranged,
}

/// A pick on its way from the renderer (3D), and what it is for.
struct Picking {
    request: PickRequest,
    /// A shift-click adds to the selection.
    shift: bool,
    /// A double click makes the focus stay.
    stick: bool,
    /// An alt-click opens the source.
    alt: bool,
    /// A right click opens the context menu here.
    menu: Option<Point<Pixels>>,
}

/// What to do once the server said what made something.
#[derive(Clone, Copy, Debug, PartialEq)]
enum OnceMade {
    /// Show the statement in the code; `asked` when a person wants to hear that there is none.
    Show { beside: bool, asked: bool },
    /// Open the context menu here, with the statements in it.
    Menu(Point<Pixels>),
}

/// What is shown around a thing at least when it is looked at ([`CanvasView::look_at`]).
const AROUND: Nm = Nm(4_000_000);
/// How wide what a tool says may get, in pixels.
const NOTE_WIDTH: f32 = 720.;
/// How the canvas looks at its view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Plan,
    Orbit,
}

/// `zap_scene::render` on the window's device and the texture it draws into.
struct Gpu {
    renderer: Renderer,
    device: wgpu::Device,
    target: Option<(wgpu::Texture, ExternalTexture, Viewport)>,
}

/// What a pointer press started.
#[derive(Clone, Copy, Debug)]
enum Gesture {
    Pan {
        last: Point<Pixels>,
        moved: f32,
    },
    Orbit {
        last: Point<Pixels>,
        moved: f32,
    },
    /// Dragging a placed part; `from` is the world point where it was grabbed.
    Part {
        from: Point2,
        moved: f32,
    },
    /// Dragging the guide line `index` of the view.
    Guide {
        index: usize,
    },
    /// Dragging copper with the drag tool, others giving way.
    Copper {
        moved: bool,
    },
    /// Dragging a track node (the board's select tool).
    Node {
        moved: f32,
    },
    /// Drawing the frame around what is to be selected.
    Frame {
        from: Point<Pixels>,
        to: Point<Pixels>,
    },
    /// Drawing a zone: a press, then a drag for a rectangle (a click adds a polygon corner).
    Zone {
        last: Point<Pixels>,
        moved: f32,
    },
}

/// The parts that follow the pointer, and what the rulers show of the selection.
struct Dragged {
    preview: DragPreview,
    selected: BTreeSet<PickId>,
    /// The box around what is selected and stays.
    still: Option<(Point2, Point2)>,
}

pub struct CanvasView {
    session: Entity<Session>,
    view: ViewKey,
    /// With a probe: how long the pointer waits for its preview.
    route_clock: Option<routing::RouteClock>,
    /// When this frame's render began (session milliseconds), for the probe's frame lines.
    render_started: f64,
    /// When the renderer had this frame's scene; what follows is the adapter, a processor on a machine without a GPU.
    prepared: f64,
    /// What a probe says of `scene` with this tolerance: finding it goes over the scene for every name.
    anchors: Option<(Nm, Vec<probe::Anchor>)>,
    mode: Mode,
    focus: FocusHandle,
    orbit: Option<OrbitCamera>,
    /// The 3D camera as it was fitted to the flat layers, and the side it looks from: while nobody has moved it, it is
    /// fitted again when the bodies arrive.
    flat_fit: Option<(OrbitCamera, Option<String>)>,
    gpu: Option<Gpu>,
    /// Canvas bounds of the last prepaint, in logical pixels.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    viewport: Viewport,
    /// Device pixels per logical pixel, as last drawn.
    ratio: f32,
    scene: Option<Scene>,
    /// The parts being dragged, taken out of `scene`.
    dragged: Option<Dragged>,
    /// The box that was looked at last ([`CanvasView::look_at`]).
    framed: Option<(Point2, Point2)>,
    /// The box around the selection, for the rulers.
    extent: Option<(Point2, Point2)>,
    /// The pointer over the canvas or its rulers.
    pointer: Option<Point<Pixels>>,
    /// The scene must be rebuilt (replica, selection, hover or drag changed).
    stale: bool,
    /// What the edit in hand would break, as the scene shows it.
    broken: Option<Broken>,
    /// The appearance the scene was coloured for; a theme switch rebuilds it.
    appearance: Option<crate::theme::Appearance>,
    /// The renderer needs the scene again.
    unprepared: bool,
    /// The texture must be redrawn.
    dirty: bool,
    last_camera: Option<Camera>,
    gesture: Option<Gesture>,
    hover: Option<Pick>,
    /// Which sheet the last click was on: the view's own, or one drawn open there. A net has one name on all of them.
    clicked: Option<ViewKey>,
    pick: Option<Picking>,
    /// The question what made something, and what its answer is for.
    asked_source: Option<(zap_protocol::RequestId, OnceMade)>,
    /// What a tool or a rule laid, and the last click was on, with what that click selected: another selection is about
    /// something else.
    by_tool: Option<(Option<Selected>, Provenance)>,
    swaps: Option<swaps::Swaps>,
    /// A context menu that has what it waited for, to open with the next frame.
    menu_ready: Option<(Point<Pixels>, Option<Provenance>)>,
    /// The open context menu (right-click, shift-F10): it has the keyboard focus while open.
    context: Option<(Entity<crate::kit::Menu>, Point<Pixels>, gpui::Subscription)>,
    /// The scale the measurements over the scene are drawn for, while there are any.
    measured_at: Option<Nm>,
    status: Text,
    /// Texture redraws so far (the probe says them: whether the canvas is live).
    draws: u64,
    /// The replica revision the scene was built from.
    scene_revision: zap_protocol::Revision,
    /// The scene had nothing to draw when last built.
    empty: bool,
    /// A part was put down by a click: the camera stays where the user placed it (no fit).
    placed_by_hand: bool,
    crosshair: keyboard::Crosshair,
    /// The bounds of the toolbar as last laid out, and the handle its controls are inside of.
    bar: Rc<Cell<Bounds<Pixels>>>,
    bar_focus: FocusHandle,
    /// The schematic's sheets (`""` the root).
    sheets: Vec<String>,
    /// In 3D: the axis the board is cut across and where along it, in percent.
    cut: Option<(usize, i64)>,
    /// The cut in the coordinates of the scene.
    section: Option<zap_scene::Section>,
    /// In 3D: how far layers and parts stand apart, in percent.
    apart: Option<i64>,
    cut_slider: Entity<Slider>,
    apart_slider: Entity<Slider>,
    /// The block that is being opened: once the scene has it open, it is brought into sight.
    opening: Option<String>,
    /// The side the 3D camera goes to once there is a scene.
    eye: Option<String>,
    /// The axis whose section the 3D camera then goes round to.
    face: Option<usize>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CanvasEvent> for CanvasView {}

impl CanvasView {
    pub fn new(session: Entity<Session>, view: ViewKey, cx: &mut Context<Self>) -> CanvasView {
        let observe = cx.observe(&session, |this, _, cx| {
            this.preview_came(cx);
            this.stale = true;
            cx.notify();
        });
        let answers = cx.subscribe(&session, |this, _, event, cx| {
            this.source_event(event, cx);
            this.swaps_event(event, cx);
        });
        let slider = |name, cx: &mut Context<Self>| {
            cx.new(|cx| {
                Slider::new(50.0, Range::new(0.0, 100.0, 1.0), cx)
                    .name(Text::of(name))
                    .decimals(0)
            })
        };
        let (cut_slider, apart_slider) = (slider("tools-section", cx), slider("tools-explode", cx));
        let cut = cx.subscribe(&cut_slider, |this, _, SliderEvent::Changed(percent), cx| {
            if let Some((axis, _)) = this.cut.filter(|(_, now)| *now != *percent as i64) {
                this.cut_open(Some((axis, *percent as i64)), cx);
            }
        });
        let apart = cx.subscribe(&apart_slider, |this, _, SliderEvent::Changed(percent), cx| {
            if this.apart.is_some_and(|now| now != *percent as i64) {
                this.pull_apart(Some(*percent as i64), cx);
            }
        });
        CanvasView {
            session,
            view,
            mode: Mode::Plan,
            route_clock: None,
            render_started: 0.0,
            prepared: 0.0,
            anchors: None,
            // A tab stop: Tab and F6 reach the canvas, and its keys work without a click first.
            focus: cx.focus_handle().tab_stop(true),
            orbit: None,
            flat_fit: None,
            gpu: None,
            bounds: Rc::new(Cell::new(Bounds::default())),
            viewport: Viewport::new(0, 0),
            ratio: 1.0,
            scene: None,
            dragged: None,
            framed: None,
            extent: None,
            pointer: None,
            stale: true,
            broken: None,
            appearance: None,
            unprepared: true,
            dirty: true,
            last_camera: None,
            gesture: None,
            hover: None,
            clicked: None,
            pick: None,
            asked_source: None,
            by_tool: None,
            swaps: None,
            menu_ready: None,
            context: None,
            measured_at: None,
            status: Text::of("canvas-waiting"),
            draws: 0,
            scene_revision: zap_protocol::Revision::default(),
            empty: false,
            placed_by_hand: false,
            crosshair: keyboard::Crosshair::default(),
            bar: Rc::new(Cell::new(Bounds::default())),
            bar_focus: cx.focus_handle(),
            sheets: Vec::new(),
            cut: None,
            section: None,
            apart: None,
            opening: None,
            cut_slider,
            apart_slider,
            eye: None,
            face: None,
            _subscriptions: vec![observe, answers, cut, apart],
        }
    }

    pub fn view(&self) -> &ViewKey {
        &self.view
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The sheet that an edit of `selected` goes to: that of an open block where it stands on one.
    pub fn sheet_of(&self, selected: &Selected, cx: &App) -> ViewKey {
        let client = self.session.read(cx).client();
        match selected {
            Selected::Instance(path) => client.sheet_of(&self.view, path),
            _ => self.clicked.clone().unwrap_or_else(|| self.view.clone()),
        }
    }

    /// Draws the selected block open in place, or closed again.
    pub(super) fn expand(&mut self, on: Option<bool>, cx: &mut Context<Self>) {
        let Some(Selected::Instance(path)) = self.session.read(cx).selected().cloned() else {
            return;
        };
        let view = self.view.clone();
        let is_open = self.has_open(&path, cx);
        self.opening = on.unwrap_or(!is_open).then(|| path.clone());
        self.session
            .update(cx, |s, cx| s.edit(cx, |c| c.expand(&view, &path, on)));
        self.changed(cx);
    }
    fn is_schematic(&self) -> bool {
        matches!(self.view, ViewKey::Schematic { .. })
    }

    fn is_board(&self) -> bool {
        self.view == ViewKey::Board
    }

    /// Runs a board gesture on the client (flip, lock, align, layer switch, ..).
    pub fn board_edit<T>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut zap_client::Client<crate::Link>) -> Result<T, zap_client::ConnectionError>,
    ) {
        if !self.is_board() {
            return;
        }
        self.session.update(cx, |s, cx| s.edit(cx, f));
        self.changed(cx);
    }

    /// Whether the zone being drawn has the corners it needs.
    fn zone_ready(&self, cx: &App) -> bool {
        let zone = &self.session.read(cx).client().layout.zone;
        zone.as_ref().is_some_and(|z| z.rect || z.points.len() >= 3)
    }

    /// Ends a polygon zone (enter): asks the workspace for its net.
    fn finish_zone(&mut self, cx: &mut Context<Self>) {
        if self.zone_ready(cx) {
            cx.emit(CanvasEvent::ZoneNet(self.selected_net(cx)));
        }
    }

    /// `route(<net>)` for the selected net (`route(all)` without one).
    pub fn route_net_auto(&mut self, cx: &mut Context<Self>) {
        let net = self.selected_net(cx);
        self.board_edit(cx, |c| c.route_net_auto(net.as_deref(), None, None));
    }

    fn selected_net(&self, cx: &App) -> Option<String> {
        match self.session.read(cx).selected() {
            Some(Selected::Net(net)) => Some(net.clone()),
            _ => None,
        }
    }

    /// The pad under the pointer on the board (before the part's body drawn over it).
    fn pad_at(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<Pick> {
        let world = self.world(position, window, cx)?;
        let camera = self.plan_camera(cx)?;
        let session = self.session.read(cx);
        let snapshot = session.client().replica().scenes.get(&self.view)?;
        zap_client::view::pick_kind_at(
            snapshot,
            world,
            Nm(camera.nm_per_pixel.0.saturating_mul(3)),
            &[PickKind::Pad],
            session.client().view.shown(&self.view, self.front(cx)),
        )
    }

    /// Whether it is only looked at.
    fn is_picture(&self) -> bool {
        matches!(self.view, ViewKey::File { .. } | ViewKey::Diff { .. })
    }
    /// The canvas's focus handle: focused, its tool keys work.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn tool(&self, cx: &App) -> Tool {
        // The tools change the design; a picture is only looked at.
        match self.session.read(cx).client().view.tool {
            Tool::Measure => Tool::Measure,
            _ if self.is_picture() => Tool::Select,
            tool => tool,
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        cx.notify();
    }

    /// Opens the context menu at `position` (window pixels) with what fits the view and the selection;
    /// it takes the keyboard focus (Up/Down, Enter, Escape) and gives it back to the canvas when it closes.
    fn open_context(
        &mut self,
        position: Point<Pixels>,
        made: Option<Provenance>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::kit::MenuItem;
        use zap_protocol::command::View;
        let groups: &[&[CommandId]] = match self.tool_view() {
            View::Schematic => &[
                &[
                    CommandId::Rename,
                    CommandId::RotateSelection,
                    CommandId::MirrorSelection,
                    CommandId::ExpandBlock,
                    CommandId::DeleteSelection,
                    CommandId::NameNet,
                    CommandId::LabelNet,
                    CommandId::Probe,
                ],
                &[
                    CommandId::FocusSelection,
                    CommandId::FindSimilar,
                    CommandId::EditParts,
                    CommandId::ChoosePart,
                ],
                &[CommandId::WireTool, CommandId::InsertPart],
                &[CommandId::SymbolStyle, CommandId::GenerateDocumentation],
            ],
            View::Board | View::Board3d => &[
                &[
                    CommandId::RotateParts,
                    CommandId::FlipSide,
                    CommandId::ToggleLock,
                    CommandId::DeleteSelection,
                    CommandId::SetModel,
                    CommandId::MoveToModule,
                    CommandId::SwapPins,
                ],
                &[
                    CommandId::FocusSelection,
                    CommandId::FindSimilar,
                    CommandId::EditParts,
                    CommandId::ChoosePart,
                ],
                &[
                    CommandId::RouteTool,
                    CommandId::DragTool,
                    CommandId::TuneTool,
                    CommandId::GlossTool,
                ],
                &[CommandId::GenerateDocumentation],
            ],
            View::Code | View::Image | View::Other => &[],
        };
        let state = self.tool_state(cx);
        let mut items = made.map_or_else(Vec::new, |made| self.source_items(&made, cx));
        for group in groups.iter().chain([&[CommandId::Fit].as_slice()]) {
            if !items.is_empty() {
                items.push(MenuItem::Separator);
            }
            items.extend(group.iter().map(|c| self.command_item(*c, &state, position, cx)));
        }
        self.show_menu(items, position, window, cx);
    }

    /// Opens a menu of `items` at `position`; it takes the keyboard focus and gives it back to the canvas.
    fn show_menu(
        &mut self,
        items: Vec<crate::kit::MenuItem>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::kit::{Menu, MenuEvent};
        use gpui::{AppContext as _, Focusable as _};
        let menu = cx.new(|cx| Menu::new(items, cx));
        let subscription = cx.subscribe_in(&menu, window, |this, menu, _: &MenuEvent, window, cx| {
            this.context = None;
            // The chosen item may have moved the keyboard into a dialog.
            if menu.read(cx).focus_handle(cx).is_focused(window) {
                this.focus.focus(window, cx);
            }
            cx.notify();
        });
        crate::kit::focus_when_shown(&menu.read(cx).focus_handle(cx), window, cx);
        self.context = Some((menu, position, subscription));
        cx.notify();
    }

    /// Back to selecting (dropping a wire being drawn first).
    pub fn select_tool(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            s.edit(cx, |c| {
                c.cancel();
                Ok(())
            })
        });
        self.changed(cx);
    }

    /// Turns the selected symbols (or parts) a quarter.
    pub fn rotate(&mut self, cx: &mut Context<Self>) {
        if self.is_picture() {
            return;
        }
        let view = self.view.clone();
        self.session
            .update(cx, |s, cx| s.edit(cx, |c| c.rotate_selection(&view)));
        self.changed(cx);
    }

    /// Mirrors the selected symbols left to right (schematic only).
    pub fn mirror(&mut self, cx: &mut Context<Self>) {
        if self.is_picture() {
            return;
        }
        let view = self.view.clone();
        self.session
            .update(cx, |s, cx| s.edit(cx, |c| c.mirror_selection(&view)));
        self.changed(cx);
    }
    /// Removes the selection: on the board a selected track, or the stated tracks of a selected net; else the
    /// selected instances.
    pub fn delete(&mut self, cx: &mut Context<Self>) {
        if self.is_picture() {
            return;
        }
        if let (true, Some(Selected::Track(track))) =
            (self.is_board(), self.session.read(cx).selected().cloned())
        {
            self.board_edit(cx, |c| c.remove_track(&track));
            self.session.update(cx, |s, cx| s.select(None, cx));
            return;
        }
        if let (true, Some(net)) = (self.is_board(), self.selected_net(cx)) {
            self.session
                .update(cx, |s, cx| s.edit(cx, |c| c.remove_tracks_of(&net)));
            self.changed(cx);
            return;
        }
        self.session.update(cx, |s, cx| {
            let view = self.view.clone();
            s.edit(cx, |c| c.delete_selection(&view));
            s.sync_selection(cx);
        });
        self.changed(cx);
    }

    fn has_open(&self, path: &str, cx: &App) -> bool {
        let scenes = &self.session.read(cx).client().replica().scenes;
        let scene = scenes.get(&self.view);
        scene.is_some_and(|scene| scene.header.open.iter().any(|open| open.sheet == path))
    }

    /// Shows everything when the block just opened reaches beyond the canvas.
    fn show_opened(&mut self, cx: &mut Context<Self>) {
        let is_open = self.opening.as_ref().is_some_and(|path| self.has_open(path, cx));
        if let Some(path) = self.opening.take_if(|_| is_open) {
            self.bring_into_sight(&path, cx);
        }
    }
    /// What stands elsewhere than its stated position says, because an open block needs the room.
    fn moved_note(&self, cx: &App) -> Option<SharedString> {
        let session = self.session.read(cx);
        let moved = &session.client().replica().scenes.get(&self.view)?.header.moved;
        const NAMED: usize = 4;
        let names = moved.iter().take(NAMED).map(String::as_str).collect::<Vec<_>>();
        match moved.len() {
            0 => None,
            n if n > NAMED => Some(t!("moved-aside-more", names = names.join(", "), more = n - NAMED)),
            _ => Some(t!("moved-aside", names = names.join(", "))),
        }
    }
    /// Marks the pin under the pointer `nc`.
    pub fn mark_nc(&mut self, cx: &mut Context<Self>) {
        let Some(pin) = self
            .hover
            .as_ref()
            .filter(|p| p.kind == PickKind::Pin)
            .map(|p| p.name.clone())
        else {
            return;
        };
        let view = self.view.clone();
        self.session
            .update(cx, |s, cx| s.edit(cx, |c| c.mark_nc(&view, &pin)));
    }

    fn rename_selection(&mut self, cx: &mut Context<Self>) {
        let selected = self.session.read(cx).selected().cloned();
        match selected {
            Some(Selected::Instance(path)) => cx.emit(CanvasEvent::Rename(path)),
            Some(Selected::Net(net)) => cx.emit(CanvasEvent::NameNet(net)),
            _ => {}
        }
    }

    fn name_net(&mut self, cx: &mut Context<Self>) {
        let net = match self.session.read(cx).selected() {
            Some(Selected::Net(net)) => Some(net.clone()),
            _ => self
                .hover
                .as_ref()
                .filter(|p| p.kind == PickKind::Net)
                .map(|p| p.name.clone()),
        };
        if let Some(net) = net {
            cx.emit(CanvasEvent::NameNet(net));
        }
    }

    /// Shows the board in 2D or 3D; other views have no bodies. Until those are here, 3D shows the flat layers.
    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.mode == mode || !self.is_board() {
            return;
        }
        if mode == Mode::Orbit {
            self.session.update(cx, |s, cx| {
                s.want_solids(cx);
                s.probe(&format!("{{\"to_3d\":{{\"at_ms\":{:.1}}}}}", s.now_ms()));
            });
        }
        self.mode = mode;
        self.hover = None;
        self.stale = true;
        self.dirty = true;
        cx.notify();
    }

    /// Shows the part that a model is tried on from close by, in 3D.
    pub fn show_fit(&mut self, cx: &mut Context<Self>) {
        self.set_mode(Mode::Orbit, cx);
        let session = self.session.read(cx);
        let snapshot = session.client().replica().scenes.get(&self.view);
        if let (Some(fit), Some(snapshot)) = (session.fit(), snapshot) {
            self.orbit = Some(fit.camera(&snapshot.to_scene(), snapshot));
        }
        self.dirty = true;
        cx.notify();
    }
    /// Shows another view of the same kind (another schematic sheet).
    pub fn set_view(&mut self, view: ViewKey, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.view = view;
        self.framed = None;
        self.hover = None;
        self.clicked = None;
        self.scene = None;
        self.stale = true;
        self.dirty = true;
        cx.notify();
    }

    /// Fits the camera to everything in view.
    pub fn fit(&mut self, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Plan => self.fit_plan(cx),
            Mode::Orbit => self.orbit = self.scene.as_ref().map(orbit::fit),
        }
        self.dirty = true;
        cx.notify();
    }

    /// Puts the box from `min` to `max` in the middle, with what is around it.
    pub fn look_at(&mut self, min: Point2, max: Point2, cx: &mut Context<Self>) {
        let ClientViewport { width, height } = self.client_viewport();
        // Before the first frame the canvas has no size.
        let (width, height) = if width == 0 || height == 0 {
            (1000, 700)
        } else {
            (width, height)
        };
        let span = (max.x.0 - min.x.0).max(max.y.0 - min.y.0).max(AROUND.0);
        let wider =
            |p: Point2, by: i64| Point2::new(Nm(p.x.0.saturating_add(by)), Nm(p.y.0.saturating_add(by)));
        let camera = PlanCamera::fit(wider(min, -span), wider(max, span), width, height);
        let view = self.view.clone();
        self.session
            .update(cx, |s, _| s.client_mut().view.look(&view, camera));
        self.framed = Some((min, max));
        self.stale = true;
        self.dirty = true;
        cx.notify();
    }
    /// Shows everything beside the tool palette.
    fn fit_plan(&mut self, cx: &mut Context<Self>) {
        let mut viewport = self.client_viewport();
        let covered = self.palette_room(cx) * self.ratio;
        // In a small pane the drawing needs the room more.
        let covered = if covered * 4.0 < viewport.width as f32 {
            covered as u32
        } else {
            0
        };
        viewport.width -= covered;
        let view = self.view.clone();
        self.session.update(cx, |s, _| {
            let client = s.client_mut();
            if let Some(snapshot) = client.replica().scenes.get(&view).cloned() {
                client.view.fit(&view, &snapshot, viewport);
                client.view.pan(&view, i64::from(covered / 2), 0);
            }
        });
    }

    fn client_viewport(&self) -> ClientViewport {
        ClientViewport {
            width: self.viewport.width,
            height: self.viewport.height,
        }
    }

    /// The device pixels the canvas covers, as GPUI places its texture: each edge on the nearest pixel. A
    /// texture of any other size would be scaled, and every line in it blurred.
    fn device_bounds(&self, window: &Window) -> Bounds<f32> {
        let scale = window.scale_factor();
        let b = self.bounds.get();
        let edge = |v: Pixels| (f32::from(v) * scale).round();
        Bounds::from_corners(
            gpui::point(edge(b.left()), edge(b.top())),
            gpui::point(edge(b.right()), edge(b.bottom())),
        )
    }

    fn update_viewport(&mut self, window: &Window) {
        let size = self.device_bounds(window).size;
        let viewport = Viewport::new(size.width.max(0.0) as u32, size.height.max(0.0) as u32);
        let ratio = window.scale_factor();
        if viewport != self.viewport || (ratio - self.ratio).abs() > f32::EPSILON {
            self.viewport = viewport;
            self.ratio = ratio;
            self.dirty = true;
        }
    }
    /// The scene as drawn: the client's plus the highlights, with what is dragged taken out to follow the pointer.
    fn rebuild_scene(&mut self, cx: &mut Context<Self>) {
        self.stale = false;
        self.dragged = None;
        self.anchors = None;
        let t = theme(cx);
        let session = self.session.read(cx);
        let client = session.client();
        let Some(snapshot) = client.replica().scenes.get(&self.view) else {
            self.scene = None;
            return;
        };
        let Some(mut scene) = client.still_scene(&self.view) else {
            self.scene = None;
            return;
        };
        // Sheets arrive in the light palette; they are shown in the app's appearance, on the canvas
        // colour of the theme, so a dark app has a dark sheet.
        let is_sheet = matches!(
            self.view,
            ViewKey::Schematic { .. } | ViewKey::Diff { sheet: Some(_), .. }
        );
        if is_sheet {
            zap_scene::schematic::recolor(&mut scene, sheet_theme(&t));
        }
        if let (Mode::Orbit, Some(percent)) = (self.mode, self.apart) {
            zap_scene::explode(&mut scene, percent);
        }
        self.scene_revision = client.replica().revision;
        self.empty = snapshot
            .layers
            .iter()
            .all(|l| l.groups.iter().all(|g| g.items.is_empty()));
        // The colours of a comparison say what changed: a frame shows what is looked at, and nothing is painted over.
        if matches!(self.view, ViewKey::Diff { .. }) {
            if let Some((min, max)) = self.framed {
                overlay::frame(&mut scene, min, max, scene_color(t.colors.accent));
            }
        } else {
            self.dress(&mut scene, cx);
        }
        if let (Some(fit), ViewKey::Board) = (session.fit(), &self.view) {
            fit.show(&mut scene, snapshot);
        }
        if let Some(map) = self.current_map(cx) {
            map.show(&mut scene);
        }
        if let (Some(Selected::Track(name)), Some(layout), true) = (
            session.selected(),
            client.layout.info.as_ref(),
            self.view == ViewKey::Board,
        ) {
            crate::model::tracks::highlight(
                &mut scene,
                layout,
                name,
                overlay::with_alpha(scene_color(t.colors.accent), 200),
            );
        }
        let selection: Vec<String> = client.view.selection.iter().cloned().collect();
        let selected = overlay::picks_of(snapshot, &selection);
        scene.grid = self.scene_grid(cx);
        self.section = self.section_of(&scene);
        self.extent = overlay::extent_of(scene.layers.values(), &selected);
        if let Some(preview) = client.drag_preview(&self.view, &mut scene) {
            let moving: BTreeSet<LayerId> = preview.lifted().layers().collect();
            let still = scene.layers.iter().filter(|(id, _)| !moving.contains(id));
            self.dragged = Some(Dragged {
                still: overlay::extent_of(still.map(|(_, layer)| layer), &selected),
                selected,
                preview,
            });
        }
        let by = client.drag_offset();
        self.draw_measurements(&mut scene, scene_color(t.colors.accent), cx);
        self.scene = Some(scene);
        self.move_dragged(by);
        self.unprepared = true;
    }

    /// Shows the dragged parts `by` from where the drag began, without looking at the rest of the scene. `false` when
    /// the scene has to be built for it first.
    fn move_dragged(&mut self, by: (Nm, Nm)) -> bool {
        let (Some(dragged), Some(scene)) = (&mut self.dragged, &mut self.scene) else {
            return false;
        };
        dragged.preview.move_to(scene, by);
        let layers = dragged.preview.lifted().layers();
        let moved = overlay::extent_of(layers.filter_map(|id| scene.layers.get(&id)), &dragged.selected);
        self.extent = overlay::around(dragged.still, moved);
        self.unprepared = true;
        true
    }

    fn camera(&mut self, cx: &mut Context<Self>) -> Option<Camera> {
        let viewport = self.client_viewport();
        if viewport.width == 0 || viewport.height == 0 {
            return None;
        }
        match self.mode {
            Mode::Plan => {
                if self.plan_camera(cx).is_none() {
                    self.fit_plan(cx);
                }
                let view = self.view.clone();
                self.session.update(cx, |s, _| {
                    s.client_mut().plan_camera(&view, viewport).map(Camera::Plan)
                })
            }
            Mode::Orbit => {
                if let Some(scene) = &self.scene {
                    let is_flat = scene.bodies.is_empty();
                    if !is_flat
                        && let Some((fitted, side)) = self.flat_fit.take()
                        && self.orbit == Some(fitted)
                    {
                        self.orbit = None;
                        self.eye = self.eye.take().or(side);
                    }
                    if self.orbit.is_none() || self.eye.is_some() {
                        let side = self.eye.take();
                        let camera = match &side {
                            Some(side) => orbit::look_from(scene, side),
                            None => orbit::fit(scene),
                        };
                        self.orbit = Some(camera);
                        self.flat_fit = is_flat.then_some((camera, side));
                    }
                }
                if let (Some(axis), Some(camera)) = (self.face, self.orbit.as_mut()) {
                    orbit::face_cut(camera, axis);
                    self.face = None;
                }
                self.orbit.map(Camera::Orbit)
            }
        }
    }

    fn plan_camera(&self, cx: &App) -> Option<PlanCamera> {
        self.session.read(cx).client().view.seen(&self.view)
    }

    /// Creates `zap_scene::render` on GPUI's device (again after a device recovery), prepares the scene and redraws
    /// the texture if due. Submitted on GPUI's queue before GPUI records its frame.
    fn redraw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(embedding) = WgpuEmbedding::of(window) else {
            self.status = Text::of("canvas-no-device");
            return;
        };
        if self.gpu.as_ref().is_none_or(|gpu| gpu.device != embedding.device) {
            let renderer = Renderer::new(
                embedding.device.clone(),
                embedding.queue.clone(),
                wgpu::TextureFormat::Rgba8Unorm,
            );
            self.gpu = Some(Gpu {
                renderer,
                device: embedding.device.clone(),
                target: None,
            });
            self.unprepared = true;
            self.status = Text::Fixed(SharedString::default());
        }
        if self.unprepared
            && let (Some(gpu), Some(scene)) = (self.gpu.as_mut(), self.scene.as_ref())
        {
            match gpu.renderer.prepare(scene) {
                Ok(_) => {
                    self.unprepared = false;
                    self.dirty = true;
                }
                Err(error) => {
                    self.status = t!("canvas-prepare-failed", error = error.to_string()).into();
                    return;
                }
            }
        }
        self.prepared = self.session.read(cx).now_ms();
        let Some(camera) = self.camera(cx) else { return };
        if self.last_camera != Some(camera) {
            self.last_camera = Some(camera);
            self.dirty = true;
        }
        let viewport = self.viewport;
        let Some(gpu) = self.gpu.as_mut() else { return };
        if gpu.target.as_ref().is_none_or(|(_, _, size)| *size != viewport) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("zap-ui canvas"),
                size: wgpu::Extent3d {
                    width: viewport.width,
                    height: viewport.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let handle = external_texture(
                texture.create_view(&wgpu::TextureViewDescriptor::default()),
                gpui::size(
                    DevicePixels(viewport.width as i32),
                    DevicePixels(viewport.height as i32),
                ),
            );
            gpu.target = Some((texture, handle, viewport));
            self.dirty = true;
        }
        if !self.dirty || self.scene.is_none() {
            return;
        }
        let Some((texture, _, _)) = gpu.target.as_ref() else {
            return;
        };
        let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.renderer.set_pixel_ratio(self.ratio);
        gpu.renderer.set_mark_origin(true);
        gpu.renderer.set_section(self.section);
        match gpu.renderer.render(&camera, &target, viewport) {
            Ok(()) => self.draws += 1,
            Err(error) => self.status = t!("canvas-render-failed", error = error.to_string()).into(),
        }
        self.dirty = false;
        self.frame_drawn(camera, window, cx);
    }

    /// After a frame: completes edit-to-screen samples and, with a probe, reports the frame.
    fn frame_drawn(&mut self, camera: Camera, window: &Window, cx: &mut Context<Self>) {
        let now = self.session.read(cx).now_ms();
        let revision = self.scene_revision;
        let probing = self.session.read(cx).probing();
        self.preview_drawn(cx);
        if probing && matches!(camera, Camera::Orbit(_)) {
            let session = self.session.read(cx);
            session.probe(&format!(
                "{{\"orbit\":{{\"solids\":{},\"at_ms\":{now:.1}}}}}",
                session.has_solids()
            ));
        }
        if probing && let Camera::Plan(plan) = camera {
            let session = self.session.read(cx);
            let replica = session.client().replica();
            if let Some(snapshot) = replica.scenes.get(&self.view) {
                let tolerance = Nm(plan.nm_per_pixel.0.saturating_mul(2));
                let anchors = match self.anchors.take() {
                    Some((of, anchors)) if of == tolerance => anchors,
                    _ => probe::anchors(snapshot, tolerance, &probe::KINDS),
                };
                let counts = crate::model::findings::counts(&replica.findings);
                let (scale, origin, viewport) = (
                    window.scale_factor(),
                    self.device_bounds(window).origin,
                    self.client_viewport(),
                );
                let view = match &self.view {
                    ViewKey::Board => "board",
                    ViewKey::Schematic { .. } => "schematic",
                    ViewKey::File { .. } => "file",
                    ViewKey::Diff { .. } => "diff",
                };
                let line = probe::frame_json(view, revision.0, self.draws, &counts, &anchors, |p| {
                    let (x, y) = crate::model::labels::to_screen(&plan, viewport, p);
                    ((origin.x + x) / scale, (origin.y + y) / scale)
                });
                self.anchors = Some((tolerance, anchors));
                let area = [
                    origin.x / scale,
                    origin.y / scale,
                    viewport.width as f32 / scale,
                    viewport.height as f32 / scale,
                ];
                session.probe(&format!(
                    "{{\"frame\":{line},\"canvas\":{area:?},\"camera\":[{},{},{}],\"at_ms\":{now:.1},\"prepare_ms\":{:.1},\"render_ms\":{:.1}}}",
                    plan.center.x.0,
                    plan.center.y.0,
                    plan.nm_per_pixel.0,
                    self.prepared - self.render_started,
                    now - self.render_started
                ));
            }
        }
        if self.session.read(cx).awaiting_frame() {
            self.session.update(cx, |s, cx| s.frame_drawn(revision, cx));
        }
    }
    /// Polls an outstanding GPU pick (3D); keeps frames coming until it arrives.
    fn poll_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(picking), Some(gpu)) = (self.pick.as_mut(), self.gpu.as_ref()) else {
            return;
        };
        let Some(result) = picking.request.poll(&gpu.renderer) else {
            window.request_animation_frame();
            return;
        };
        let Some(picking) = self.pick.take() else { return };
        let hit = result.ok().flatten();
        let (pick, made) = {
            let session = self.session.read(cx);
            let scene = session.client().replica().scenes.get(&self.view);
            scene.zip(hit).map_or((None, None), |(scene, hit)| {
                let made = zap_client::source::source_of_hit(scene, hit.pick, hit.source);
                (scene.pick(hit.pick).cloned(), made.map(Made::Item))
            })
        };
        let selected = selection_of(pick.as_ref(), &self.session, &self.view, cx);
        if let Some(position) = picking.menu {
            if selected.is_some() {
                self.session.update(cx, |s, cx| s.select(selected, cx));
            }
            self.menu_about(position, made, window, cx);
            return;
        }
        if let (Some(pick), true) = (&pick, picking.stick) {
            self.stick_pick(pick, cx);
        }
        // Shift-click adds to the selection in 3D as in 2D; both modes share the session's.
        match selected {
            Some(selected) if picking.shift => self.session.update(cx, |s, cx| s.toggle(selected, cx)),
            selected => self.session.update(cx, |s, cx| s.select(selected, cx)),
        }
        self.clicked_source(made, picking.alt, cx);
    }

    /// Asks the renderer what is at `position` (3D); [`Self::poll_pick`] takes the answer.
    fn request_pick(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
        picking: impl FnOnce(PickRequest) -> Picking,
    ) {
        let (x, y) = self.local(position, window);
        let (viewport, camera) = (self.viewport, self.last_camera);
        if let (Some(gpu), Some(camera)) = (self.gpu.as_mut(), camera)
            && x >= 0.0
            && y >= 0.0
        {
            match gpu.renderer.request_pick(&camera, viewport, x as u32, y as u32) {
                Ok(request) => self.pick = Some(picking(request)),
                Err(error) => self.status = t!("canvas-pick-failed", error = error.to_string()).into(),
            }
            cx.notify();
        }
    }

    /// The device pixel of a window position, relative to the canvas.
    fn local(&self, position: Point<Pixels>, window: &Window) -> (f32, f32) {
        let scale = window.scale_factor();
        let origin = self.device_bounds(window).origin;
        (
            f32::from(position.x) * scale - origin.x,
            f32::from(position.y) * scale - origin.y,
        )
    }

    fn world(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<Point2> {
        // Where the keyboard stands is known exactly, and a pixel can be wider than a track.
        if let Some(at) = self.at_crosshair(position, window, cx) {
            return Some(at);
        }
        let camera = self.plan_camera(cx)?;
        let (x, y) = self.local(position, window);
        Some(zap_client::view::to_world(
            &camera,
            (x.round() as i64, y.round() as i64),
            self.client_viewport(),
        ))
    }

    /// What lies under the pointer in 2D, within 4 pixels.
    fn pick_2d(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<Pick> {
        if let Some(copper) = self.copper_stood_on(position, window, cx) {
            return Some(copper.clone());
        }
        let world = self.world(position, window, cx)?;
        let camera = self.plan_camera(cx)?;
        let session = self.session.read(cx);
        let snapshot = session.client().replica().scenes.get(&self.view)?;
        let tolerance = Nm(camera.nm_per_pixel.0.saturating_mul(4));
        let shown = session.client().view.shown(&self.view, self.front(cx));
        if self.tool(cx) == Tool::Select {
            // What a hover lights is what a click selects and a drag moves: a part also between its pads.
            return zap_client::focus::pick_for_focus(snapshot, world, tolerance, shown, true);
        }
        zap_client::view::pick_at(snapshot, world, tolerance, shown)
    }

    /// What the wire tool takes under the pointer (a pin or port before the body drawn over it).
    fn connect_end(&self, position: Point<Pixels>, window: &Window, cx: &App) -> Option<Pick> {
        let world = self.world(position, window, cx)?;
        let camera = self.plan_camera(cx)?;
        let session = self.session.read(cx);
        let snapshot = session.client().replica().scenes.get(&self.view)?;
        probe::connect_pick(
            snapshot,
            world,
            Nm(camera.nm_per_pixel.0.saturating_mul(4)),
            session.client().view.shown(&self.view, self.front(cx)),
        )
    }
    /// Has the edit in hand judged by the design rules, whichever tool makes it, and draws the scene anew when what is
    /// known of it changed: what was said of a part's last place is wrong once it moved on.
    fn judge_edit(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.is_board() || self.mode != Mode::Plan {
            return;
        }
        // Not `Session::edit`: that has everything drawn again, and this is called while drawing.
        let broken = self.session.update(cx, |s, cx| {
            s.ask_rules(cx);
            s.client().broken()
        });
        if broken == self.broken {
            return;
        }
        self.stale = true;
        self.broken = broken;
        let Some(broken) = &self.broken else { return };
        self.session.read(cx).probe(&probe::broken_json(broken));
        let said = self.broken_text();
        if let Some(said) = said.filter(|_| self.is_crosshair_shown(window)) {
            self.say(said, cx);
        }
    }

    /// The rules that the edit in hand breaks, in a line.
    fn broken_text(&self) -> Option<SharedString> {
        let broken = self.broken.as_ref()?;
        let refused = broken.refused.as_ref().map(|why| t!("edit-refused", why = why));
        refused.or_else(|| routing::marker_text(&broken.markers))
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let pan = event.button != MouseButton::Left || event.modifiers.shift;
        let tool = self.tool(cx);
        let selecting = tool == Tool::Select;
        if !pan && selecting && self.grab_guide(event.position, window, cx) {
            return;
        }
        if self.mode == Mode::Plan && selecting && event.button == MouseButton::Left && pan {
            self.gesture = Some(Gesture::Frame {
                from: event.position,
                to: event.position,
            });
            return;
        }
        if self.mode == Mode::Plan && !pan && self.is_board() {
            if tool == Tool::Zone {
                if let Some(at) = self.world(event.position, window, cx) {
                    self.session.update(cx, |s, _| s.client_mut().zone_press(at));
                }
                self.gesture = Some(Gesture::Zone {
                    last: event.position,
                    moved: 0.0,
                });
                self.changed(cx);
                return;
            }
            if tool == Tool::Drag && self.grab_copper(event.position, window, cx) {
                self.gesture = Some(Gesture::Copper { moved: false });
                return;
            }
            if selecting && self.grab_node(event.position, window, cx) {
                // The end of a track is drawn by hand, and a click on it asks for no source.
                self.by_tool = None;
                self.gesture = Some(Gesture::Node { moved: 0.0 });
                return;
            }
        }
        self.gesture = Some(match self.mode {
            Mode::Orbit if !pan => Gesture::Orbit {
                last: event.position,
                moved: 0.0,
            },
            Mode::Plan if !pan && selecting => match self.grab(event.position, window, cx) {
                Some(from) => Gesture::Part { from, moved: 0.0 },
                None => Gesture::Pan {
                    last: event.position,
                    moved: 0.0,
                },
            },
            _ => Gesture::Pan {
                last: event.position,
                moved: 0.0,
            },
        });
    }

    /// What a gesture shows over the canvas: the frame around what will be selected, and a part in hand as a box of the usual
    /// size with its name. What the part looks like, the server draws once it is put down.
    fn at_pointer(&self, window: &Window, cx: &App) -> Option<gpui::Div> {
        let t = theme(cx);
        let accent = color(t.colors.accent_text);
        let origin = self.bounds.get().origin;
        let boxed = |a: Point<Pixels>, b: Point<Pixels>| {
            div()
                .absolute()
                .left(a.x.min(b.x) - origin.x)
                .top(a.y.min(b.y) - origin.y)
                .w((a.x - b.x).abs())
                .h((a.y - b.y).abs())
                .border_1()
                .border_color(accent)
                .bg(accent.opacity(0.12))
        };
        if let Some(Gesture::Frame { from, to }) = self.gesture {
            return Some(boxed(from, to));
        }
        let client = self.session.read(cx).client();
        let draft = client.placing().filter(|_| self.is_schematic())?;
        let camera = self.plan_camera(cx)?;
        let at = self.pointer.filter(|at| self.bounds.get().contains(at))?;
        let square = zap_client::edit::GRID as f32 / camera.nm_per_pixel.0.max(1) as f32;
        let square = px(square / window.scale_factor());
        // Its first pin comes to the pointer, and the rest of it to the right.
        let (above, beside) = (gpui::point(px(0.), square), gpui::point(square * 4., square * 2.));
        Some(
            boxed(at - above, at + beside)
                .flex()
                .items_center()
                .justify_center()
                .child(Label::new(draft.name.clone()).size(LabelSize::Small)),
        )
    }
    /// Starts dragging the track node under the pointer (within 6 pixels), if there is one.
    fn grab_node(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> bool {
        let (Some(at), Some(camera)) = (self.world(position, window, cx), self.plan_camera(cx)) else {
            return false;
        };
        let tolerance = Nm(camera.nm_per_pixel.0.saturating_mul(6));
        self.session.update(cx, |s, _| {
            let client = s.client_mut();
            match client.node_at(at, tolerance) {
                Some((track, node, _)) => client.begin_node_drag(&track, &node),
                None => false,
            }
        })
    }

    /// The part of the board at `at`, also under the copper and the open connections that cross it: they cannot be dragged with
    /// this tool, and a part that waits for its wires has some over nearly all of it.
    fn part_under(&self, at: Point2, cx: &App) -> Option<Pick> {
        let client = self.session.read(cx).client();
        let snapshot = client
            .replica()
            .scenes
            .get(&self.view)
            .filter(|_| self.is_board())?;
        let shown = client.view.shown(&self.view, self.front(cx));
        zap_client::focus::part_around(snapshot, at, shown)
            .cloned()
            .or_else(|| zap_client::view::pick_kind_at(snapshot, at, Nm::ZERO, &[PickKind::Pad], shown))
    }
    /// Starts dragging the placed part under the pointer, if there is one and it is not locked.
    fn grab(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> Option<Point2> {
        let from = self.world(position, window, cx)?;
        let part = |pick: &Pick| matches!(pick.kind, PickKind::Instance | PickKind::Pad | PickKind::Pin);
        let pick = self
            .pick_2d(position, window, cx)
            .filter(part)
            .or_else(|| self.part_under(from, cx))?;
        let view = self.view.clone();
        let grabbed = self.session.update(cx, |s, _| {
            let client = s.client_mut();
            let path = client
                .replica()
                .scenes
                .get(&view)?
                .objects
                .iter()
                .filter(|o| within(&pick.name, &o.path))
                .max_by_key(|o| o.path.len())?
                .path
                .clone();
            client.begin_drag(&view, &path).then_some(())
        });
        grabbed.map(|()| from)
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let scale = window.scale_factor();
        self.pointer = Some(event.position);
        if self.mode == Mode::Plan {
            // The rulers mark the pointer.
            cx.notify();
        }
        if self.gesture.is_some() && event.pressed_button.is_none() {
            // The button went up outside the canvas, which did not hear of it.
            let up = MouseUpEvent {
                button: MouseButton::Left,
                position: event.position,
                modifiers: event.modifiers,
                click_count: 1,
            };
            self.mouse_up(&up, window, cx);
            return;
        }
        match self.gesture {
            Some(Gesture::Pan { last, moved }) => {
                let delta = event.position - last;
                let (dx, dy) = (f32::from(delta.x) * scale, f32::from(delta.y) * scale);
                match self.mode {
                    Mode::Plan => {
                        let view = self.view.clone();
                        self.session.update(cx, |s, _| {
                            s.client_mut()
                                .view
                                .pan(&view, dx.round() as i64, dy.round() as i64)
                        });
                    }
                    Mode::Orbit => {
                        if let Some(camera) = self.orbit.as_mut() {
                            pan_orbit(camera, dx, dy, self.viewport.height);
                        }
                    }
                }
                self.gesture = Some(Gesture::Pan {
                    last: event.position,
                    moved: moved + dx.abs() + dy.abs(),
                });
                self.dirty = true;
                cx.notify();
            }
            Some(Gesture::Orbit { last, moved }) => {
                let delta = event.position - last;
                let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
                if let Some(camera) = self.orbit.as_mut() {
                    orbit::orbit(camera, dx, dy);
                }
                self.gesture = Some(Gesture::Orbit {
                    last: event.position,
                    moved: moved + dx.abs() + dy.abs(),
                });
                self.dirty = true;
                cx.notify();
            }
            Some(Gesture::Guide { index }) => {
                self.move_guide(index, event.position, window, cx);
            }
            Some(Gesture::Frame { from, .. }) => {
                self.gesture = Some(Gesture::Frame {
                    from,
                    to: event.position,
                });
                cx.notify();
            }
            Some(Gesture::Node { moved }) => {
                let Some(now) = self.world(event.position, window, cx) else {
                    return;
                };
                self.session.update(cx, |s, _| s.client_mut().node_drag_to(now));
                self.gesture = Some(Gesture::Node { moved: moved + 1.0 });
                self.changed(cx);
            }
            Some(Gesture::Copper { .. }) => {
                let Some(now) = self.world(event.position, window, cx) else {
                    return;
                };
                self.route_to(None, now, cx);
                self.gesture = Some(Gesture::Copper { moved: true });
                self.changed(cx);
            }
            Some(Gesture::Zone { last, moved }) => {
                let delta = event.position - last;
                let moved = moved + f32::from(delta.x).abs() + f32::from(delta.y).abs();
                if moved > 4.0
                    && let Some(now) = self.world(event.position, window, cx)
                {
                    self.session.update(cx, |s, _| s.client_mut().zone_drag(now));
                }
                self.gesture = Some(Gesture::Zone {
                    last: event.position,
                    moved,
                });
                self.changed(cx);
            }
            Some(Gesture::Part { from, .. }) => {
                let Some(now) = self.world(event.position, window, cx) else {
                    return;
                };
                let by = (Nm(now.x.0 - from.x.0), Nm(now.y.0 - from.y.0));
                let (dx, dy) = self.session.update(cx, |s, _| s.client_mut().drag_by(by.0, by.1));
                let moved = (dx.0.abs() + dy.0.abs()) as f32;
                self.gesture = Some(Gesture::Part { from, moved });
                self.stale |= !self.move_dragged((dx, dy));
                cx.notify();
            }
            None if !self.bounds.get().contains(&event.position) => {}
            None => {
                if self.mode == Mode::Plan {
                    let tool = self.tool(cx);
                    let hover = if route_tool(tool).is_some() {
                        self.route_pick(tool, event.position, window, cx)
                    } else {
                        self.pick_2d(event.position, window, cx)
                    };
                    if hover != self.hover {
                        self.hover = hover;
                        // The select tool shows a hover as the focus; else only the corner names it.
                        self.stale |= tool != Tool::Select;
                        cx.notify();
                    }
                    self.hover_focus(Some(event.position), window, cx);
                    if self.is_board() && tool == Tool::Near {
                        let pad = self.pad_at(event.position, window, cx);
                        let owner = match selection_of(pad.as_ref(), &self.session, &self.view, cx) {
                            Some(Selected::Instance(path)) => Some(path),
                            _ => None,
                        };
                        self.session.update(cx, |s, _| {
                            s.client_mut().near_hover(pad.as_ref(), owner.as_deref());
                        });
                        cx.notify();
                    }
                    if self.is_board()
                        && matches!(tool, Tool::Route | Tool::MultiRoute | Tool::Zone)
                        && let Some(at) = self.world(event.position, window, cx)
                    {
                        if tool == Tool::Zone {
                            self.session
                                .update(cx, |s, _| s.client_mut().board_cursor(Some(at)));
                        } else {
                            let under = self.hover.clone();
                            self.route_to(under.as_ref(), at, cx);
                        }
                        self.changed(cx);
                    }
                    if tool == Tool::Measure {
                        self.measure_to(event.position, window, cx);
                    }
                    if matches!(self.tool(cx), Tool::Wire | Tool::Place) {
                        let at = self.world(event.position, window, cx);
                        let view = self.view.clone();
                        self.session
                            .update(cx, |s, _| s.client_mut().set_cursor(&view, at));
                        self.changed(cx);
                    }
                }
            }
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        let click = match gesture {
            Gesture::Pan { moved, .. } | Gesture::Orbit { moved, .. } => moved < 3.0,
            Gesture::Frame { from, to } => {
                let size = to - from;
                let drawn = f32::from(size.x).abs() + f32::from(size.y).abs() >= 3.0;
                if drawn
                    && let (Some(a), Some(b)) = (self.world(from, window, cx), self.world(to, window, cx))
                {
                    let view = self.view.clone();
                    self.session.update(cx, |s, cx| {
                        s.client_mut().select_between(&view, a, b);
                        s.sync_selection(cx);
                    });
                    self.changed(cx);
                }
                !drawn
            }
            Gesture::Guide { index } => {
                self.drop_guide(index, event.position, cx);
                return;
            }
            Gesture::Node { moved } => {
                if moved > 0.0 {
                    self.session.update(cx, |s, cx| {
                        s.edit(cx, |c| c.end_node_drag());
                    });
                } else {
                    self.session
                        .update(cx, |s, _| s.client_mut().layout.node_drag = None);
                }
                self.changed(cx);
                return;
            }
            Gesture::Copper { moved } => {
                self.session.update(cx, |s, cx| {
                    s.edit(cx, |c| {
                        if moved {
                            return c.route_finish();
                        }
                        c.cancel_track();
                        Ok(None)
                    });
                });
                self.changed(cx);
                return;
            }
            Gesture::Zone { moved, .. } => {
                let rect = moved > 4.0;
                if rect {
                    cx.emit(CanvasEvent::ZoneNet(self.selected_net(cx)));
                }
                self.changed(cx);
                return;
            }
            Gesture::Part { moved, .. } => {
                if moved > 0.0 {
                    self.session.update(cx, |s, cx| {
                        s.end_drag(cx);
                    });
                    self.stale = true;
                    cx.notify();
                    false
                } else {
                    self.session.update(cx, |s, _| s.client_mut().cancel_drag());
                    true
                }
            }
        };
        if click && event.button == MouseButton::Right && self.mode == Mode::Orbit {
            self.request_pick(event.position, window, cx, |request| Picking {
                request,
                shift: false,
                stick: false,
                alt: false,
                menu: Some(event.position),
            });
            return;
        }
        if let Some(at) = self
            .world(event.position, window, cx)
            .filter(|_| click && self.is_schematic())
        {
            self.clicked = Some(self.session.read(cx).client().sheet_at(&self.view, at));
        }
        if click && event.button == MouseButton::Right && self.mode == Mode::Plan {
            if let Some(index) = self.guide_under(event.position, window, cx) {
                self.guide_menu(index, event.position, window, cx);
                return;
            }
            // What lies under the pointer is what the menu acts on.
            let pick = self.pick_2d(event.position, window, cx);
            if let Some(selected) = selection_of(pick.as_ref(), &self.session, &self.view, cx) {
                self.session.update(cx, |s, cx| s.select(Some(selected), cx));
            }
            let made = self.made_under(event.position, window, cx);
            self.menu_about(event.position, made, window, cx);
            return;
        }
        if !click || event.button != MouseButton::Left {
            return;
        }
        match self.mode {
            Mode::Plan => {
                let pick = self.pick_2d(event.position, window, cx);
                let at = self.world(event.position, window, cx);
                let view = self.view.clone();
                match (self.tool(cx), at) {
                    (Tool::Place, Some(at)) => {
                        self.placed_by_hand = true;
                        self.session.update(cx, |s, cx| {
                            s.edit(cx, |c| c.place_at(&view, at));
                            s.sync_selection(cx);
                        });
                    }
                    (Tool::Measure, Some(_)) => self.measure_click(event.position, window, cx),
                    (tool, Some(at)) if self.is_board() && route_tool(tool).is_some() => {
                        let under = self.route_pick(tool, event.position, window, cx);
                        self.session
                            .update(cx, |s, cx| s.edit(cx, |c| c.route_click(under.as_ref(), at)));
                        self.changed(cx);
                    }
                    (Tool::Near, Some(_)) if self.is_board() => {
                        let pad = self.pad_at(event.position, window, cx);
                        let target = pad.or(pick.clone());
                        let owner = match selection_of(target.as_ref(), &self.session, &self.view, cx) {
                            Some(Selected::Instance(path)) => Some(path),
                            _ => None,
                        };
                        self.session.update(cx, |s, cx| {
                            s.edit(cx, |c| c.near_click(target.as_ref(), owner.as_deref()))
                        });
                    }
                    (Tool::NoConnect, Some(_)) => {
                        let pin = self.connect_end(event.position, window, cx);
                        if let Some(pin) = pin.filter(|p| p.kind == PickKind::Pin) {
                            self.session
                                .update(cx, |s, cx| s.edit(cx, |c| c.mark_nc(&view, &pin.name)));
                        }
                    }
                    (Tool::Wire, Some(at)) => {
                        // A pin or port before the symbol body drawn over it, else a net, else what lies on top.
                        let end = self.connect_end(event.position, window, cx).or(pick);
                        self.session
                            .update(cx, |s, cx| s.edit(cx, |c| c.wire_click(&view, end.as_ref(), at)));
                    }
                    _ => {
                        // Copper is picked by net: a click on a track's copper selects that track.
                        let track = match (&pick, at) {
                            (Some(p), Some(at)) if p.kind == PickKind::Net && self.is_board() => {
                                let tolerance = self
                                    .plan_camera(cx)
                                    .map_or(Nm(0), |c| Nm(c.nm_per_pixel.0.saturating_mul(3)));
                                let session = self.session.read(cx);
                                session.client().layout.info.as_ref().and_then(|layout| {
                                    crate::model::tracks::track_at(layout, Some(&p.name), at, tolerance)
                                })
                            }
                            _ => None,
                        };
                        let selected = match track {
                            Some(name) if !event.modifiers.shift => Some(Selected::Track(name)),
                            _ => selection_of(pick.as_ref(), &self.session, &self.view, cx),
                        };
                        match selected {
                            Some(selected) if event.modifiers.shift => {
                                self.session.update(cx, |s, cx| s.toggle(selected, cx))
                            }
                            selected => self.session.update(cx, |s, cx| s.select(selected, cx)),
                        }
                        if event.click_count == 2 && !event.modifiers.shift {
                            self.stick_at(event.position, window, cx);
                        }
                        let made = self.made_under(event.position, window, cx);
                        self.clicked_source(made, event.modifiers.alt, cx);
                    }
                }
                self.changed(cx);
            }
            Mode::Orbit => {
                let (shift, alt) = (event.modifiers.shift, event.modifiers.alt);
                let stick = event.click_count == 2 && !shift;
                self.request_pick(event.position, window, cx, |request| Picking {
                    request,
                    shift,
                    stick,
                    alt,
                    menu: None,
                });
            }
        }
    }

    fn scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(20.));
        let amount = f32::from(delta.y);
        if amount.abs() < f32::EPSILON {
            return;
        }
        match self.mode {
            Mode::Plan => {
                let (x, y) = self.local(event.position, window);
                // Zoom as a ratio of integers (the client's cameras are integer): 1000 / (1000 ± ...).
                let factor = zap_base::num::math::exp(f64::from(amount) * 0.005);
                let num = (factor * 1000.0).round().max(1.0) as i64;
                let (view, viewport) = (self.view.clone(), self.client_viewport());
                self.session.update(cx, |s, _| {
                    s.client_mut()
                        .view
                        .zoom(&view, num, 1000, (x.round() as i64, y.round() as i64), viewport)
                });
            }
            Mode::Orbit => {
                if let Some(camera) = self.orbit.as_mut() {
                    orbit::zoom(
                        camera,
                        zap_base::num::math::exp(f64::from(-amount) * 0.005) as f32,
                    );
                }
            }
        }
        self.dirty = true;
        cx.notify();
    }
}

/// Moves the orbit target in the board plane by a drag of `(dx, dy)` pixels.
fn pan_orbit(camera: &mut OrbitCamera, dx: f32, dy: f32, height: u32) {
    // Pixels to world at the target: the view height covers about distance × 0.83 (45° field of view).
    let per_pixel = camera.distance.0 as f64 * 0.83 / f64::from(height.max(1));
    let azimuth = camera.azimuth.0 as f64 / 1_000_000.0 * std::f64::consts::PI / 180.0;
    // Screen right is perpendicular to the view direction, screen up is towards the target.
    let (sin, cos) = zap_base::num::math::sin_cos(azimuth);
    let (right_x, right_y) = (-sin, cos);
    let (up_x, up_y) = (-cos, -sin);
    let (dx, dy) = (f64::from(dx) * per_pixel, f64::from(dy) * per_pixel);
    camera.target[0] = Nm(camera.target[0].0 - (dx * right_x - dy * up_x) as i64);
    camera.target[1] = Nm(camera.target[1].0 - (dx * right_y - dy * up_y) as i64);
}

/// What a click on `pick` selects: an instance (also for its pins and pads: the placed part owning them,
/// or the parent path), a net, or nothing.
fn selection_of(
    pick: Option<&Pick>,
    session: &Entity<Session>,
    view: &ViewKey,
    cx: &App,
) -> Option<Selected> {
    let pick = pick?;
    match pick.kind {
        PickKind::Instance => Some(Selected::Instance(pick.name.clone())),
        PickKind::Net => Some(Selected::Net(pick.name.clone())),
        PickKind::Pin | PickKind::Pad | PickKind::Port => {
            let replica = session.read(cx).client().replica();
            let scene = replica.scenes.get(view)?;
            let owner = scene
                .picks
                .iter()
                .filter(|(_, p)| {
                    p.kind == PickKind::Instance && within(&pick.name, &p.name) && p.name != pick.name
                })
                .map(|(_, p)| p.name.clone())
                .max_by_key(String::len);
            // A port of the sheet itself belongs to no part: it is one with its net.
            let port = (pick.kind == PickKind::Port).then(|| Selected::Net(pick.name.clone()));
            owner.map(Selected::Instance).or(port)
        }
        PickKind::Bus | PickKind::Board | PickKind::Affinity => None,
    }
}

/// What the board's active tool expects, and what it routes with, for the canvas corner.
fn board_hint(client: &zap_client::Client<crate::Link>) -> String {
    let layout = &client.layout;
    let layer = crate::model::copper_side(layout.layer);
    let tool: SharedString = match client.view.tool {
        Tool::Zone => t!("hint-zone", layer = layer),
        Tool::Near => match &layout.near_part {
            None => t!("hint-near-start"),
            Some(p) => t!("hint-near-pad", part = p),
        },
        // These have lines of their own.
        tool if route_tool(tool).is_some() => return String::new(),
        _ => SharedString::default(),
    };
    match tool.is_empty() {
        true => String::new(),
        false => format!("{tool} · "),
    }
}

/// How a schematic sheet is coloured in the app's appearance.
fn sheet_theme(t: &crate::theme::Theme) -> zap_scene::schematic::Theme {
    let mode = match t.appearance {
        crate::theme::Appearance::Dark => zap_scene::schematic::Mode::Dark,
        crate::theme::Appearance::Light => zap_scene::schematic::Mode::Light,
    };
    zap_scene::schematic::Theme {
        mode,
        background: Some(scene_color(t.eda.schematic.canvas)),
    }
}
fn scene_color(c: crate::theme::Rgba) -> Rgba {
    Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

impl Render for CanvasView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        self.leave_crosshair(window, cx);
        self.update_viewport(window);
        self.render_started = self.session.read(cx).now_ms();
        if self.appearance != Some(t.appearance) {
            self.appearance = Some(t.appearance);
            self.stale = true;
        }
        if let Some(drawn_for) = self.measured_at {
            let now = self.session.read(cx).client().view.seen(&self.view);
            self.stale |= now.is_some_and(|c| c.nm_per_pixel != drawn_for);
        }
        self.judge_edit(window, cx);
        if self.stale {
            let was_empty = self.empty;
            self.rebuild_scene(cx);
            // The first content of a sheet that started empty (a design built from nothing): show it all.
            if was_empty && !self.empty && self.mode == Mode::Plan && !self.placed_by_hand {
                self.fit(cx);
            }
            self.show_opened(cx);
        }
        self.redraw(window, cx);
        self.poll_pick(window, cx);
        if let Some((position, made)) = self.menu_ready.take() {
            self.open_context(position, made, window, cx);
        }
        self.swaps_menu(window, cx);
        let bounds = self.bounds.clone();
        let this = cx.entity().downgrade();
        let texture = self
            .gpu
            .as_ref()
            .filter(|_| self.scene.is_some())
            .and_then(|gpu| gpu.target.as_ref())
            .map(|(_, texture, _)| texture.clone());
        let waiting = self.scene.is_none();
        let is_flat = !waiting && self.mode == Mode::Orbit && !self.session.read(cx).has_solids();
        let bar = self.view_toolbar(window, cx);
        let palette = self.tool_palette(cx).filter(|_| !waiting);
        let legend = self.current_legend(cx).filter(|_| !waiting);
        let rulers = self.rulers(window, cx);
        let guides = self.guide_lines(window, cx);
        let guide_cursor = self.guide_cursor(window, cx);
        let (inset_left, inset_top) = match self.mode {
            Mode::Plan => (rulers::LEFT, rulers::TOP),
            Mode::Orbit => (0.0, 0.0),
        };
        let mode = match self.mode {
            Mode::Plan => "2D",
            Mode::Orbit => "3D",
        };
        // The hovered object's name (an affinity's name is its explanation), and what the tool expects.
        let tool = if self.is_schematic() {
            match self.tool(cx) {
                Tool::Wire => format!("{} · ", t!("hint-wire")),
                Tool::Place => format!("{} · ", t!("hint-place")),
                Tool::NoConnect => format!("{} · ", t!("hint-no-connect")),
                _ => String::new(),
            }
        } else if self.is_picture() {
            String::new()
        } else {
            board_hint(self.session.read(cx).client())
        };
        let mut notes: Vec<SharedString> = match route_tool(self.tool(cx)) {
            _ if self.tool(cx) == Tool::Measure => vec![self.measure_words(cx)],
            Some(tool) if self.is_board() => routing::hint(self.session.read(cx).client(), tool),
            None if self.is_board() && self.is_crosshair_shown(window) => {
                let keys = routing::copper_keys(routing::Taking::Select);
                std::iter::once(keys).chain(self.by_tool_note(cx)).collect()
            }
            _ if self.is_schematic() => self.moved_note(cx).into_iter().collect(),
            _ => self.by_tool_note(cx).into_iter().collect(),
        };
        // The routing tools have it among their lines.
        if self.is_board() && route_tool(self.tool(cx)).is_none() {
            let message = &self.session.read(cx).client().layout.message;
            notes.extend(message.as_ref().map(crate::model::layout_message));
        }
        notes.extend(self.broken_text());
        let corner = match &self.hover {
            Some(hover) => format!("{tool}{} · {mode}", hover.name),
            None => match self.status.shown() {
                status if status.is_empty() => format!("{tool}{mode}"),
                status => format!("{tool}{mode} · {status}"),
            },
        };
        let at = self.pointer_text(window, cx);
        let mut keys = gpui::KeyContext::default();
        keys.add(CONTEXT);
        if self.focus.is_focused(window) {
            keys.add(keyboard::CONTEXT);
        }
        let crosshair = self.crosshair_lines(window, cx);
        let area = div()
            .id(SharedString::from(format!("canvas-{:?}", self.view)))
            .role(gpui::Role::Canvas)
            .aria_label(match &self.view {
                ViewKey::Board => t!("canvas-board"),
                ViewKey::Schematic { sheet } if sheet.is_empty() => t!("canvas-schematic"),
                ViewKey::Schematic { sheet } => t!("canvas-schematic-sheet", sheet = sheet),
                ViewKey::File { path } => t!("canvas-image", path = path),
                ViewKey::Diff {
                    look: Look::Overlay, ..
                } => t!("canvas-diff"),
                ViewKey::Diff {
                    look: Look::Before, ..
                } => t!("canvas-diff-before"),
                ViewKey::Diff {
                    look: Look::After, ..
                } => t!("canvas-diff-after"),
            })
            .aria_description(format!("{tool}{} {}", notes.join(". "), self.keyboard_help()))
            .key_context(keys)
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &OpenContextMenu, window, cx| this.menu_at_crosshair(window, cx)),
            )
            .on_action(cx.listener(|this, key: &CanvasKey, window, cx| this.key_pressed(key.0, window, cx)))
            .on_action(cx.listener(|this, _: &FinishZone, window, cx| this.enter(window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(color(t.colors.sunken))
            .font_family(t.text.sans_family)
            .child(bar);
        let framed = div()
            .id("canvas-frame")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside && this.pointer.take().is_some() {
                    cx.notify();
                }
            }))
            .children(rulers)
            .child(
                div()
                    .id("canvas-area")
                    .absolute()
                    .top(px(inset_top))
                    .left(px(inset_left))
                    .right_0()
                    .bottom_0()
                    .overflow_hidden()
                    .map(|d| match guide_cursor {
                        Some(GuideAxis::X) => d.cursor_col_resize(),
                        Some(GuideAxis::Y) => d.cursor_row_resize(),
                        None => d,
                    })
                    .child(
                        canvas(
                            move |b, _, cx| {
                                if bounds.get() != b {
                                    bounds.set(b);
                                    // The view is cached between notifications: a new size must notify it.
                                    cx.defer(move |cx| {
                                        let _ = this.update(cx, |_, cx| cx.notify());
                                    });
                                }
                            },
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .when_some(texture, |d, texture| {
                        d.child(surface(texture).object_fit(ObjectFit::Fill).size_full())
                    })
                    .children(guides)
                    .children(crosshair)
                    .children(self.at_pointer(window, cx))
                    .when_some(self.context.as_ref(), |d, (menu, position, _)| {
                        d.child(
                            gpui::deferred(
                                gpui::anchored()
                                    .position(*position)
                                    .snap_to_window_with_margin(gpui::px(8.))
                                    .child(menu.clone()),
                            )
                            .with_priority(1),
                        )
                    })
                    .when(waiting, |d| {
                        d.child(
                            div()
                                .absolute()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(LoadingState::new(t!("canvas-loading"))),
                        )
                    })
                    .child(
                        div()
                            .absolute()
                            .bottom(px(6.))
                            .right(px(8.))
                            .flex()
                            .gap(px(12.))
                            .when_some(at, |d, at| d.child(Label::new(at).size(LabelSize::Small).muted()))
                            .child(Label::new(corner).size(LabelSize::Small).muted()),
                    )
                    .when(is_flat, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(12.))
                                .w_full()
                                .flex()
                                .justify_center()
                                .child(LoadingState::new(t!("canvas-bodies"))),
                        )
                    })
                    .when(!notes.is_empty(), |d| {
                        let lines = notes
                            .iter()
                            .map(|line| Label::new(line.clone()).size(LabelSize::Small));
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(26.))
                                .left(px(8.))
                                .right(px(8.))
                                .flex()
                                .justify_end()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        // A long line goes on in the next: its beginning says what is wrong.
                                        .min_w_0()
                                        .max_w(px(NOTE_WIDTH))
                                        .px(px(8.))
                                        .py(px(4.))
                                        .rounded(px(4.))
                                        .bg(color(t.colors.surface))
                                        .children(lines),
                                ),
                        )
                    })
                    .children(palette)
                    .children(legend)
                    .on_hover(cx.listener(|this, inside: &bool, window, cx| {
                        if !inside {
                            this.hover = None;
                            this.hover_focus(None, window, cx);
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                    .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
                    .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
                    .on_scroll(cx.listener(Self::scroll)),
            );
        self.with_keyboard(area.child(framed), cx)
    }
}
