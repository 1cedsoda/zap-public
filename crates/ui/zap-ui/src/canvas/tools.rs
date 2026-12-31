//! The view toolbar along the top of a canvas and the tool palette down its left edge, drawn from
//! [`crate::model::tools`], and the one place where a canvas runs a command of the registry: a button, a key, the
//! command palette and an agent all end in [`CanvasView::run`].

use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, Point, SharedString, StatefulInteractiveElement as _, Styled as _, TextRun,
    Window, div, point, prelude::FluentBuilder as _, px,
};
use zap_base::grid::{SHEET_RASTER, parse_step};
use zap_base::num::Nm;
use zap_client::focus::NetIndex;
use zap_client::layout::CopperSide;
use zap_client::layout::walk::Copper;
use zap_client::{BoardMode, Tool};
use zap_protocol::command::{View, text as argument};
use zap_protocol::op::{Axis, ObjectPath, Operation};
use zap_protocol::registry::Args;
use zap_protocol::scene::PickKind;
use zap_protocol::{Role, ViewKey};
use zap_scene::Section;

use super::rulers::length;
use super::{CanvasEvent, CanvasView, Mode};
use crate::kit::{
    Button, ButtonSize, IconButton, IconName, MenuItem, Toolbar, ToolbarGroup, color, px16, theme,
    track_bounds,
};
use crate::model::commands::{CommandId, menu_title, short_title};
use crate::model::tools::{self, Control, State};
use crate::model::{Selected, within};

use CommandId as C;

/// The axes a section goes across, as `view.section` names them.
const AXES: [&str; 3] = ["x", "y", "z"];
/// The sides of `view.look_from`.
const SIDES: [&str; 7] = ["corner", "top", "bottom", "front", "back", "left", "right"];
/// The width of a slider in the bar.
const SLIDER: f32 = 150.0;
/// The room beside a tool of the palette for its key.
const KEY: f32 = 18.0;
/// The tool palette stays this far from the canvas's edges.
const INSET: f32 = 8.0;

/// How a command was asked for.
#[derive(Clone, Debug, Default)]
pub struct Call {
    pub args: Args,
    /// Where the pointer was, for a menu the command opens.
    pub at: Option<Point<Pixels>>,
    /// The person at this window asked: a tool in use is put away by choosing it again. Of an agent's command only
    /// what it says counts.
    pub by_hand: bool,
}

impl Call {
    pub fn by_hand(at: Option<Point<Pixels>>) -> Call {
        Call {
            args: Args::default(),
            at,
            by_hand: true,
        }
    }

    pub(super) fn with(mut self, name: &str, value: &str) -> Call {
        self.args.insert(name.to_owned(), value.into());
        self
    }

    fn percent_of(mut self, percent: i64) -> Call {
        self.args.insert("percent".to_owned(), percent.into());
        self
    }

    pub(crate) fn on(&self) -> Option<bool> {
        self.args.get("on").and_then(|v| v.as_bool())
    }

    fn percent(&self) -> Option<i64> {
        let percent = self.args.get("percent").and_then(|v| v.as_i64());
        percent.map(|p| p.clamp(0, 100))
    }

    fn step(&self) -> Option<Nm> {
        argument(&self.args, "step").and_then(parse_step)
    }
}

/// One control of the bar, or its entry in the menu of what does not fit.
struct Piece {
    command: CommandId,
    icon: Option<IconName>,
    /// The value in use, or the word of a choice.
    label: Option<SharedString>,
    /// Says how far the command goes, instead of a button.
    amount: bool,
}

impl CanvasView {
    /// What the canvas shows, as far as its tools go.
    pub fn tool_view(&self) -> View {
        match (&self.view, self.mode) {
            (ViewKey::Schematic { .. }, _) => View::Schematic,
            (ViewKey::Board, Mode::Plan) => View::Board,
            (ViewKey::Board, Mode::Orbit) => View::Board3d,
            (ViewKey::File { .. } | ViewKey::Diff { .. }, _) => View::Image,
        }
    }

    pub(super) fn tool_state(&self, cx: &App) -> State {
        let session = self.session.read(cx);
        let client = session.client();
        let index = client
            .replica()
            .scenes
            .get(&self.view)
            .map(|scene| NetIndex::new(&scene.nets));
        let is_net = |name: &String| index.as_ref().is_some_and(|i| i.at(name).is_some());
        let nets = client.view.selection.iter().filter(|name| is_net(name)).count();
        // Of the one selected block, whether it is drawn open.
        let block = || {
            let Some(Selected::Instance(path)) = session.selected() else {
                return None;
            };
            let scene = client.replica().scenes.get(&self.view)?;
            let is_block = scene.nets.blocks.contains(path);
            let object = scene.objects.iter().find(|o| is_block && o.path == *path)?;
            Some(object.open)
        };
        State {
            block: block(),
            writer: session.role() == Role::Writer,
            tool: self.tool(cx),
            flipped: client.layout.routing.settings.flip,
            parts: client.view.selection.len() - nets,
            is_inside: matches!(session.selected(), Some(Selected::Instance(p)) if p.contains('.')),
            nets,
            track: matches!(session.selected(), Some(Selected::Track(_))),
            board_mode: client.view.board_mode,
            single_layer: client.view.layers.single,
            following: client.view.focus.following(self.canvas()),
            in_3d: self.mode == Mode::Orbit,
            device: self.is_device(cx),
            placements: session.fit().map_or(0, |f| f.info.placements.len()),
            cut: self.cut.is_some(),
            exploded: self.apart.is_some(),
        }
    }

    /// Whether the board view shows a device of several boards: it has no copper of its own.
    fn is_device(&self, cx: &App) -> bool {
        let scenes = &self.session.read(cx).client().replica().scenes;
        self.is_board() && scenes.get(&self.view).is_some_and(tools::is_device)
    }

    /// The sheets the toolbar offers.
    pub fn set_sheets(&mut self, sheets: Vec<String>, cx: &mut Context<Self>) {
        self.sheets = sheets;
        cx.notify();
    }

    /// Runs `command` for a button, a key or a menu of this canvas; what is not the canvas's goes to the workspace.
    pub(super) fn invoke(
        &mut self,
        command: CommandId,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !command.allowed(self.session.read(cx).role()) || !self.run(command, call, window, cx) {
            cx.emit(CanvasEvent::Run(command));
        }
    }

    /// The command that `key` means in this view.
    pub(super) fn key_pressed(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.tool_view();
        let found = CommandId::ALL
            .into_iter()
            .find(|c| c.canvas_keys() == Some(key) && c.spec().scope.covers(view));
        match found {
            // Escape puts away one thing at a time, the tool last.
            Some(C::SelectTool) => {
                if !self.cancel_crosshair(cx) {
                    self.escape(cx);
                }
            }
            Some(command) => self.invoke(command, &Call::by_hand(None), window, cx),
            // A picture has no other tool to go back to.
            None if key == "escape" && self.tool(cx) == Tool::Measure => self.escape(cx),
            None => cx.propagate(),
        }
    }

    /// Runs `command` on this canvas; `false` for one that is the workspace's. A command of the registry is named here
    /// or there: leaving one out does not compile.
    pub fn run(
        &mut self,
        command: CommandId,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match command {
            C::NoConnect if call.by_hand && self.pin_hovered() => self.mark_nc(cx),
            C::SelectTool
            | C::WireTool
            | C::NoConnect
            | C::RouteTool
            | C::MultiRouteTool
            | C::DragTool
            | C::TuneTool
            | C::GlossTool
            | C::ZoneTool
            | C::NearTool
            | C::MeasureTool => {
                if let Some(tool) = tools::mode(command) {
                    self.pick_tool(tool, call.by_hand, cx);
                }
            }
            C::RotateSelection | C::RotateParts => self.rotate(cx),
            C::MirrorSelection => self.mirror(cx),
            C::DeleteSelection => self.delete(cx),
            C::Rename => self.rename_selection(cx),
            C::NameNet | C::JoinNets => self.name_net(cx),
            C::ExpandBlock => self.expand(call.on(), cx),
            C::LabelNet => {
                if let Some(net) = self.selected_net(cx) {
                    cx.emit(CanvasEvent::Label(net));
                }
            }
            C::SwitchLayer => self.board_edit(cx, |c| c.switch_layer()),

            C::NextTrack | C::PreviousTrack | C::NextNet | C::PreviousNet | C::NextPad | C::PreviousPad => {
                if let Some((kind, forward)) = Copper::of(command) {
                    self.walk_copper(kind, forward, window, cx);
                }
            }
            C::GoToCopper => {
                let (net, pad) = (argument(&call.args, "net"), argument(&call.args, "pad"));
                if net.or(pad).is_some() {
                    self.go_to_copper(net, pad, window, cx);
                } else {
                    cx.emit(CanvasEvent::Copper);
                }
            }
            C::ActiveLayer => match argument(&call.args, "layer") {
                Some(name) => {
                    let sides = self.session.read(cx).client().copper_sides();
                    let via = argument(&call.args, "via");
                    if let Some(layer) = CopperSide::parse(name).filter(|l| sides.contains(l)) {
                        self.board_edit(cx, |c| c.go_to_layer(layer, via));
                    }
                }
                None => self.layer_menu(call, window, cx),
            },
            C::RouteMode
            | C::FlipBend
            | C::RouteWidth
            | C::ViaSize
            | C::TuneLength
            | C::TuneTolerance
            | C::TuneShape => self.route_command(command, call, window, cx),
            C::FlipSide => self.board_edit(cx, |c| c.flip_selection()),
            C::ToggleLock => self.board_edit(cx, |c| c.lock_selection()),
            C::AlignX => self.board_edit(cx, |c| c.align_selection(Axis::X)),
            C::AlignY => self.board_edit(cx, |c| c.align_selection(Axis::Y)),
            C::Row => self.board_edit(cx, |c| c.distribute_selection(false)),
            C::Column => self.board_edit(cx, |c| c.distribute_selection(true)),
            C::RouteNetAuto => self.route_net_auto(cx),
            C::RemoveTracks => {
                if let Some(net) = self.selected_net(cx) {
                    self.board_edit(cx, |c| c.remove_tracks_of(&net));
                }
            }
            C::RemoveConstraints => {
                if let Some(Selected::Instance(path)) = self.session.read(cx).selected().cloned() {
                    self.board_edit(cx, |c| c.remove_constraints_of(&path));
                }
            }
            C::SwapPins => self.swap_pins(call, cx),
            C::MoveToModule => {
                let instance = argument(&call.args, "path").map(str::to_owned);
                let selected = || match self.session.read(cx).selected() {
                    Some(Selected::Instance(path)) => path.rsplit_once('.').map(|(of, _)| of.to_owned()),
                    _ => None,
                };
                if let Some(instance) = instance.or_else(selected) {
                    self.board_edit(cx, |c| {
                        let instance = ObjectPath::parse(&instance);
                        c.apply(vec![Operation::MoveToModule { instance }]).map(Some)
                    });
                }
            }
            C::PreviousModel => self.session.update(cx, |s, cx| s.turn_fit(-1, cx)),
            C::NextModel => self.session.update(cx, |s, cx| s.turn_fit(1, cx)),
            C::CopperByLayer => self.set_board_mode(BoardMode::Layers, cx),
            C::CopperByNet => self.set_board_mode(BoardMode::Nets, cx),
            C::CopperMixed => self.set_board_mode(BoardMode::Mixed, cx),
            C::SingleLayer => self.show_single_layer(call.on(), cx),
            C::ShowLayers | C::LayerSet | C::SaveLayerSet | C::RemoveLayerSet => {
                self.layers_command(command, call, window, cx);
            }
            C::EndFocus => self.end_focus(cx),
            C::FollowFocus => self.follow(call.on(), cx),
            C::Toggle3d => {
                let on = call.on().unwrap_or(self.mode == Mode::Plan);
                self.set_mode(if on { Mode::Orbit } else { Mode::Plan }, cx);
            }
            C::Fit => self.fit(cx),
            C::ToggleGrid => {
                let on = call.on().unwrap_or(!self.grid_settings(cx).visible);
                self.choose_grid(|g| g.visible = Some(on), cx);
            }
            C::GridStep => match call.step() {
                Some(step) => self.choose_grid(|g| (g.step, g.visible) = (Some(step), Some(true)), cx),
                None => self.grid_menu(self.menu_place(call), window, cx),
            },
            C::SnapStep => match call.step() {
                Some(step) => {
                    // A sheet's wires stay on its raster.
                    let raster = SHEET_RASTER.0;
                    let step = if self.is_schematic() {
                        Nm(((step.0 + raster / 2) / raster).max(1) * raster)
                    } else {
                        step
                    };
                    self.choose_grid(|g| g.snap = Some(step), cx);
                }
                None => self.snap_menu(self.menu_place(call), window, cx),
            },
            C::GridStyle => self.toggle_grid_style(cx),
            C::RulerUnit => self.next_unit(cx),
            C::ClearGuides => self.clear_guides(cx),
            C::LookFrom => match argument(&call.args, "side") {
                Some(side) => {
                    self.set_mode(Mode::Orbit, cx);
                    self.eye = Some(side.to_owned());
                    cx.notify();
                }
                None => self.words_menu(command, "side", &SIDES, call, window, cx),
            },
            C::Section => self.section_command(call, window, cx),
            C::Explode => {
                self.set_mode(Mode::Orbit, cx);
                let apart = match call.percent() {
                    Some(0) if !call.by_hand => None,
                    Some(percent) => Some(percent),
                    None if self.apart.is_some() => None,
                    None => Some(50),
                };
                self.pull_apart(apart, cx);
            }
            C::OpenFile
            | C::Check
            | C::RunTests
            | C::Probe
            | C::ClearProbes
            | C::Waves
            | C::PanelTests
            | C::Undo
            | C::Redo
            | C::InsertPart
            | C::AddPort
            | C::AddNet
            | C::AddCheck
            | C::ImportDrawing
            | C::ImportBoard
            | C::SymbolStyle
            | C::FindSimilar
            | C::EditParts
            | C::SetOrder
            | C::Solve
            | C::FetchOffers
            | C::ChoosePart
            | C::GenerateDocumentation
            | C::AddPart
            | C::ExportFab
            | C::SetModel
            | C::SetOutline
            | C::FocusSelection
            | C::ShowSchematic
            | C::ShowBoard
            | C::ShowContext
            | C::ShowDesignators
            | C::ShowCode
            | C::ToggleTheme
            | C::SwitchLanguage
            | C::ToggleLeft
            | C::ToggleRight
            | C::PanelProject
            | C::PanelOutline
            | C::PanelSearch
            | C::PanelLibrary
            | C::PanelInspector
            | C::PanelFindings
            | C::PanelLayers
            | C::PanelSession
            | C::PanelQuote
            | C::PanelReady
            | C::PanelCurrent
            | C::SplitRight
            | C::SplitDown
            | C::CloseTab
            | C::GoToSource
            | C::CodeBeside
            | C::FormatFile
            | C::GoToView
            | C::SwitchRenderer
            | C::RendererBeside
            | C::FindingsTable
            | C::MergeConflicts
            | C::Compare
            | C::WasmModules
            | C::NextRegion
            | C::PrevRegion
            | C::OpenPalette => return false,
        }
        true
    }

    fn pin_hovered(&self) -> bool {
        self.hover.as_ref().is_some_and(|p| p.kind == PickKind::Pin)
    }

    /// Takes `tool` in hand; chosen again with `toggle`, puts it away.
    fn pick_tool(&mut self, tool: Tool, toggle: bool, cx: &mut Context<Self>) {
        let fits = match tool {
            Tool::Select | Tool::Pan => !self.is_picture(),
            Tool::Wire | Tool::NoConnect | Tool::Place => self.is_schematic(),
            Tool::Measure => true,
            Tool::Zone
            | Tool::Near
            | Tool::Route
            | Tool::MultiRoute
            | Tool::Drag
            | Tool::Tune
            | Tool::Gloss => self.is_board() && !self.is_device(cx),
        };
        if !fits {
            return;
        }
        if tool != Tool::Select {
            // In 3D the pointer turns the board.
            self.set_mode(Mode::Plan, cx);
        }
        let on_board = self.is_board();
        self.session.update(cx, |s, cx| {
            s.edit(cx, |c| {
                match c.view.tool == tool {
                    // As in other programs the key begins the next wire; Escape puts the tool away.
                    true if toggle && tool == Tool::Wire => c.new_wire(),
                    true if toggle || tool == Tool::Select => c.set_tool(Tool::Select),
                    true => {}
                    false => c.set_tool(tool),
                }
                if on_board {
                    let _ = c.refresh_layout();
                    c.take_selected_tracks()?;
                }
                Ok(())
            })
        });
        self.changed(cx);
    }

    fn section_command(&mut self, call: &Call, window: &mut Window, cx: &mut Context<Self>) {
        let axis = argument(&call.args, "axis");
        let percent = call.percent();
        let axis = match (axis, self.cut) {
            (Some(word), _) => AXES.iter().position(|a| *a == word),
            // Further along the axis it is cut across already.
            (None, Some((axis, _))) if percent.is_some() => Some(axis),
            (None, _) => return self.section_menu(call, window, cx),
        };
        self.set_mode(Mode::Orbit, cx);
        self.cut_open(axis.map(|axis| (axis, percent.unwrap_or(50))), cx);
    }

    fn section_menu(&mut self, call: &Call, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.menu_place(call);
        let now = self.cut.map(|(axis, _)| axis);
        let mut items = vec![MenuItem::Header(short_title(C::Section))];
        for (i, (word, name)) in AXES
            .iter()
            .zip([t!("section-x"), t!("section-y"), t!("section-z")])
            .enumerate()
        {
            let call = Call::by_hand(Some(at)).with("axis", word);
            items.push(self.entry(name, C::Section, call, cx).checked(now == Some(i)));
        }
        let off = Call::by_hand(Some(at)).with("axis", "off");
        items.push(
            self.entry(t!("section-off"), C::Section, off, cx)
                .checked(now.is_none()),
        );
        self.show_menu(items, at, window, cx);
    }

    /// Cuts the board open across an axis at a percentage of its length, or closes it.
    pub(super) fn cut_open(&mut self, cut: Option<(usize, i64)>, cx: &mut Context<Self>) {
        let axis = cut.map(|(axis, _)| axis);
        if axis.is_some() && self.cut.map(|(a, _)| a) != axis {
            self.face = axis;
        }
        self.cut = cut;
        self.changed(cx);
        if let Some((_, percent)) = cut {
            self.cut_slider
                .update(cx, |s, cx| s.set_value(percent as f64, cx));
        }
    }

    pub(super) fn pull_apart(&mut self, apart: Option<i64>, cx: &mut Context<Self>) {
        self.apart = apart;
        self.changed(cx);
        if let Some(percent) = apart {
            self.apart_slider
                .update(cx, |s, cx| s.set_value(percent as f64, cx));
        }
    }

    /// Where the scene is cut, in its own coordinates.
    pub(super) fn section_of(&self, scene: &zap_scene::Scene) -> Option<Section> {
        let (axis, percent) = self.cut?;
        let (low, high) = if axis == 2 {
            scene.heights()?
        } else {
            let (min, max) = scene.bounds_2d()?;
            if axis == 0 { (min.x, max.x) } else { (min.y, max.y) }
        };
        let along = i128::from(high.0 - low.0) * i128::from(percent) / 100;
        Some(Section {
            axis,
            at: Nm(low.0 + along as i64),
        })
    }

    /// Where a menu of a command opens: at the pointer, else in the canvas's corner.
    pub(super) fn menu_place(&self, call: &Call) -> Point<Pixels> {
        let corner = self.bounds.get().origin + point(px(INSET), px(INSET));
        call.at.unwrap_or(corner)
    }

    /// A menu entry that runs `command`.
    pub(super) fn entry(
        &self,
        label: SharedString,
        command: CommandId,
        call: Call,
        cx: &mut Context<Self>,
    ) -> MenuItem {
        let this = cx.entity().downgrade();
        MenuItem::action(label, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.invoke(command, &call, window, cx));
        })
    }

    /// The menu of the words an argument of `command` takes.
    fn words_menu(
        &mut self,
        command: CommandId,
        name: &str,
        words: &[&str],
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.menu_place(call);
        let mut items = vec![MenuItem::Header(short_title(command))];
        for word in words {
            let label = side(word);
            let call = Call::by_hand(Some(at)).with(name, word);
            items.push(self.entry(label, command, call, cx));
        }
        self.show_menu(items, at, window, cx);
    }

    /// `command` in a menu, as its button would be.
    pub(super) fn command_item(
        &self,
        command: CommandId,
        state: &State,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> MenuItem {
        let mut item = self
            .entry(menu_title(command), command, Call::by_hand(Some(at)), cx)
            .disabled(!tools::enabled(command, state))
            .checked(tools::pressed(command, state) == Some(true));
        if let Some(icon) = tools::icon(command) {
            item = item.icon(icon);
        }
        match command.canvas_keys().or(command.keys()) {
            Some(keys) => item.keys(keys),
            None => item,
        }
    }

    fn sheets_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let mut items = vec![MenuItem::Header(t!("sheet"))];
        items.extend(self.sheet_items(cx));
        self.show_menu(items, at, window, cx);
    }

    fn sheet_items(&self, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let now = self.sheet();
        let this = cx.entity().downgrade();
        let sheets = self.sheets.iter().map(|sheet| {
            let (this, path) = (this.clone(), sheet.clone());
            MenuItem::action(sheet_name(sheet), move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(CanvasEvent::Sheet(path.clone())));
            })
            .checked(*sheet == now)
        });
        sheets.collect()
    }

    /// The sheet shown; the root's for a canvas without sheets.
    fn sheet(&self) -> String {
        match &self.view {
            ViewKey::Schematic { sheet } => sheet.clone(),
            ViewKey::Board | ViewKey::File { .. } | ViewKey::Diff { .. } => String::new(),
        }
    }

    fn pieces(&self, control: Control, state: &State, cx: &App) -> Vec<Piece> {
        let piece = |command, label| Piece {
            command,
            icon: tools::icon(command),
            label,
            amount: false,
        };
        if control.commands().iter().all(|c| !tools::offered(*c, state.tool)) {
            return Vec::new();
        }
        match control {
            Control::Button(command) => vec![piece(command, None)],
            Control::Choice(all) => all
                .iter()
                .map(|command| Piece {
                    icon: None,
                    ..piece(*command, choice(*command))
                })
                .collect(),
            Control::Menu(command) => vec![piece(command, self.value(command, cx))],
            Control::Sheets if self.sheets.len() < 2 => Vec::new(),
            Control::Sheets => vec![Piece {
                icon: Some(IconName::File),
                ..piece(C::ShowSchematic, Some(sheet_name(&self.sheet())))
            }],
            Control::Amount(command) if tools::pressed(command, state) == Some(true) => vec![Piece {
                amount: true,
                ..piece(command, None)
            }],
            Control::Amount(_) => Vec::new(),
        }
    }

    /// The value a menu's button shows.
    fn value(&self, command: CommandId, cx: &App) -> Option<SharedString> {
        let grid = self.grid_settings(cx);
        Some(match command {
            C::GridStep if !grid.visible => t!("grid-off"),
            C::GridStep => length(grid.step, grid.unit).into(),
            C::SnapStep => length(grid.snap, grid.unit).into(),
            C::ActiveLayer => crate::model::copper_side(self.session.read(cx).client().layout.layer),
            C::Section => AXES[self.cut?.0].to_uppercase().into(),
            _ => {
                return super::routing::setting(
                    command,
                    &self.session.read(cx).client().layout.routing.settings,
                );
            }
        })
    }

    /// The controls of this view's toolbar that hold something now, with their group.
    fn controls(&self, state: &State, cx: &App) -> Vec<(&'static str, Vec<Piece>)> {
        tools::toolbar(self.tool_view())
            .iter()
            .flat_map(|group| group.controls.iter().map(|control| (group.id, *control)))
            .map(|(id, control)| (id, self.pieces(control, state, cx)))
            .filter(|(_, pieces)| !pieces.is_empty())
            .collect()
    }

    fn clicked(
        &mut self,
        command: CommandId,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The keys of the canvas work on after a click; someone who goes through the bar by keyboard stays there.
        if !matches!(event, ClickEvent::Keyboard(_)) || tools::mode(command).is_some() {
            self.focus.focus(window, cx);
        }
        let at = self.below_bar(event);
        if command == C::ShowSchematic {
            self.sheets_menu(at, window, cx);
        } else {
            self.invoke(command, &Call::by_hand(Some(at)), window, cx);
        }
    }

    /// Where a menu opens for a click in the bar: under it, so that the button and its tooltip stay in sight.
    fn below_bar(&self, event: &ClickEvent) -> Point<Pixels> {
        let at = event.position();
        point(at.x, at.y.max(self.bar.get().bottom()))
    }
    /// The menu of the controls from the `fitted`th on, which have no room in the bar.
    fn more_menu(&mut self, fitted: usize, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.tool_state(cx);
        let mut items = Vec::new();
        let mut group = "";
        for (id, pieces) in self.controls(&state, cx).into_iter().skip(fitted) {
            if group != id {
                items.push(MenuItem::Header(group_name(id)));
                group = id;
            }
            for piece in pieces {
                if piece.command == C::ShowSchematic {
                    items.extend(self.sheet_items(cx));
                } else if piece.amount {
                    for percent in [0, 25, 50, 75, 100] {
                        let call = Call::by_hand(Some(at)).percent_of(percent);
                        items.push(self.entry(format!("{percent} %").into(), piece.command, call, cx));
                    }
                } else {
                    items.push(self.command_item(piece.command, &state, at, cx));
                }
            }
        }
        self.show_menu(items, at, window, cx);
    }

    fn piece_element(&self, piece: Piece, state: &State, cx: &mut Context<Self>) -> AnyElement {
        let command = piece.command;
        if piece.amount {
            let slider = if command == C::Section {
                self.cut_slider.clone()
            } else {
                self.apart_slider.clone()
            };
            return div().w(px(SLIDER)).child(slider).into_any_element();
        }
        let id = ElementId::from(SharedString::from(format!("tool-{}", command.id())));
        let click = cx.listener(move |this: &mut Self, event: &ClickEvent, window, cx| {
            this.clicked(command, event, window, cx)
        });
        let tip = if command == C::ShowSchematic {
            t!("sheet")
        } else {
            short_title(command)
        };
        let on = tools::pressed(command, state);
        let enabled = tools::enabled(command, state);
        let keys = command.canvas_keys().or(command.keys());
        match (piece.label, piece.icon) {
            (None, Some(icon)) => IconButton::new(id, icon, tip)
                .size(ButtonSize::Small)
                .disabled(!enabled)
                .when_some(on, IconButton::selected)
                .when_some(keys, IconButton::keys)
                .on_click(click)
                .into_any_element(),
            (label, icon) => {
                let label = label.unwrap_or_default();
                Button::new(id, label.clone())
                    .name(format!("{tip}: {label}"))
                    .ghost()
                    .size(ButtonSize::Small)
                    .tooltip(tip)
                    .disabled(!enabled)
                    .when_some(icon, Button::icon)
                    .when_some(on, Button::selected)
                    .when_some(keys, Button::keys)
                    .on_click(click)
                    .into_any_element()
            }
        }
    }

    /// The width of a piece as [`Self::piece_element`] draws it.
    fn piece_width(&self, piece: &Piece, window: &Window, cx: &App) -> f32 {
        if piece.amount {
            SLIDER
        } else {
            button_width(piece.label.as_ref(), piece.icon.is_some(), window, cx)
        }
    }

    /// The toolbar of the view: as many controls as have room, the rest in a menu; the focus chip at the right.
    pub(super) fn view_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let state = self.tool_state(cx);
        let controls = self.controls(&state, cx);
        let gap = f32::from(t.spacing.sm);
        let within = f32::from(t.spacing.xxs);
        // Between two groups there is a line with a gap on both sides.
        let between = 2.0 * gap + 1.0;
        let mut group = controls.first().map_or("", |(id, _)| id);
        let widths: Vec<f32> = controls
            .iter()
            .enumerate()
            .map(|(i, (id, pieces))| {
                let all: f32 = pieces.iter().map(|p| self.piece_width(p, window, cx)).sum();
                let before = match std::mem::replace(&mut group, id) == *id {
                    _ if i == 0 => 0.0,
                    true => within,
                    false => between,
                };
                before + all + within * pieces.len().saturating_sub(1) as f32
            })
            .collect();
        let across = match f32::from(self.bar.get().size.width) {
            // Not laid out yet.
            w if w <= 0.0 => f32::from(window.viewport_size().width),
            w => w,
        };
        let chip = self.focus_chip(across * 0.4, window, cx);
        let taken = chip.as_ref().map_or(0.0, |(width, _)| width + gap);
        let more = between + f32::from(t.metrics.control_height * 3 / 4);
        let fitted = tools::fitting(&widths, across - 3.0 * gap - taken, more);
        let hidden = fitted < controls.len();
        let mut bar = Toolbar::new()
            .label(t!("tools-view"))
            .track_focus(&self.bar_focus);
        let mut shown: Vec<(&'static str, Vec<AnyElement>)> = Vec::new();
        for (id, pieces) in controls.into_iter().take(fitted) {
            let elements = pieces
                .into_iter()
                .map(|piece| self.piece_element(piece, &state, cx));
            match shown.last_mut().filter(|(last, _)| *last == id) {
                Some((_, group)) => group.extend(elements),
                None => shown.push((id, elements.collect())),
            }
        }
        for (id, elements) in shown {
            bar = bar.group(ToolbarGroup::new().label(id, group_name(id)).children(elements));
        }
        if hidden {
            let open = cx.listener(move |this: &mut Self, event: &ClickEvent, window, cx| {
                this.more_menu(fitted, this.below_bar(event), window, cx)
            });
            bar = bar.group(
                ToolbarGroup::new().child(
                    IconButton::new("tools-more", IconName::Ellipsis, t!("tools-more"))
                        .size(ButtonSize::Small)
                        .on_click(open),
                ),
            );
        }
        if let Some((_, chip)) = chip {
            bar = bar.end(chip);
        }
        div()
            .id("view-toolbar")
            .relative()
            .flex_none()
            .w_full()
            .overflow_hidden()
            .child(bar)
            .child(track_bounds(self.bar.clone()))
            .into_any_element()
    }

    /// The columns of the tool palette and how wide it is; `None` for a view without one.
    fn palette_size(&self, cx: &App) -> Option<(usize, f32)> {
        let count = tools::palette(self.tool_view()).len();
        if count == 0 {
            return None;
        }
        let t = theme(cx);
        let gap = f32::from(t.spacing.xxs);
        let frame = 2.0 * (f32::from(t.spacing.xs) + 1.0);
        let cell = f32::from(t.metrics.control_height) + gap;
        let height = f32::from(self.bounds.get().size.height);
        let columns = if height > 0.0 {
            tools::columns(count, height - 2.0 * INSET - frame + gap, cell)
        } else {
            // Not laid out yet.
            1
        };
        Some((columns, columns as f32 * (cell + KEY) - gap + frame))
    }

    /// How much of the canvas's left the palette covers.
    pub(super) fn palette_room(&self, cx: &App) -> f32 {
        self.palette_size(cx).map_or(0.0, |(_, width)| width + INSET)
    }
    /// The tools that are used with the pointer, down the canvas's left edge.
    pub(super) fn tool_palette(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let offered = tools::palette(self.tool_view());
        let (_, across) = self.palette_size(cx)?;
        let t = theme(cx);
        let state = self.tool_state(cx);
        let side = f32::from(t.metrics.control_height);
        let buttons = offered.iter().filter_map(|&command| {
            let id = ElementId::from(SharedString::from(format!("palette-{}", command.id())));
            let click = cx.listener(move |this: &mut Self, event: &ClickEvent, window, cx| {
                this.clicked(command, event, window, cx)
            });
            let keys = command.canvas_keys().or(command.keys());
            let button = IconButton::new(id, tools::icon(command)?, short_title(command))
                .disabled(!tools::enabled(command, &state))
                .when_some(tools::pressed(command, &state), IconButton::selected)
                .when_some(keys, IconButton::keys)
                .on_click(click);
            let short = command
                .canvas_keys()
                .map(|key| if key == "escape" { "esc" } else { key });
            let hint = div()
                .text_size(px(10.))
                .text_color(color(t.colors.text_muted))
                .children(short);
            Some(
                div()
                    .w(px(side + KEY))
                    .flex()
                    .items_center()
                    .gap(px(1.))
                    .child(button)
                    .child(hint),
            )
        });
        Some(
            div()
                .id("tool-palette")
                .role(gpui::Role::Toolbar)
                .aria_label(t!("tools-pointer"))
                .absolute()
                .top(px(INSET))
                .left(px(INSET))
                .w(px(across))
                .p(px16(t.spacing.xs))
                .gap(px16(t.spacing.xxs))
                .flex()
                .flex_wrap()
                .rounded(px16(t.radii.md))
                .border_1()
                .border_color(color(t.colors.border))
                .bg(color(t.colors.surface))
                .occlude()
                .children(buttons)
                .into_any_element(),
        )
    }

    /// Whether the view draws something of this name.
    pub fn shows(&self, name: &str, cx: &App) -> bool {
        let scenes = &self.session.read(cx).client().replica().scenes;
        scenes
            .get(&self.view)
            .is_some_and(|scene| scene.picks.iter().any(|(_, pick)| within(&pick.name, name)))
    }

    /// Shows everything when what is called `name` lies outside the plan view as it is.
    pub fn bring_into_sight(&mut self, name: &str, cx: &mut Context<Self>) {
        let out = {
            let client = self.session.read(cx).client();
            let extent = self
                .scene
                .as_ref()
                .zip(client.replica().scenes.get(&self.view))
                .and_then(|(scene, snapshot)| {
                    crate::model::overlay::extent(scene, snapshot, &[name.to_owned()])
                });
            extent
                .zip(self.plan_camera(cx))
                .is_some_and(|((min, max), camera)| {
                    let viewport = self.client_viewport();
                    [min, max].into_iter().any(|corner| {
                        let (x, y) = crate::model::labels::to_screen(&camera, viewport, corner);
                        x < 0.0 || y < 0.0 || x > viewport.width as f32 || y > viewport.height as f32
                    })
                })
        };
        if out && self.mode == Mode::Plan {
            self.fit(cx);
        }
    }
}

/// The width of a small button of a bar, with an icon or a label or both.
pub(crate) fn button_width(label: Option<&SharedString>, icon: bool, window: &Window, cx: &App) -> f32 {
    let t = theme(cx);
    let Some(label) = label else {
        return f32::from(t.metrics.control_height * 3 / 4);
    };
    let icon = if icon {
        f32::from(t.metrics.icon + t.spacing.sm)
    } else {
        0.0
    };
    // The padding and the border on both sides.
    text_width(label, window, cx) + icon + f32::from(2 * t.spacing.sm + 2)
}
/// The width of `text` on a button.
pub(super) fn text_width(text: &SharedString, window: &Window, cx: &App) -> f32 {
    let t = theme(cx);
    let mut font = window.text_style().font();
    font.family = t.text.sans_family.into();
    font.weight = gpui::FontWeight(f32::from(t.text.body.weight));
    let run = TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.clone(), px16(t.text.body.size), &[run], None);
    f32::from(line.width()).ceil()
}

fn sheet_name(sheet: &str) -> SharedString {
    if sheet.is_empty() {
        t!("sheet-main")
    } else {
        t!("sheet-named", name = sheet)
    }
}

/// A side of the board, as the commands name it.
fn side(word: &str) -> SharedString {
    match word {
        "corner" => t!("side-corner"),
        "top" => t!("side-top"),
        "bottom" => t!("side-bottom"),
        "front" => t!("side-front"),
        "back" => t!("side-back"),
        "left" => t!("side-left"),
        "right" => t!("side-right"),
        other => other.to_owned().into(),
    }
}

/// The word on the button of a choice.
fn choice(command: CommandId) -> Option<SharedString> {
    Some(match command {
        C::CopperByLayer => t!("copper-layers"),
        C::CopperByNet => t!("copper-nets"),
        C::CopperMixed => t!("copper-mixed"),
        _ => return None,
    })
}

/// What a group of a toolbar is called.
fn group_name(id: &str) -> SharedString {
    match id {
        "sheet" => t!("sheet"),
        "selection" => t!("tools-selection"),
        "canvas" => t!("tools-canvas"),
        "focus" => t!("tools-focus"),
        "beside" => t!("tools-beside"),
        "layer" => t!("tools-layer"),
        "track" => t!("tools-track"),
        "copper" => t!("tools-copper"),
        "align" => t!("tools-align"),
        "routing" => t!("tools-routing"),
        "look" => t!("tools-look"),
        "section" => t!("tools-section"),
        "explode" => t!("tools-explode"),
        "code" => t!("code"),
        other => other.to_owned().into(),
    }
}
