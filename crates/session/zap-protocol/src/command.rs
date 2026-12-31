//! The command registry (docs 20, "The command registry"): everything a person can do by a menu, the palette or a key,
//! declared once. The editor client lists and binds the entries; MCP, HTTP and the command line offer each as
//! `command.<id>`.

use serde_json::Value;

use crate::Role;
use crate::registry::{ArgKind, ArgSpec, Args, RegistryError, optional, read_args, required};

/// Where a command makes sense.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Everywhere in the window.
    Global,
    Schematic,
    /// The board in the plan view and in 3D.
    Board,
    /// The canvases that draw the design: a sheet or the board, not the image of a file.
    Design,
    /// Every canvas in its plan view: what has rulers and a grid.
    Plan,
    /// The board in 3D.
    Space,
    /// A file shown as code.
    Code,
}

/// What a tab of the editor shows, as far as the tools it offers go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum View {
    Schematic,
    Board,
    Board3d,
    Code,
    /// The image of a fabrication file.
    Image,
    /// Everything without tools of its own: forms, tables, lists.
    Other,
}

impl View {
    pub const ALL: [View; 6] = [
        View::Schematic,
        View::Board,
        View::Board3d,
        View::Code,
        View::Image,
        View::Other,
    ];
}

impl Scope {
    /// Whether its commands do something in `view`.
    pub fn covers(self, view: View) -> bool {
        match self {
            Scope::Global => true,
            Scope::Schematic => view == View::Schematic,
            Scope::Board => matches!(view, View::Board | View::Board3d),
            Scope::Design => matches!(view, View::Schematic | View::Board | View::Board3d),
            Scope::Plan => matches!(view, View::Schematic | View::Board | View::Image),
            Scope::Space => view == View::Board3d,
            Scope::Code => view == View::Code,
        }
    }
}

/// What running a command does, and so how someone without a window runs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invoke {
    /// Asks the query of this name.
    Query(&'static str),
    /// Changes the design with one transaction of whoever runs it: with their rights, a proposal of who may only
    /// propose. In the editor its arguments come from the selection and a form.
    Edit,
    /// Changes what a person sees and never the design. Run by someone else it acts on that person's editor
    /// ([`crate::Request::Command`]).
    Screen,
}

/// A key binding in GPUI keystroke syntax: on macOS and elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub mac: &'static str,
    pub other: &'static str,
}

impl Shortcut {
    /// The one of the platform this is compiled for (the browser is not macOS: it keeps most of a Mac's cmd keys to
    /// itself).
    pub const fn here(self) -> &'static str {
        if cfg!(target_os = "macos") {
            self.mac
        } else {
            self.other
        }
    }
}

/// One entry of the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    /// The stable id (`edit.undo`).
    pub id: &'static str,
    pub label: &'static str,
    /// The keys that run it from anywhere.
    pub shortcut: Option<Shortcut>,
    /// The key while the canvas has the focus.
    pub canvas_key: Option<&'static str>,
    pub scope: Scope,
    pub invoke: Invoke,
    /// Takes the hand of someone who changes the design (every [`Invoke::Edit`], and the tools that draw one).
    pub writes: bool,
    pub args: &'static [ArgSpec],
}

const fn spec(id: &'static str, label: &'static str) -> CommandSpec {
    CommandSpec {
        id,
        label,
        shortcut: None,
        canvas_key: None,
        scope: Scope::Global,
        invoke: Invoke::Screen,
        writes: false,
        args: &[],
    }
}

impl CommandSpec {
    const fn keys(mut self, mac: &'static str, other: &'static str) -> CommandSpec {
        self.shortcut = Some(Shortcut { mac, other });
        self
    }

    const fn key(self, key: &'static str) -> CommandSpec {
        self.keys(key, key)
    }

    const fn canvas(mut self, key: &'static str) -> CommandSpec {
        self.canvas_key = Some(key);
        self
    }

    const fn on(mut self, scope: Scope) -> CommandSpec {
        self.scope = scope;
        self
    }

    const fn edit(mut self, args: &'static [ArgSpec]) -> CommandSpec {
        self.invoke = Invoke::Edit;
        self.writes = true;
        self.args = args;
        self
    }

    /// A tool that starts drawing a change.
    const fn tool(mut self) -> CommandSpec {
        self.writes = true;
        self
    }

    const fn query(mut self, name: &'static str) -> CommandSpec {
        self.invoke = Invoke::Query(name);
        self
    }

    const fn takes(mut self, args: &'static [ArgSpec]) -> CommandSpec {
        self.args = args;
        self
    }

    /// The arguments of a call from outside the window: for a [`Invoke::Screen`] command also whose window.
    pub fn call_args(&self) -> Vec<ArgSpec> {
        let mut args = self.args.to_vec();
        if self.invoke == Invoke::Screen {
            args.push(TO);
        }
        args
    }
}

/// Whose editor a [`Invoke::Screen`] command acts on.
pub const TO: ArgSpec = optional(
    "to",
    ArgKind::Text,
    "The participant whose editor shows it; the person who writes by default.",
);
const SHEET: ArgSpec = optional(
    "sheet",
    ArgKind::Path,
    "The instance whose sheet it is on; the root's by default.",
);
const SYMBOLS: &[ArgSpec] = &[
    required("paths", ArgKind::Paths, "The symbols, by design path."),
    SHEET,
];
const PARTS: &[ArgSpec] = &[required("paths", ArgKind::Paths, "The parts, by design path.")];
/// Of a command that switches something.
const ON: &[ArgSpec] = &[optional(
    "on",
    ArgKind::Flag,
    "On or off; the other of what it is now by default.",
)];
const STEP: &[ArgSpec] = &[optional(
    "step",
    ArgKind::Length,
    "The step with its unit (`0.5mm`, `50mil`); without it the editor asks.",
)];
const ROW: &[ArgSpec] = &[required(
    "paths",
    ArgKind::Paths,
    "Two parts or more, by design path.",
)];

/// The primary modifier with `keys`: cmd on macOS, ctrl elsewhere.
macro_rules! primary {
    ($spec:expr, $keys:literal) => {
        $spec.keys(concat!("cmd-", $keys), concat!("ctrl-", $keys))
    };
}

/// A list of arguments that lives as long as the program.
macro_rules! args {
    ($($arg:expr),* $(,)?) => {
        const { &[$($arg),*] }
    };
}
macro_rules! commands {
    ($($(#[$doc:meta])* $variant:ident = $spec:expr,)*) => {
        /// A command, by its place in the registry.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum CommandId {
            $($(#[$doc])* $variant,)*
        }

        impl CommandId {
            /// In palette order.
            pub const ALL: [CommandId; [$(stringify!($variant)),*].len()] = [$(CommandId::$variant),*];

            pub const fn spec(self) -> CommandSpec {
                match self {
                    $(CommandId::$variant => const { $spec },)*
                }
            }
        }
    };
}

commands! {
    OpenFile = primary!(spec("file.open", "File: Open File…"), "p")
        .takes(args![optional("path", ArgKind::Path, "The project file; without it the editor asks.")]),
    Check = spec("design.check", "Design: Check").key("f7").query("findings"),
    RunTests = spec("design.test", "Design: Run Tests").key("shift-f7").query("tests")
        .takes(args![
            optional("name", ArgKind::Text, "Only the tests whose name contains this."),
            optional("probes", ArgKind::Paths, "Nets whose voltages over time are wanted too; in the editor those with a probe."),
        ]),
    Probe = spec("design.probe", "Design: Probe the Selected Net / Remove Its Probe").takes(args![
        optional("net", ArgKind::Path, "The net whose voltage over time the tests show, as the module under test names it; the person's selection by default."),
        optional("on", ArgKind::Flag, "Put the probe on it or take it off; the other of what it is now by default."),
    ]),
    ClearProbes = spec("design.clear_probes", "Design: Remove All Probes"),
    Undo = primary!(spec("edit.undo", "Edit: Undo"), "z").edit(args![]),
    Redo = primary!(spec("edit.redo", "Edit: Redo"), "shift-z").edit(args![]),
    InsertPart = spec("design.insert_part", "Design: Insert Part…").canvas("a").on(Scope::Schematic).edit(args![
        required("component", ArgKind::Text, "The component to insert, as the `import` of `query.parts` names it (`std::passive::Resistor`)."),
        optional("name", ArgKind::Text, "The name of the instance; the next free one by default."),
        optional("value", ArgKind::Text, "Its `value` as a Zap expression (`10kΩ ± 1%`)."),
    ]),
    AddPart = spec("design.add_part", "Design: Take a Library Part Into the Project…").edit(args![
        required("source", ArgKind::Text, "The library, as `query.parts` names it (`kicad`)."),
        required("id", ArgKind::Text, "The part or land pattern in it (`Regulator_Linear:AP2112K-3.3`)."),
    ]),
    AddPort = spec("design.add_port", "Design: Add Port…")
        .edit(args![required("name", ArgKind::Text, "The name of the port of the root component.")]),
    AddNet = spec("design.add_net", "Design: Add Net…")
        .edit(args![required("name", ArgKind::Text, "The name of the net of the root component.")]),
    AddCheck = spec("design.add_check", "Design: Add Check…")
        .edit(args![required("condition", ArgKind::Text, "What must hold, as a Zap expression (`r1.value <= 10kΩ`).")]),
    FindSimilar = spec("design.find_similar", "Design: Find Similar Parts…").canvas("shift-f").on(Scope::Design)
        .query("similar").takes(args![
            optional("like", ArgKind::Path, "A part the others are like, by its design path; the selected one by default."),
            optional("param", ArgKind::Text, "Say where each part has this parameter from."),
        ]),
    EditParts = spec("design.edit_parts", "Design: Edit Selected Parts Together…").canvas("shift-e").on(Scope::Design)
        .edit(args![
            required("paths", ArgKind::Paths, "The parts, by design path, as `query.similar` lists them."),
            required("param", ArgKind::Text, "The parameter (`value`, `package`)."),
            required("value", ArgKind::Text, "Its new value as a Zap expression (`220nF ± 10%`). It is written where each part has its value from; what comes from a `default` or a calculation stays and is reported."),
        ]),
    ImportDrawing = spec("design.import_drawing", "Design: Import Drawing or Picture (DXF, SVG, PNG, JPEG)…").edit(args![
        required("path", ArgKind::Path, "The DXF, SVG, PNG or JPEG file in the project (`assets/logo.svg`)."),
        required("as", ArgKind::Text, "What it becomes: outline, silkscreen, copper or symbol."),
        optional("layer", ArgKind::Text, "Only this layer (DXF), or the object or group of this id or label (SVG)."),
        optional("block", ArgKind::Text, "This block of a DXF file."),
        optional("unit", ArgKind::Text, "The length of one unit of the drawing (`1mm`), instead of what the file states."),
        optional("fit", ArgKind::Text, "Scaled evenly into a box of this width and height (`12mm 6mm`)."),
        optional("at", ArgKind::Text, "Where the origin of the drawing goes (`26mm 31mm`)."),
        optional("side", ArgKind::Text, "The side for silkscreen and copper, top or bottom; top by default."),
        optional("draw", ArgKind::Text, "What is drawn on silkscreen and copper: painted (as the file paints it, the default for SVG and pictures), closed (the area inside the outlines) or lines (the default for DXF)."),
        optional("width", ArgKind::Text, "The width of lines (`0.2mm`)."),
        optional("net", ArgKind::Path, "The net of copper; copper without one is a logo."),
        optional("name", ArgKind::Text, "The name of the shape; one that exists is replaced. A new one by default."),
        optional("in", ArgKind::Text, "The symbol a line belongs to, for `as` symbol."),
        optional("picture_width", ArgKind::Text, "How wide a picture (PNG, JPEG) becomes (`15mm`); it needs one. The arguments from here on are about pictures."),
        optional("trace", ArgKind::OneOf(crate::drawing::TRACES), "What becomes of it: outline (the edges of its ink, the default), centerline (a line along the middle of each stroke) or halftone (dots, for photographs)."),
        optional("threshold", ArgKind::Int, "The brightness in percent below which a pixel is ink; 50 by default."),
        optional("invert", ArgKind::Flag, "What is brighter is ink, for a white logo."),
        optional("tolerance", ArgKind::Text, "How far a line may be from the one in the picture (`0.02mm`); half a pixel by default, for a centre line one."),
        optional("min_area", ArgKind::Text, "Spots and holes with a smaller area are left out (`0.05mm2`)."),
        optional("pitch", ArgKind::Text, "The distance of the dots of a halftone; 0.5mm by default."),
        optional("smallest", ArgKind::Text, "The smallest dot of a halftone and its smallest gap; 0.16mm by default."),
        optional("angle", ArgKind::Int, "How far its grid is turned, in degrees; 45 by default."),
    ]),
    ImportBoard = spec("design.import_board", "Design: Import Changes from Mechanical Design (IDX, IDF)…").edit(args![
        optional("path", ArgKind::Path, "The IDX or IDF (`.emn`) file in the project (`mech/case.idx`); either this or `data`. What differs becomes a proposal, whoever sends it."),
        optional("data", ArgKind::Text, "Its content in base64 instead, for a file that is not in the project; at most 11 MB."),
        optional("name", ArgKind::Text, "What the proposal calls the file given as `data`."),
    ]),
    GenerateDocumentation = spec("design.document", "Design: Generate Documentation…").edit(args![required(
        "template",
        ArgKind::OneOf(crate::document::TEMPLATES),
        "What the Typst document is made from: a design review, fabrication notes or an assembly guide. One that is there stays.",
    )]),
    ExportFab = spec("design.export", "Design: Export for Fabrication…").edit(args![optional(
        "with_errors",
        ArgKind::Flag,
        "Make the fab folder in spite of errors and of nets that are not connected; its job file names them. Not for agents.",
    )]),
    SetOrder = spec("design.order", "Design: Fab, Quantity and Assembly…").edit(args![
        optional("fab", ArgKind::OneOf(&crate::order::FAB_NAMES), "The fab profile whose limits hold; the one that is stated by default."),
        optional("quantity", ArgKind::Int, "How many boards."),
        optional("assembled", ArgKind::Flag, "The fab puts the parts on, too."),
        optional("by_hand", ArgKind::Paths, "Parts that somebody solders in house instead, besides those that are stated."),
    ]),
    Solve = spec("design.solve", "Design: Pin Placement and Routing…").edit(args![
        optional("of", ArgKind::OneOf(&crate::order::Solvable::NAMES), "The board (places, copper and numbers of the parts; the default), the parts that are bought, or the sheets. `query.solve` says before what changes."),
        optional("fresh", ArgKind::Flag, "As if nothing had been pinned."),
    ]),
    FetchOffers = spec("design.fetch_offers", "Design: Fetch Offers for the Parts").edit(args![]),
    ChoosePart = spec("design.choose_part", "Design: Choose Package and Part…").tool().takes(args![
        optional("path", ArgKind::Path, "The part; the selected one by default."),
    ]),
    WireTool = spec("schematic.wire", "Schematic: Draw Wires (click a pin, corners, another pin)")
        .key("alt-w").canvas("w").on(Scope::Schematic).tool(),
    SelectTool = spec("tool.select", "Tool: Select and Move").canvas("escape").on(Scope::Design),
    RotateSelection = spec("schematic.rotate", "Schematic: Rotate Selection")
        .canvas("r").on(Scope::Schematic).edit(SYMBOLS),
    MirrorSelection = spec("schematic.mirror", "Schematic: Mirror Selection (left to right)")
        .canvas("m").on(Scope::Schematic).edit(SYMBOLS),
    DeleteSelection = spec("design.delete", "Design: Delete Selection")
        .canvas("delete").on(Scope::Design).edit(SYMBOLS),
    NoConnect = spec("schematic.no_connect", "Schematic: Mark Pin as Not Connected")
        .canvas("x").on(Scope::Schematic).edit(args![
            required("pin", ArgKind::Path, "The pin (`u1.nc`)."),
            SHEET,
        ]),
    // From anywhere (the tree, the inspector): the selected part or net.
    Rename = spec("schematic.rename", "Schematic: Rename Selection…")
        .key("f2").canvas("f2").on(Scope::Schematic).edit(args![
            required("path", ArgKind::Path, "The instance, port or declared net."),
            required("name", ArgKind::Text, "Its new name; every reference follows."),
            SHEET,
        ]),
    NameNet = spec("schematic.name_net", "Schematic: Name Net…").canvas("n").on(Scope::Schematic).edit(args![
        required("net", ArgKind::Path, "The net, as the design names it (`r1.b` when it has no name)."),
        required("name", ArgKind::Text, "The name to give it; one that another net has is refused (join them instead)."),
        SHEET,
    ]),
    JoinNets = spec("schematic.join_nets", "Schematic: Join Net With…").on(Scope::Schematic).edit(args![
        required("net", ArgKind::Path, "The net, as the design names it (`r1.b` when it has no name)."),
        required("with", ArgKind::Text, "The name another net has on the sheet; the source gets a connection of the two."),
        SHEET,
    ]),
    LabelNet = spec("schematic.label_net", "Schematic: Label Net As…").canvas("l").on(Scope::Schematic).edit(args![
        required("net", ArgKind::Path, "The net."),
        required("style", ArgKind::Text, "How its labels are drawn: name, input, output, bidir, power or ground."),
        SHEET,
    ]),
    SymbolStyle = spec("schematic.symbol_style", "Schematic: Symbol Style (ANSI / IEC)…")
        .canvas("s").on(Scope::Schematic).edit(args![required(
            "style",
            ArgKind::OneOf(crate::op::SYMBOL_STYLES),
            "How the standard symbols of the design are drawn. It changes the `default Symbol(style: ..)` that decides: of the context in force, else of the root component.",
        )]),
    ExpandBlock = spec("schematic.expand", "Schematic: Open / Close Block in Place")
        .canvas("e").on(Scope::Schematic).edit(args![
            required("path", ArgKind::Path, "The block, by its instance path."),
            SHEET,
            optional("on", ArgKind::Flag, "Drawn open, with its own sheet inside, or closed; the other of what it is now by default."),
        ]),
    RouteTool = spec("board.route", "Board: Route Track (click a pad, corners, another pad)")
        .canvas("t").on(Scope::Board).tool(),
    MultiRouteTool = spec("board.multi_route", "Board: Route Several Tracks Side by Side (click pads, corners, a pad)")
        .canvas("m").on(Scope::Board).tool(),
    DragTool = spec("board.drag", "Board: Drag Tracks and Vias, Pushing Others Aside")
        .canvas("d").on(Scope::Board).tool(),
    TuneTool = spec("board.tune", "Board: Tune Track Lengths (click tracks, enter)")
        .canvas("u").on(Scope::Board).tool(),
    GlossTool = spec("board.gloss", "Board: Smooth Tracks (click tracks, enter)")
        .canvas("s").on(Scope::Board).tool(),
    RouteMode = spec("board.route_mode", "Board: What Routing Does About Copper in Its Way…")
        .canvas("o").on(Scope::Board).takes(args![optional(
            "mode",
            ArgKind::OneOf(&crate::routing::RouteMode::NAMES),
            "Go around it, push it aside, follow it closely, or go through and mark it; without it the editor asks.",
        )]),
    FlipBend = spec("board.flip_bend", "Board: Turn the First Bend of the Track the Other Way")
        .canvas("/").on(Scope::Board).takes(ON),
    RouteWidth = spec("board.route_width", "Board: Width of New Tracks…")
        .canvas("w").on(Scope::Board).takes(args![optional(
            "width",
            ArgKind::Text,
            "The width with its unit (`0.25mm`), or `auto` for that of the net; without it the editor asks.",
        )]),
    ViaSize = spec("board.via_size", "Board: Size of New Vias…").canvas("i").on(Scope::Board).takes(args![
        optional("size", ArgKind::Text, "Diameter and drill (`0.6mm 0.3mm`), or `auto` for the target's; without it the editor asks."),
        optional("kind", ArgKind::OneOf(&["through", "blind", "buried", "micro"]), "The kind to put down where the stackup allows it."),
    ]),
    TuneLength = spec("board.tune_length", "Board: Length to Tune Tracks to…")
        .canvas("l").on(Scope::Board).takes(args![optional(
            "length",
            ArgKind::Text,
            "The length with its unit (`42mm`), or `auto` for that of the longest track; without it the editor asks.",
        )]),
    TuneTolerance = spec("board.tune_tolerance", "Board: Tolerance of Tuned Lengths…")
        .on(Scope::Board).takes(args![optional(
            "tolerance",
            ArgKind::Text,
            "How far a length may be off (`0.1mm`), or `auto`; without it the editor asks.",
        )]),
    TuneShape = spec("board.tune_shape", "Board: Form of the Lobes of Tuned Tracks…")
        .on(Scope::Board).takes(args![optional(
            "shape",
            ArgKind::OneOf(&crate::routing::LobeShape::NAMES),
            "The form; without it the editor asks.",
        )]),
    SwitchLayer = spec("board.switch_layer", "Board: Switch Layer (a via while routing)")
        .canvas("v").on(Scope::Board),
    ActiveLayer = spec("board.layer", "Board: Work on Layer…").on(Scope::Board).takes(args![
        optional("layer", ArgKind::Text, "The copper layer new tracks and zones go on (`top`, `inner(1)`, `bottom`); without it the editor asks."),
        optional("via", ArgKind::OneOf(&["through", "blind", "buried", "micro"]), "While a track is drawn, the kind of the via that leads there."),
    ]),
    NextTrack = spec("board.next_track", "Board: Go to the Next Track From Here").canvas("c").on(Scope::Board),
    PreviousTrack = spec("board.previous_track", "Board: Go to the Previous Track").canvas("shift-c").on(Scope::Board),
    NextNet = spec("board.next_net", "Board: Go to the Copper of the Next Net From Here").canvas("n").on(Scope::Board),
    PreviousNet = spec("board.previous_net", "Board: Go to the Copper of the Previous Net")
        .canvas("shift-n").on(Scope::Board),
    NextPad = spec("board.next_pad", "Board: Go to the Next Pad From Here").canvas("p").on(Scope::Board),
    PreviousPad = spec("board.previous_pad", "Board: Go to the Previous Pad").canvas("shift-p").on(Scope::Board),
    GoToCopper = spec("board.go_to_copper", "Board: Go to the Net or Pad…").canvas("j").on(Scope::Board).takes(args![
        optional("net", ArgKind::Path, "The net to put the crosshair on, where its copper is nearest; without a net or a pad the editor asks."),
        optional("pad", ArgKind::Path, "The pad to put the crosshair on (`u1.vcc`)."),
    ]),
    ZoneTool = spec("board.zone", "Board: Draw Zone (drag a rectangle or click corners, enter)")
        .canvas("z").on(Scope::Board).tool(),
    NearTool = spec("board.near", "Board: Place Near (click a part, then a pad)")
        .canvas("e").on(Scope::Board).tool(),
    RotateParts = spec("board.rotate", "Board: Rotate Selection").canvas("r").on(Scope::Board).edit(PARTS),
    RemoveTracks = spec("board.remove_tracks", "Board: Remove the Tracks of the Selected Net").on(Scope::Board)
        .edit(args![required("net", ArgKind::Path, "The net whose stated tracks go.")]),
    FlipSide = spec("board.flip", "Board: Flip Selection to the Other Side")
        .canvas("f").on(Scope::Board).edit(PARTS),
    ToggleLock = spec("board.lock", "Board: Lock / Unlock Selection").canvas("k").on(Scope::Board).edit(PARTS),
    AlignX = spec("board.align_x", "Board: Align Selection Vertically (same x)")
        .canvas("shift-x").on(Scope::Board).edit(ROW),
    AlignY = spec("board.align_y", "Board: Align Selection Horizontally (same y)")
        .canvas("shift-y").on(Scope::Board).edit(ROW),
    Row = spec("board.row", "Board: Distribute Selection in a Row").canvas("shift-h").on(Scope::Board).edit(ROW),
    Column = spec("board.column", "Board: Distribute Selection in a Column")
        .canvas("shift-v").on(Scope::Board).edit(ROW),
    RouteNetAuto = spec("board.route_auto", "Board: Route Selected Net Automatically")
        .canvas("shift-a").on(Scope::Board)
        .edit(args![
            optional("net", ArgKind::Path, "The net; every net without it."),
            optional("width", ArgKind::Length, "How wide the tracks are (`0.2mm`); what the fab prefers without it."),
            optional("clearance", ArgKind::Length, "How far they stay from other copper (`0.15mm`). Fine pads need less than what the fab prefers."),
        ]),
    RemoveConstraints = spec("board.remove_constraints", "Board: Remove Constraints of Selection")
        .on(Scope::Board).edit(args![required("path", ArgKind::Path, "The part.")]),
    MoveToModule = spec("board.move_to_module", "Board: Move the Layout into Its Module")
        .on(Scope::Board).edit(args![required("path", ArgKind::Path,
            "The instance of the module (`ch[0]`): what the layout says about its inside becomes that of every copy.")]),
    SwapPins = spec("board.swap_pins", "Board: Swap Pins or Gates…").on(Scope::Board).edit(args![
        required("path", ArgKind::Path, "The part."),
        required("a", ArgKind::Text, "One of its pins or ports that a `swappable(..)` names (`pin[3]`, `ch[0]`)."),
        required("b", ArgKind::Text, "The one to trade the nets with."),
    ]),
    SetOutline = spec("board.outline", "Board: Set Outline…").on(Scope::Board).edit(args![
        required("size", ArgKind::Text, "Width, height and corner radius, centered on the parts (`40mm 30mm 1mm`)."),
    ]),
    SetModel = spec("board.set_model", "Board: 3D Model of the Part…").on(Scope::Board).edit(args![
        required("path", ArgKind::Path, "The part."),
        required("file", ArgKind::Text, "The STEP file of the project (`models/usb_c.step`)."),
        optional("at", ArgKind::Text, "Where it stands on the footprint in mm, as `query.model` answers (`0 0 1.2`); 0 without it."),
        optional("turn", ArgKind::Text, "Its turn about x, then y, then z in degrees (`90 0 0`); 0 without it."),
    ]),
    PreviousModel = spec("board.model_previous", "Board: Previous Placement of the 3D Model").on(Scope::Space),
    NextModel = spec("board.model_next", "Board: Next Placement of the 3D Model").on(Scope::Space),
    CopperByLayer = spec("board.copper_layers", "Board: Color Copper by Layer").on(Scope::Board),
    CopperByNet = spec("board.copper_nets", "Board: Color Copper by Net").on(Scope::Board),
    CopperMixed = spec("board.copper_mixed", "Board: Color Copper by Layer, Focused and Selected Nets by Net")
        .on(Scope::Board),
    SingleLayer = spec("board.single_layer", "Board: Single Layer (the others dimmed)")
        .canvas("shift-s").on(Scope::Board).takes(ON),
    ShowLayers = spec("view.show_layers", "View: Show Every Layer").on(Scope::Design).takes(args![optional(
        "layers",
        ArgKind::Texts,
        "Only these, by the names the layers panel lists (`L1`, `Silk.top`, `wires`); every layer without them.",
    )]),
    LayerSet = spec("view.layer_set", "View: Show a Layer Set…")
        .canvas("shift-l").on(Scope::Design).takes(args![optional(
            "name",
            ArgKind::Text,
            "The set of the canvas shown; without it the editor asks.",
        )]),
    SaveLayerSet = spec("view.save_layer_set", "View: Save the Layers Shown as a Set…")
        .on(Scope::Design).takes(args![optional(
            "name",
            ArgKind::Text,
            "What the set is called; one of that name is replaced. Without it the editor asks.",
        )]),
    RemoveLayerSet = spec("view.remove_layer_set", "View: Remove a Layer Set…")
        .on(Scope::Design).takes(args![optional(
            "name",
            ArgKind::Text,
            "The set; without it the editor asks.",
        )]),
    FocusSelection = spec("view.focus", "View: Focus on the Selection")
        .takes(args![optional("path", ArgKind::Path, "The part, block, pin or net to point at; the person's selection by default.")]),
    EndFocus = spec("view.end_focus", "View: End Focus").on(Scope::Design),
    FollowFocus = spec("view.follow_focus", "View: Follow the Focus of the Other Canvas").on(Scope::Design).takes(ON),
    ShowSchematic = spec("view.schematic", "View: Schematic").key("alt-1")
            .takes(args![optional("sheet", ArgKind::Path, "The block whose sheet it shows; the sheet it is on by default.")]),
    ShowBoard = spec("view.board", "View: Board").key("alt-2"),
    Toggle3d = spec("view.toggle_3d", "View: Toggle 2D / 3D").key("alt-3").takes(ON),
    LookFrom = spec("view.look_from", "View: Look at the Board From…").on(Scope::Space).takes(args![optional(
        "side",
        ArgKind::OneOf(&["corner", "top", "bottom", "front", "back", "left", "right"]),
        "Where the eye is; without it the editor asks.",
        )]),
    Section = spec("view.section", "View: Cut the 3D Board Open").on(Scope::Space).takes(args![
            optional("axis", ArgKind::OneOf(&["x", "y", "z", "off"]), "What the cut goes across; without it the editor asks."),
            optional("percent", ArgKind::Int, "Where along that axis, 0 to 100; the middle by default."),
        ]),
    Explode = spec("view.explode", "View: Pull the 3D Board Apart").on(Scope::Space).takes(args![optional(
            "percent",
            ArgKind::Int,
            "How far layers and parts stand apart, 0 to 100; without it apart or together, whichever it is not.",
        )]),
    ShowCode = spec("view.code", "View: Code").key("alt-4"),
    ShowContext = spec("view.context", "View: Build in the Next Context").takes(args![
        optional("name", ArgKind::Text, "The context to build, for everybody in the session; the next one by default."),
    ]),
    ShowDesignators = spec("view.designators", "View: Switch Designators (Printed / Assembly)").takes(args![
        optional("role", ArgKind::OneOf(&["print", "assembly"]), "Those printed on the board or those of the assembly files; the other ones by default."),
        optional("context", ArgKind::Text, "The context or production run whose designators to show, on the boards it shares with what is built; the one shown now by default."),
        optional("place", ArgKind::Path, "The instance in that context, where it has several (`board[(0, 1)]`); the first by default."),
    ]),
    Fit = spec("view.fit", "View: Fit to Window").key("alt-0"),
    ToggleGrid = spec("view.toggle_grid", "View: Show / Hide the Grid").on(Scope::Plan).takes(ON),
    GridStep = spec("view.grid_step", "View: Grid Step…").on(Scope::Plan).takes(STEP),
    SnapStep = spec("view.snap_step", "View: Snap Step…").on(Scope::Plan).takes(STEP),
    GridStyle = spec("view.grid_style", "View: Grid as Dots / Lines").on(Scope::Plan),
    RulerUnit = spec("view.ruler_unit", "View: Next Unit (mm, mil, inch)").on(Scope::Plan),
    MeasureTool = spec("view.measure", "View: Measure (click one thing, then another)").canvas("h").on(Scope::Plan),
    ClearGuides = spec("view.clear_guides", "View: Remove All Guides").on(Scope::Plan),
    ToggleTheme = primary!(spec("view.toggle_theme", "View: Toggle Light / Dark Theme"), "shift-l"),
    SwitchLanguage = spec("view.language", "View: Switch Language (English / Chinese)"),
    ToggleLeft = primary!(spec("dock.toggle_left", "Dock: Toggle Left Dock"), "b"),
    ToggleRight = primary!(spec("dock.toggle_right", "Dock: Toggle Right Dock"), "alt-b"),
    // A panel is shown, or hidden when it has the focus.
    PanelProject = primary!(spec("panel.project", "Panel: Project Files"), "shift-e"),
    PanelOutline = primary!(spec("panel.outline", "Panel: Outline of the Design"), "shift-o"),
    PanelSearch = primary!(spec("panel.search", "Panel: Search in Files"), "shift-f"),
    PanelLibrary = spec("panel.library", "Panel: Library"),
    PanelInspector = spec("panel.inspector", "Panel: Inspector"),
    PanelFindings = primary!(spec("panel.findings", "Panel: Findings"), "shift-m"),
    PanelLayers = spec("panel.layers", "Panel: Layers"),
    PanelSession = spec("panel.session", "Panel: Session (participants, log)"),
    PanelQuote = spec("panel.quote", "Panel: Quote (what the boards cost)"),
    PanelReady = spec("panel.ready", "Panel: Ready to Order"),
    PanelCurrent = spec("panel.current", "Panel: Currents (drop and heating of the copper)"),
    PanelTests = spec("panel.tests", "Panel: Tests (results and waveforms)"),
    SplitRight = primary!(spec("pane.split_right", "Pane: Split Right (moves the tab)"), "\\"),
    SplitDown = primary!(spec("pane.split_down", "Pane: Split Down (moves the tab)"), "alt-\\"),
    // Not ctrl-w: a browser closes its own tab on it.
    CloseTab = spec("pane.close_tab", "Pane: Close Tab").key("alt-shift-w"),
    /// The code on the left of the canvas.
    CodeBeside = spec("view.code_beside", "View: Code Beside the Canvas").key("alt-5"),
    FormatFile = spec("code.format", "Code: Format File").key("alt-shift-f").on(Scope::Code)
        .edit(args![required("path", ArgKind::Path, "The Zap file.")]),
    GoToView = spec("code.go_to_view", "Code: Show the Name at the Cursor in Its View").key("f8").on(Scope::Code),
    /// The file of the active tab in its next renderer.
    SwitchRenderer = spec("view.switch_renderer", "File: Show in the Next Renderer").key("alt-6"),
    /// The same in a pane beside it.
    RendererBeside = spec("view.renderer_beside", "File: Show in the Next Renderer Beside").key("alt-7"),
    /// The statement behind the selection, in the code beside the canvas.
    GoToSource = spec("view.source", "View: Source of the Selection, Beside the Canvas").key("alt-8"),
    FindingsTable = spec("view.findings_table", "View: Findings as a Table"),
    /// The merge Git left open, statement by statement.
    MergeConflicts = spec("view.conflicts", "View: Merge Conflicts"),
    /// Two states of the project in one picture, with the list of what is different.
    Compare = spec("view.compare", "View: Compare Two Revisions").takes(args![
        optional("old", ArgKind::Text, "The older state, a Git revision; the last commit by default."),
        optional("new", ArgKind::Text, "The newer state, a Git revision; the texts as they are now by default."),
        optional("old_context", ArgKind::Text, "The context of the older state; the one that is shown by default."),
        optional("new_context", ArgKind::Text, "The context of the newer state; the one that is shown by default."),
    ]),
    /// The curves of a test run in the centre, with the limits of its assertions.
    Waves = spec("view.waves", "View: Waveforms of the Tests").takes(args![
        optional("test", ArgKind::Text, "The test, by its name or a part of it; the one shown by default, or the first that did not pass."),
        optional("run", ArgKind::Int, "Of a test with parameters, the number of its run, from 1."),
    ]),
    /// The WebAssembly modules, and whether they may run.
    WasmModules = spec("view.modules", "View: WebAssembly Modules"),
    NextRegion = spec("view.next_region", "View: Focus Next Panel").key("f6"),
    PrevRegion = spec("view.prev_region", "View: Focus Previous Panel").key("shift-f6"),
    OpenPalette = primary!(spec("workspace.palette", "Workspace: Command Palette"), "shift-p"),
}

impl CommandId {
    pub const fn id(self) -> &'static str {
        self.spec().id
    }

    pub const fn title(self) -> &'static str {
        self.spec().label
    }

    /// The key binding here, shown in the palette.
    pub fn keys(self) -> Option<&'static str> {
        self.spec().shortcut.map(Shortcut::here)
    }

    /// The key while the canvas has the focus, shown in the palette.
    pub const fn canvas_keys(self) -> Option<&'static str> {
        self.spec().canvas_key
    }

    pub fn from_id(id: &str) -> Option<CommandId> {
        CommandId::ALL.into_iter().find(|c| c.id() == id)
    }

    /// Whether a participant with `role` may run it in its own window: changes need the writer.
    pub fn allowed(self, role: Role) -> bool {
        !self.spec().writes || role == Role::Writer
    }

    /// The command `id` with `given` read as its arguments; `to` stays among them.
    pub fn read(id: &str, given: &Args) -> Result<(CommandId, Args), RegistryError> {
        let command = CommandId::from_id(id)
            .ok_or_else(|| RegistryError::unknown(format!("there is no command `{id}`")))?;
        let args = read_args(&command.spec().call_args(), given)?;
        Ok((command, args))
    }
}

/// The argument `name` when it is a text.
pub fn text<'a>(args: &'a Args, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str)
}

/// The texts of the list argument `name`.
pub fn texts(args: &Args, name: &str) -> Vec<String> {
    let items = args.get(name).and_then(Value::as_array);
    items
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect()
}
