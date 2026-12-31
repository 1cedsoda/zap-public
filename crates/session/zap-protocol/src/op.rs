//! Operations: the one editing layer (docs 12, "Operations"). Every front end (UI, CLI, HTTP, MCP, language
//! server) produces these plain values; `zap_session::ops::apply` turns them into text edits.

use std::fmt;

use crate::rights::OpGroup;

/// A path of names from a declaration: `Main` (a top-level declaration), `Main.fb` (the instance, port,
/// parameter, field or net `fb` declared in the component `Main`), `Main.ch[3].r_fb` (an object inside an
/// instance, only meaningful as an override target or annotation anchor).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct ObjectPath {
    pub segments: Vec<String>,
}

impl ObjectPath {
    pub fn new<S: Into<String>>(segments: impl IntoIterator<Item = S>) -> ObjectPath {
        ObjectPath {
            segments: segments.into_iter().map(Into::into).collect(),
        }
    }

    /// Splits `text` at dots outside brackets: `Main.ch[3].r_fb` has the segments `Main`, `ch[3]`, `r_fb`.
    pub fn parse(text: &str) -> ObjectPath {
        let mut segments = Vec::new();
        let mut depth = 0usize;
        let mut current = String::new();
        for c in text.chars() {
            match c {
                '[' | '(' => depth += 1,
                ']' | ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
            if c == '.' && depth == 0 {
                segments.push(std::mem::take(&mut current));
            } else {
                current.push(c);
            }
        }
        segments.push(current);
        ObjectPath {
            segments: segments.into_iter().map(|s| s.trim().to_owned()).collect(),
        }
    }

    pub fn first(&self) -> Option<&str> {
        self.segments.first().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.segments.len()
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }
}

impl fmt::Display for ObjectPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.segments.join("."))
    }
}

/// The board side a part is mounted on.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Side {
    #[default]
    Top,
    Bottom,
}

/// One edit of the design, addressed by paths. Values are Zap expression text (`"10kΩ ± 1%"`); they are
/// parsed and written in canonical spacing, keeping the spelling.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Operation {
    /// Sets the argument `param` of the component call that creates `instance` (`Main.r1` or a top-level
    /// `r1`), adding it when absent. For one element of an array instance (`LedBar.led[2]`) it writes
    /// `override led[2] { param: value }`; on a whole array whose argument depends on `index` it is refused
    /// with `ops.indexed_value` (one value would replace a value per element).
    SetArgument {
        instance: ObjectPath,
        param: String,
        value_text: String,
    },
    /// Sets the parameter `param` of many parts, each where its value is written: the argument of its call, that of the
    /// block around it which hands the value on, or an `override`. One statement is changed once. A value from a
    /// `default` or a calculation stays as it is and the reply says so ([`crate::Reply::Done`], `notes`).
    SetArguments {
        /// Design paths from the root (`c1`, `ldo.c_in`).
        instances: Vec<ObjectPath>,
        param: String,
        value_text: String,
    },
    /// Sets the entry `field` of the instance's port/field block (`R() { value: .. }`), adding the entry or
    /// the block when absent.
    SetField {
        instance: ObjectPath,
        field: String,
        value_text: String,
    },
    /// Renames a top-level declaration (`Divider`) or a name declared in a component (`Main.fb`, `Divider.top`)
    /// and every reference to it in the checked project: names, imports, member accesses, named arguments
    /// and block entries at its call sites.
    RenameDeclaration { path: ObjectPath, new_name: String },
    /// Adds `let name = component(args)` to the body of `in_component`, or to the top level of the root file.
    AddInstance {
        component: String,
        name: String,
        /// `(parameter, value text)` in this order.
        args: Vec<(String, String)>,
        in_component: Option<String>,
    },
    /// Adds `use <path>` (`std::passive::Resistor`, `std::units::*`) to the file that declares
    /// `in_component` (the root file when `None`), after its last `use`, else as its first line followed by
    /// a blank line. Refused with `ops.already_imported` when the same `use` is written.
    AddImport {
        path: String,
        /// The component whose module gets the import: what an edit on a block's sheet needs in the
        /// block's own file.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        in_component: Option<String>,
    },
    /// Adds `port name: Type` (or `net name: Type` with `net`) to `in_component` (or the root file's top
    /// level), after the last declaration of the same kind, else after the last `port`/`net`/`field`,
    /// else before the first statement with a blank line after it.
    AddPort {
        name: String,
        type_text: String,
        net: bool,
        in_component: Option<String>,
    },
    /// Adds `assert <condition>` to `in_component` (or the root file's top level), after its last `assert`,
    /// else as a group of its own at the end.
    AddAssert {
        condition: String,
        in_component: Option<String>,
    },
    /// Has the standard symbols drawn in `style`, one of [`SYMBOL_STYLES`]. It changes the `default Symbol(style: ..)`
    /// that decides: that of the context in force, of the nearest one it extends, or of the root component, which gets
    /// one where none of them states any.
    SetSymbolStyle { style: String },
    /// Sets entries of the context in force, the innermost one, each with its name and its value as an expression; without a
    /// value the entry goes. A project without a context gets `Default` at the end of its root file. `imports` are the paths
    /// (`std::fab::JlcpcbStandard2L`) that the values need.
    SetContext {
        fields: Vec<(String, Option<String>)>,
        #[serde(default)]
        imports: Vec<String>,
    },
    /// Removes the instance, the connection statements and block entries that use it, and its placement.
    RemoveInstance { instance: ObjectPath },
    /// Moves what the layout states about the inside of `instance` alone (`Main.ch[0]`: `place(ch[0].u, ..)`, its tracks,
    /// relations, copper) into the layout of its module, with relative paths and points. All instances of the module follow.
    /// Another element of the collection that said the same says nothing any more; what it says differently becomes an
    /// `override` at its path. No part that had a stated place moves.
    MoveToModule { instance: ObjectPath },
    /// Lets the members `a` and `b` of a part trade their nets: pins (`pin[3]`) or ports (`ch[0]`) that a `swappable(..)`
    /// names together. The port block of `instance` and the statements of its module that name a member are rewritten, so
    /// every copy of the module follows.
    SwapPins {
        instance: ObjectPath,
        a: String,
        b: String,
    },
    /// Adds the statement `connect a, b` to `in_component` (or the root file's top level).
    Connect {
        a: String,
        b: String,
        in_component: Option<String>,
    },
    /// Removes the statement `connect a, b` (either order), or the block entry `port: b` of the instance of `a`.
    Disconnect {
        a: String,
        b: String,
        in_component: Option<String>,
    },
    /// Writes `place(instance, at:, rot:, side:, locked:)` into the layout file next to the instance's file (`board.zap` →
    /// `board.pcb.zap`), which is made if absent. `instance` may name one element of a collection (`LedBar.led[2]`): where
    /// code or one call for the whole collection places it, an `override` is written instead. A relation of the part
    /// (`near(x, a)`) stays beside the position. A part inside a block (`Main.ch[1].r`, the position in the frame of `Main`)
    /// is placed where its place is stated: by the module that uses the block if that places it in one of the copies, else
    /// in the layout of the block, and then every copy follows.
    /// Coordinates are integer nanometers and microdegrees, written as millimeters and degrees.
    SetPlacement {
        instance: ObjectPath,
        x_nm: i64,
        y_nm: i64,
        rot_udeg: i64,
        side: Side,
        /// Tools must not move it.
        locked: bool,
    },
    /// Writes `place(instance, at:, rot:, mirror:)` into the schematic file next to the instance's file (`board.zap` →
    /// `board.sch.zap`), which is made if absent; it replaces how the symbol was placed before (`place` or `near`).
    /// `instance` may name one unit of a part with several (`Main.u2.a`). Coordinates are integer nanometers and
    /// microdegrees (a multiple of 90 degrees), written as millimeters and degrees, y up. The turn counts from the drawing of
    /// the symbol; without one the sheet turns it to fit its nets. `mirror` mirrors it left to right before it is turned.
    SetSymbolPlacement {
        instance: ObjectPath,
        x_nm: i64,
        y_nm: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rot_udeg: Option<i64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        mirror: bool,
    },
    /// Writes `override <target> { field: value }` at the use site: the component named by the path's first
    /// segment (when the path has more segments and it is a component), else the root file's top level.
    AddOverride {
        path: ObjectPath,
        field: String,
        value_text: String,
    },
    /// Writes an `override` of the `place` of `target` at the use site (scoped as
    /// [`Operation::AddOverride`]), replacing the one already written there: moves an
    /// instance whose placement code mode made, or one inside another instance (`Main.bar.led[2]`). The
    /// position is in the frame of the instance whose body holds the override (the board for the root).
    OverridePlacement {
        path: ObjectPath,
        x_nm: i64,
        y_nm: i64,
        rot_udeg: i64,
        side: Side,
        locked: bool,
    },
    /// Writes a note anchored at a path. See the crate docs for the written form.
    AddNote { anchor: ObjectPath, text: String },
    /// Writes a task anchored at a path.
    AddTodo {
        anchor: ObjectPath,
        assignee: String,
        due: Option<String>,
        text: String,
    },
    /// Writes `waive("<code>", at: <anchor>, because: "<reason>", until: <date>)`: accepts a finding (a diagnostic
    /// code such as `connect.unmatched`) at a path, with a reason and an optional expiry (`YYYY-MM-DD`).
    AddWaiver {
        code: String,
        anchor: ObjectPath,
        reason: String,
        until: Option<String>,
    },
    /// Writes `let <name> = track(..)` with the path from `from` to `to` into the layout file of `in_component` or of
    /// the root module: a track between two pins through explicit nodes, the vertices a router proposed. Coordinates
    /// in nanometers.
    AddTrack {
        in_component: Option<String>,
        name: String,
        from: String,
        to: String,
        vertices_nm: Vec<(i64, i64)>,
        width_nm: Option<i64>,
        layer: Option<String>,
        /// Indices into `vertices_nm` written as `via(id: "vK", ..)` instead of `node(id: "nK", ..)`: the track
        /// changes to the other outer layer there.
        #[serde(default)]
        vias: Vec<usize>,
    },
    /// Sets the position of node `node` of track `track` (a free node becomes fixed; a node with an anchor keeps it and
    /// gets this offset).
    SetTrackNode {
        in_component: Option<String>,
        track: String,
        node: String,
        x_nm: i64,
        y_nm: i64,
    },
    /// Inserts `node(id: "<node>", at: (x, y))` into the path of `track` after the element `after` (a node name or
    /// a pin as written), splitting that span.
    AddTrackNode {
        in_component: Option<String>,
        track: String,
        after: String,
        node: String,
        x_nm: i64,
        y_nm: i64,
    },
    /// Writes a fact given as a call (`designate(r1, "R7")`, `let gnd_top = zone(gnd, on: top)`), any function that
    /// returns facts: into the file of its facet, or for a fact that fits every facet (a relation) into that of `facet`
    /// (`circuit`, `layout`, `schematic`, `body`, `doc`). A fact of the same identity is replaced. The function is
    /// imported from std where the file does not see it.
    SetFact {
        in_component: Option<String>,
        #[serde(default)]
        facet: Option<String>,
        statement: String,
    },
    /// Sets one argument of the call that states the fact `fact`, or removes it (`None`). A fact is named by its
    /// identity as in `override` (`place@r1`, `layout::place@r1`, `near@c(b: u1.vdd)`, or the name of its `let`). Where
    /// code or one call for a whole collection states it, an `override` is written.
    SetFactArgument {
        in_component: Option<String>,
        fact: String,
        param: String,
        value_text: Option<String>,
    },
    /// Removes the statement of a fact, and with a named one what refers to the name.
    RemoveFact {
        in_component: Option<String>,
        fact: String,
    },
    /// Replaces the items of the path of `track` strictly between the items `after` and `before`, by id (`None`: the
    /// end of the track on that side), so that every id, span and relation outside stays. An item with the id of one
    /// that stands there now is that item: what is `None` here stays as written. An item without an id gets a new one
    /// (`n7`), a number the track does not use.
    SetTrackPath {
        in_component: Option<String>,
        track: String,
        after: Option<String>,
        before: Option<String>,
        items: Vec<PathItem>,
    },
    /// Removes the statement of track `track`.
    RemoveTrack {
        in_component: Option<String>,
        track: String,
    },
    /// Makes the shape in the STEP file `path` (project-relative) the body of the part `instance`: writes
    /// `body(step(..), at:, rot:, tilt:)` into its land pattern or its component, for all parts of that component, or
    /// changes the one that is there. The model is turned by `rot_udeg` about x, y and z of the footprint (microdegrees)
    /// and then moved by `at_nm`, as [`crate::Query::Model`] answers. It takes the
    /// place of the body without a name; named ones stay.
    SetModel {
        instance: ObjectPath,
        path: String,
        at_nm: [i64; 3],
        rot_udeg: [i64; 3],
    },
    /// Writes `wire(a, to: b, via: [(x, y), ..])` into the schematic file of `in_component` (the root's statements
    /// when `None` or the root component): the wire between the pins or ports `a` and `b` drawn through the
    /// when `None` or the root component): the wire between the pins or ports `a` and `b` drawn through the
    /// points in order (nanometers, y up, each leg horizontal or vertical), replacing a statement that drew
    /// it before. The connection itself is [`Operation::Connect`]; [`Operation::Disconnect`] removes both.
    SetWire {
        in_component: Option<String>,
        a: String,
        b: String,
        via_nm: Vec<(i64, i64)>,
    },
    /// Removes `wire(a, to: b)` (either order) from the schematic file; the wire is routed automatically again.
    RemoveWire {
        in_component: Option<String>,
        a: String,
        b: String,
    },
    /// Writes `label(target, style: ..)` into the schematic file (a net or port: every label of the net; a
    /// pin: only there), replacing the target's label statement. Styles: `name`, `input`, `output`, `bidir`, `power`, `ground`.
    SetLabel {
        in_component: Option<String>,
        target: String,
        style: String,
    },
    /// Removes the label statement of `target`.
    RemoveLabel {
        in_component: Option<String>,
        target: String,
    },
    /// Writes a layout statement into the layout file of `in_component` (the root's when `None`). It replaces the statement
    /// whose text or identity (`#gnd_top`) is `replace`, else the one it supersedes: the same relation of the same
    /// subject, the outline; else it goes after the last statement of its kind. Stated positions that contradict an
    /// alignment, a row or a distance are rewritten with it. An alignment, a row or a `near` between parts of one copy of a
    /// block is stated in the layout of the block, as a place is ([`Operation::SetPlacement`]), and every copy follows.
    SetLayout {
        in_component: Option<String>,
        #[serde(default)]
        replace: Option<String>,
        statement: LayoutStatement,
    },
    /// Removes the layout statement whose text is `statement` (in canonical form: `align([a, b], axis: x)`) or whose identity it is (`#gnd_top`).
    RemoveLayout {
        in_component: Option<String>,
        statement: String,
    },
}

/// An item of the path of a track (spec section 12.4). Lengths in nanometers; layers as `top`, `bottom`, `inner(1)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathItem {
    /// `node(id: "n1", at: (x, y), width: w)`; without a position the solver finds one.
    Node {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        at_nm: Option<(i64, i64)>,
        /// The width from here on.
        #[serde(default)]
        width_nm: Option<i64>,
    },
    Via {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        at_nm: Option<(i64, i64)>,
        /// The layers it joins; `None` is top and bottom.
        #[serde(default)]
        span: Option<(String, String)>,
        /// `through`, `blind`, `buried` or `micro`.
        #[serde(default)]
        kind: Option<String>,
        /// Diameter and drill; the target's where `None`.
        #[serde(default)]
        size_nm: Option<(i64, i64)>,
    },
    /// The span is straight; said where the path has no other item.
    Manual,
    /// Where another track may end.
    Junction {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        at_nm: Option<(i64, i64)>,
    },
    /// The span between its neighbours is routed.
    Auto {
        #[serde(default)]
        layer: Option<String>,
        #[serde(default)]
        width_nm: Option<i64>,
    },
    /// The span is routed through these items.
    Guided { through: Vec<PathItem> },
}
/// An axis of the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
}

/// How a distance constraint compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    AtMost,
    AtLeast,
    Exactly,
}

/// The area of a zone or the board outline. Lengths in nanometers.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// The whole board (a zone's default); for an outline: a rectangle around the parts plus `margin_nm`.
    Board { margin_nm: i64 },
    /// `rect(at: (x, y), w:, h:)`, centered at `(x, y)`.
    Rect {
        width_nm: i64,
        height_nm: i64,
        x_nm: i64,
        y_nm: i64,
    },
    /// A polygon of three points or more.
    Polygon(Vec<(i64, i64)>),
}

/// A layout statement the editor writes (spec section 12). Anchors and parts are written as paths in
/// the stating instance (`u1.vdd`, `c1`, `u1.center`); lengths are nanometers.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutStatement {
    /// `near(part, anchor, max:)`.
    Near {
        part: String,
        anchor: String,
        within_nm: Option<i64>,
    },
    /// `align([a, b, ..], shape: row, pitch:)`, or `column`.
    Pattern {
        parts: Vec<String>,
        column: bool,
        pitch_nm: i64,
    },
    /// The same x (`X`), `align([a, b, ..], axis: y)`, or the same y (`Y`), `axis: x`.
    Align { axis: Axis, anchors: Vec<String> },
    /// `dist(a, b, max:)`; with an axis `dist_x`/`dist_y`, the signed offset `b - a`.
    Dist {
        axis: Option<Axis>,
        a: String,
        b: String,
        compare: Compare,
        value_nm: i64,
    },
    /// `zone(net, on:, area:, clearance:)`; [`Area::Board`] writes no area.
    Zone {
        net: String,
        side: Side,
        area: Area,
        clearance_nm: Option<i64>,
    },
    /// `route(net, width:, clearance:)`, `all` without a net.
    Route {
        net: Option<String>,
        width_nm: Option<i64>,
        clearance_nm: Option<i64>,
    },
    /// `board_outline(fits(all, margin:), radius:)`, or another area.
    Outline { area: Area, radius_nm: i64 },
    /// Any layout statement as text (`near(c1, u1.vdd, max: 2mm)`), written in canonical
    /// form: what a tool writes when it edits a statement it does not model (see `zap_syntax::layout::with_length`).
    Text(String),
}

impl Operation {
    /// A short name for journals and commit messages (`set_argument`).
    pub fn name(&self) -> &'static str {
        match self {
            Operation::SetArgument { .. } => "set_argument",
            Operation::SetArguments { .. } => "set_arguments",
            Operation::SetField { .. } => "set_field",
            Operation::RenameDeclaration { .. } => "rename",
            Operation::AddInstance { .. } => "add_instance",
            Operation::AddImport { .. } => "add_import",
            Operation::AddPort { net: false, .. } => "add_port",
            Operation::AddPort { net: true, .. } => "add_net",
            Operation::AddAssert { .. } => "add_assert",
            Operation::SetSymbolStyle { .. } => "set_symbol_style",

            Operation::SetContext { .. } => "set_context",
            Operation::RemoveInstance { .. } => "remove_instance",
            Operation::MoveToModule { .. } => "move_to_module",
            Operation::SwapPins { .. } => "swap_pins",
            Operation::Connect { .. } => "connect",
            Operation::Disconnect { .. } => "disconnect",
            Operation::SetPlacement { .. } => "place",
            Operation::SetSymbolPlacement { .. } => "place_symbol",
            Operation::AddOverride { .. } => "add_override",
            Operation::OverridePlacement { .. } => "override_placement",
            Operation::AddNote { .. } => "add_note",
            Operation::AddTodo { .. } => "add_todo",
            Operation::AddWaiver { .. } => "add_waiver",
            Operation::AddTrack { .. } => "add_track",
            Operation::SetTrackNode { .. } => "set_track_node",
            Operation::AddTrackNode { .. } => "add_track_node",
            Operation::RemoveTrack { .. } => "remove_track",
            Operation::SetTrackPath { .. } => "set_track_path",
            Operation::SetModel { .. } => "set_model",
            Operation::SetFact { .. } => "set_fact",
            Operation::SetFactArgument { .. } => "set_fact_argument",
            Operation::RemoveFact { .. } => "remove_fact",
            Operation::SetWire { .. } => "set_wire",
            Operation::RemoveWire { .. } => "remove_wire",
            Operation::SetLabel { .. } => "set_label",
            Operation::RemoveLabel { .. } => "remove_label",
            Operation::SetLayout { .. } => "set_layout",
            Operation::RemoveLayout { .. } => "remove_layout",
        }
    }

    /// The group a right to use it is about ([`crate::Rights::groups`]).
    pub fn group(&self) -> OpGroup {
        match self {
            Operation::SetArgument { .. }
            | Operation::SetArguments { .. }
            | Operation::SetField { .. }
            | Operation::RenameDeclaration { .. }
            | Operation::AddInstance { .. }
            | Operation::AddImport { .. }
            | Operation::AddPort { .. }
            | Operation::RemoveInstance { .. }
            | Operation::Connect { .. }
            | Operation::Disconnect { .. }
            | Operation::SwapPins { .. }
            | Operation::AddOverride { .. } => OpGroup::Circuit,
            Operation::AddAssert { .. }
            | Operation::SetSymbolStyle { .. }
            | Operation::SetContext { .. }
            | Operation::SetPlacement { .. }
            | Operation::SetSymbolPlacement { .. }
            | Operation::OverridePlacement { .. }
            | Operation::MoveToModule { .. }
            | Operation::AddWaiver { .. }
            | Operation::AddTrack { .. }
            | Operation::SetTrackNode { .. }
            | Operation::AddTrackNode { .. }
            | Operation::RemoveTrack { .. }
            | Operation::SetTrackPath { .. }
            | Operation::SetModel { .. }
            | Operation::SetFact { .. }
            | Operation::SetFactArgument { .. }
            | Operation::RemoveFact { .. }
            | Operation::SetWire { .. }
            | Operation::RemoveWire { .. }
            | Operation::SetLabel { .. }
            | Operation::RemoveLabel { .. }
            | Operation::SetLayout { .. }
            | Operation::RemoveLayout { .. } => OpGroup::Facts,
            Operation::AddNote { .. } | Operation::AddTodo { .. } => OpGroup::Annotation,
        }
    }
}

/// The names of `std::symbol::SymbolStyle`.
pub const SYMBOL_STYLES: &[&str] = &["ansi", "iec"];
/// A component one can insert (the palette's entries, answered by the server).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CatalogEntry {
    /// The qualified path to import (`std::passive::Resistor`).
    pub path: String,
    pub name: String,
    /// The first paragraph of its documentation.
    pub doc: String,
    /// Its parameters in declaration order.
    pub params: Vec<CatalogParam>,
    /// Its port names in declaration order.
    pub ports: Vec<String>,
}

/// A parameter of a [`CatalogEntry`].
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CatalogParam {
    pub name: String,
    /// The type as written (`Resistance`, `Package`).
    pub ty: String,
    /// The default as written; `None`: the parameter starts open (a quantity) or must be given.
    pub default: Option<String>,
    pub doc: String,
}
