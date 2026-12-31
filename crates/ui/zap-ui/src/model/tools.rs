//! The tools each view offers, as data: what its toolbar and its tool palette hold, in which order, and what each
//! can do now. Every tool is a command of the registry ([`zap_protocol::command`]), so the command palette, a key and
//! an agent run the same. Nothing here touches GPUI state.

use zap_client::layout::walk::Copper;
use zap_client::{BoardMode, Tool};
use zap_protocol::CommandId;
use zap_protocol::command::View;
use zap_protocol::scene::SceneSnapshot;
use zap_scene::LayerRole;

use crate::kit::IconName;

/// One control of a toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// Runs the command.
    Button(CommandId),
    /// One of several, all in sight.
    Choice(&'static [CommandId]),
    /// Opens a menu of values and shows the one in use; the command without arguments opens it too.
    Menu(CommandId),
    /// The sheet shown.
    Sheets,
    /// How far a command that is on goes, 0 to 100 percent.
    Amount(CommandId),
}

impl Control {
    pub fn commands(self) -> Vec<CommandId> {
        match self {
            Control::Button(c) | Control::Menu(c) | Control::Amount(c) => vec![c],
            Control::Choice(all) => all.to_vec(),
            Control::Sheets => vec![C::ShowSchematic],
        }
    }
}

/// Controls that belong together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    /// Its element id; `tools-<id>` is its name for screen readers.
    pub id: &'static str,
    pub controls: &'static [Control],
}

const fn group(id: &'static str, controls: &'static [Control]) -> Group {
    Group { id, controls }
}

use CommandId as C;
use Control::{Amount, Button, Choice, Menu, Sheets};

const FOCUS: Group = group("focus", &[Button(C::FocusSelection), Button(C::FollowFocus)]);
const PLAN: Group = group("canvas", &[Menu(C::GridStep), Menu(C::SnapStep), Button(C::Fit)]);
const BESIDE: Group = group("beside", &[Button(C::CodeBeside)]);
const COPPER: Group = group(
    "copper",
    &[Choice(&[C::CopperByLayer, C::CopperByNet, C::CopperMixed])],
);

/// The toolbar of `view`, the most needed first: what does not fit goes into a menu from the end.
pub fn toolbar(view: View) -> &'static [Group] {
    match view {
        View::Schematic => {
            const {
                &[
                    group("sheet", &[Sheets]),
                    group(
                        "selection",
                        &[
                            Button(C::RotateSelection),
                            Button(C::MirrorSelection),
                            Button(C::ExpandBlock),
                            Button(C::Rename),
                            Button(C::LabelNet),
                            Button(C::Probe),
                            Button(C::DeleteSelection),
                        ],
                    ),
                    PLAN,
                    FOCUS,
                    BESIDE,
                ]
            }
        }
        View::Board => {
            const {
                &[
                    group("layer", &[Menu(C::ActiveLayer), Button(C::SingleLayer)]),
                    group(
                        "track",
                        &[
                            Menu(C::RouteMode),
                            Menu(C::RouteWidth),
                            Menu(C::ViaSize),
                            Button(C::FlipBend),
                            Menu(C::TuneLength),
                            Menu(C::TuneTolerance),
                            Menu(C::TuneShape),
                        ],
                    ),
                    COPPER,
                    group(
                        "selection",
                        &[
                            Button(C::RotateParts),
                            Button(C::FlipSide),
                            Button(C::ToggleLock),
                            Button(C::DeleteSelection),
                            Button(C::SetModel),
                        ],
                    ),
                    PLAN,
                    FOCUS,
                    group(
                        "align",
                        &[
                            Button(C::AlignX),
                            Button(C::AlignY),
                            Button(C::Row),
                            Button(C::Column),
                        ],
                    ),
                    group(
                        "routing",
                        &[
                            Button(C::RouteNetAuto),
                            Button(C::RemoveTracks),
                            Button(C::RemoveConstraints),
                            Button(C::SetOutline),
                        ],
                    ),
                    BESIDE,
                ]
            }
        }
        View::Board3d => {
            const {
                &[
                    group(
                        "model",
                        &[
                            Button(C::SetModel),
                            Button(C::PreviousModel),
                            Button(C::NextModel),
                        ],
                    ),
                    group("look", &[Menu(C::LookFrom), Button(C::Fit)]),
                    group("section", &[Menu(C::Section), Amount(C::Section)]),
                    group("explode", &[Button(C::Explode), Amount(C::Explode)]),
                    COPPER,
                    FOCUS,
                    BESIDE,
                ]
            }
        }
        View::Code => const { &[group("code", &[Button(C::FormatFile), Button(C::GoToView)])] },
        View::Image => const { &[PLAN] },
        View::Other => &[],
    }
}

/// The tool palette at the left edge of the canvas: what is done with the pointer, and what starts it.
pub fn palette(view: View) -> &'static [CommandId] {
    match view {
        View::Schematic => &[
            C::SelectTool,
            C::WireTool,
            C::InsertPart,
            C::AddPort,
            C::NoConnect,
            C::MeasureTool,
        ],
        View::Board => &[
            C::SelectTool,
            C::RouteTool,
            C::MultiRouteTool,
            C::DragTool,
            C::TuneTool,
            C::GlossTool,
            C::SwitchLayer,
            C::ZoneTool,
            C::NearTool,
            C::MeasureTool,
        ],
        View::Image => &[C::MeasureTool],
        // In 3D the pointer turns the board.
        View::Board3d | View::Code | View::Other => &[],
    }
}

/// Whether `command` takes the crosshair to copper of the board.
pub fn walks(command: CommandId) -> bool {
    command == C::GoToCopper || Copper::of(command).is_some()
}
/// The cursor mode a command puts the canvas in.
pub fn mode(command: CommandId) -> Option<Tool> {
    Some(match command {
        C::SelectTool => Tool::Select,
        C::WireTool => Tool::Wire,
        C::InsertPart => Tool::Place,
        C::NoConnect => Tool::NoConnect,
        C::RouteTool => Tool::Route,
        C::MultiRouteTool => Tool::MultiRoute,
        C::DragTool => Tool::Drag,
        C::TuneTool => Tool::Tune,
        C::GlossTool => Tool::Gloss,
        C::ZoneTool => Tool::Zone,
        C::NearTool => Tool::Near,
        C::MeasureTool => Tool::Measure,
        _ => return None,
    })
}

pub fn icon(command: CommandId) -> Option<IconName> {
    Some(match command {
        C::SelectTool => IconName::Pointer,
        C::WireTool => IconName::Spline,
        C::InsertPart => IconName::Cpu,
        C::AddPort => IconName::LogIn,
        C::NoConnect => IconName::Ban,
        C::RouteTool => IconName::Route,
        C::MultiRouteTool => IconName::Cable,
        C::DragTool => IconName::Move,
        C::TuneTool => IconName::Waveform,
        C::GlossTool => IconName::Spline,
        C::RouteMode => IconName::Settings,
        C::FlipBend => IconName::CornerDownRight,
        C::RouteWidth => IconName::Minus,
        C::ViaSize => IconName::Via,
        C::TuneLength => IconName::Ruler,
        C::TuneTolerance => IconName::ArrowUpDown,
        C::TuneShape => IconName::Waveform,
        C::SwitchLayer => IconName::Via,
        C::ZoneTool => IconName::Zone,
        C::NearTool => IconName::SquarePlus,
        C::MeasureTool => IconName::Ruler,
        C::RotateSelection | C::RotateParts => IconName::RotateCw,
        C::MirrorSelection => IconName::FlipHorizontal,
        C::FlipSide => IconName::FlipVertical,
        C::ToggleLock => IconName::Lock,
        C::Rename => IconName::Pencil,
        C::LabelNet => IconName::Tag,
        C::Probe => IconName::Waveform,
        C::ExpandBlock => IconName::Explode,
        C::DeleteSelection => IconName::Trash,
        C::AlignX => IconName::AlignX,
        C::AlignY => IconName::AlignY,
        C::Row => IconName::DistributeRow,
        C::Column => IconName::DistributeColumn,
        C::RouteNetAuto => IconName::Wand,
        C::RemoveTracks => IconName::Eraser,
        C::RemoveConstraints => IconName::Unlink,
        C::MoveToModule => IconName::Library,
        C::SwapPins => IconName::ArrowUpDown,
        C::SetOutline => IconName::Frame,
        C::SetModel => IconName::Box,
        C::PreviousModel => IconName::ChevronLeft,
        C::NextModel => IconName::ChevronRight,
        C::ActiveLayer => IconName::Layers,
        C::SingleLayer => IconName::LayersTwo,
        C::Toggle3d => IconName::Box,
        C::LookFrom => IconName::Video,
        C::Section => IconName::Scissors,
        C::Explode => IconName::Explode,
        C::GridStep => IconName::Grid,
        C::SnapStep => IconName::Magnet,
        C::Fit => IconName::Maximize,
        C::FocusSelection => IconName::Focus,
        C::FollowFocus => IconName::Link,
        C::CodeBeside => IconName::CodeXml,
        C::FormatFile => IconName::Format,
        C::GoToView => IconName::Eye,
        C::Undo => IconName::Undo,
        C::Redo => IconName::Redo,
        C::Check => IconName::Play,
        C::GenerateDocumentation => IconName::FileText,
        C::AddPart => IconName::Library,
        C::ExportFab => IconName::Download,
        C::SetOrder => IconName::Settings,
        C::Solve => IconName::Lock,
        C::ChoosePart => IconName::Cpu,
        C::ToggleTheme => IconName::Moon,
        C::OpenPalette => IconName::Command,
        _ => return None,
    })
}

/// What the tools look at to know what they can do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub writer: bool,
    pub tool: Tool,
    /// The first bend of a track goes the other way.
    pub flipped: bool,
    /// The selected instances and nets.
    pub parts: usize,
    /// The one part selected lies in a module below the board.
    pub is_inside: bool,
    pub nets: usize,
    /// The selected block of a sheet, and whether it is drawn open.
    pub block: Option<bool>,
    /// A track of the board is selected.
    pub track: bool,
    pub board_mode: BoardMode,
    /// The copper layer worked on is shown alone.
    pub single_layer: bool,
    /// The canvas follows the focus set in the other one.
    pub following: bool,
    pub in_3d: bool,
    /// The board view shows a device of several boards.
    pub device: bool,
    /// How many placements the 3D model tried on a part has.
    pub placements: usize,
    pub cut: bool,
    pub exploded: bool,
}

/// Whether `command` has something to act on and the person may run it.
pub fn enabled(command: CommandId, state: &State) -> bool {
    let has_target = match command {
        C::RotateSelection
        | C::MirrorSelection
        | C::RotateParts
        | C::FlipSide
        | C::ToggleLock
        | C::EditParts
        | C::ChoosePart
        | C::RemoveConstraints => state.parts > 0,
        C::FindSimilar => state.parts == 1,
        // The panel compares models for one part.
        C::SetModel | C::SwapPins => state.parts == 1,
        // The module is that of the part.
        C::MoveToModule => state.parts == 1 && state.is_inside,
        C::PreviousModel | C::NextModel => state.placements > 1,
        C::AlignX | C::AlignY | C::Row | C::Column => state.parts > 1,
        C::LabelNet | C::NameNet | C::JoinNets | C::RemoveTracks | C::Probe => state.nets > 0,
        C::ExpandBlock => state.block.is_some(),
        C::Rename | C::FocusSelection => state.parts + state.nets > 0,
        C::DeleteSelection => state.parts + state.nets > 0 || state.track,
        _ => true,
    };
    has_target && !(state.device && is_of_one_board(command)) && (state.writer || !command.spec().writes)
}

/// Whether `scene`, the board view, shows a device of several boards: boxes where things stand, and no copper.
pub fn is_device(scene: &SceneSnapshot) -> bool {
    !scene.layers.is_empty() && scene.layers.iter().all(|l| l.info.role == LayerRole::Outline)
}

/// Whether `command` works on the layers and the layout file of one board, which a device does not have.
fn is_of_one_board(command: CommandId) -> bool {
    matches!(
        command,
        C::RouteTool
            | C::MultiRouteTool
            | C::DragTool
            | C::TuneTool
            | C::GlossTool
            | C::SwitchLayer
            | C::ZoneTool
            | C::NearTool
            | C::ActiveLayer
            | C::SingleLayer
            | C::CopperByLayer
            | C::CopperByNet
            | C::CopperMixed
            | C::RotateParts
            | C::FlipSide
            | C::ToggleLock
            | C::AlignX
            | C::AlignY
            | C::Row
            | C::Column
            | C::RouteNetAuto
            | C::RemoveTracks
            | C::RemoveConstraints
            | C::SetOutline
            // What goes apart are the layers of a stackup and the parts on it.
            | C::Explode
    )
}

/// Whether the toolbar has room for `command` now: how a tool works is asked while it is in hand.
pub fn offered(command: CommandId, tool: Tool) -> bool {
    let draws = matches!(tool, Tool::Route | Tool::MultiRoute);
    match command {
        C::RouteMode => draws || tool == Tool::Drag,
        C::RouteWidth | C::FlipBend => draws,
        C::ViaSize => tool == Tool::Route,
        C::TuneLength | C::TuneTolerance | C::TuneShape => tool == Tool::Tune,
        _ => true,
    }
}
/// Whether a command that switches something is on; `None` for one that just runs.
pub fn pressed(command: CommandId, state: &State) -> Option<bool> {
    if let Some(mode) = mode(command) {
        return Some(state.tool == mode);
    }
    Some(match command {
        C::SingleLayer => state.single_layer,
        C::CopperByLayer => state.board_mode == BoardMode::Layers,
        C::CopperByNet => state.board_mode == BoardMode::Nets,
        C::CopperMixed => state.board_mode == BoardMode::Mixed,
        C::FlipBend => state.flipped,
        C::FollowFocus => state.following,
        C::Toggle3d => state.in_3d,
        C::ExpandBlock => state.block == Some(true),
        C::Section => state.cut,
        C::Explode => state.exploded,
        _ => return None,
    })
}

/// How many of `widths` fit into `room` from the start. When not all do, `more` (the button that holds the rest) has
/// to fit too.
pub fn fitting(widths: &[f32], room: f32, more: f32) -> usize {
    if widths.iter().sum::<f32>() <= room {
        return widths.len();
    }
    let mut left = room - more;
    widths
        .iter()
        .take_while(|w| {
            left -= **w;
            left >= 0.0
        })
        .count()
}

/// How many columns `count` tools take in a palette `height` high whose cells are `cell` high.
pub fn columns(count: usize, height: f32, cell: f32) -> usize {
    let rows = ((height / cell).floor() as usize).max(1);
    count.div_ceil(rows).max(1)
}

#[cfg(test)]
mod tests;
