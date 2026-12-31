//! Questions about the elaborated design ([`crate::Request::Query`]) and their answers
//! ([`crate::ServerMessage::Answer`]): instances, nets, fields with readable values, the derivation of one
//! field, obligations and the netlist. Paths are design paths relative to the root component (`r_top`,
//! `ldo.c_in.value`, `bar.r[2]`); operations put the root component in front (`Main.r_top`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use zap_base::diag::{Location, Report, Severity};

use crate::Revision;
use crate::compare::{DiffReport, RevisionInfo, Sides};
use crate::document::{DocumentPages, DocumentPlace, PageImage};
use crate::drawing::{DrawingInfo, FileData};
use crate::registry::{self, ArgKind, ArgSpec, Args, RegistryError};
use crate::routing::{LobeShape, RouteLeg, RouteMode, RoutePreview, RouteTool};
pub use crate::testing::TestReport;

/// What a query is about, and so when it has an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    /// The elaborated design: the last one while the current text has none.
    Design,
    /// The items a view of that design draws. Nothing to ask without the view in front of one, so no document gets
    /// them as data.
    View,
    /// The text as it is now.
    Text,
}

/// One entry of the query registry.
#[derive(Clone, Copy, Debug)]
pub struct QuerySpec {
    /// `nets`: `query.nets` for the MCP tool `run_tool`, `GET /q/nets`, `zap q nets`, the request `zap/query/nets` of the language
    /// server and the `kind` of [`Query`] and [`QueryResult`].
    pub name: &'static str,
    pub doc: &'static str,
    pub about: About,
    pub args: &'static [ArgSpec],
    /// The JSON Schema of `items` in the answer.
    #[cfg(feature = "schema")]
    pub result: fn() -> schemars::Schema,
}

/// Declares every query once: the request, the result and the entry of the registry.
macro_rules! queries {
    ($(
        $(#[doc = $doc:literal])+
        $variant:ident $name:literal about $about:ident $({ $(
            $(#[doc = $arg_doc:literal])+
            $arg:ident: $ty:ty = $need:ident $kind:ident $(($words:expr))?,
        )* })? -> $result:ty;
    )*) => {
        /// A question about the project ([`QUERIES`] lists them).
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[serde(tag = "kind")]
        pub enum Query {
            $(
                $(#[doc = $doc])+
                #[serde(rename = $name)]
                $variant $({ $($(#[doc = $arg_doc])+ $arg: $ty,)* })?,
            )*
        }

        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[serde(tag = "kind", content = "items")]
        pub enum QueryResult {
            $(#[serde(rename = $name)] $variant($result),)*
        }

        /// The query registry (docs 20): every interface offers exactly these.
        pub const QUERIES: &[QuerySpec] = &[$(QuerySpec {
            name: $name,
            doc: concat!($($doc),+),
            about: About::$about,
            args: &[$($(ArgSpec {
                name: stringify!($arg),
                ..registry::$need("", ArgKind::$kind $(($words))?, concat!($($arg_doc),+))
            }),*)?],
            #[cfg(feature = "schema")]
            result: || schemars::schema_for!($result),
        }),*];

        impl Query {
            pub fn name(&self) -> &'static str {
                match self {
                    $(Query::$variant { .. } => $name,)*
                }
            }
        }
    };
}

queries! {
    /// The instances with their component and parameter values, optionally only those at or below `prefix`.
    Instances "instances" about Design {
        /// Only what is at or below this design path (`ldo`, `bar.r`).
        prefix: Option<String> = optional Path,
    } -> Vec<InstanceInfo>;
    /// The parts that are alike: those for which everything holds that is asked, with their parameters, footprint and
    /// purposes. With `param` also where each part has that value from. `design.edit_parts` changes them together.
    Similar "similar" about Design {
        /// A part the others are like, by its design path.
        like: Option<String> = optional Path,
        /// In what they are like it: `component`, `footprint`, `meaning`, `module` (the same block around them) or the name
        /// of a parameter; `component`, `value` and `footprint` by default.
        same: Option<Vec<String>> = optional Texts,
        /// Only parts of this component (`Capacitor`).
        component: Option<String> = optional Text,
        /// Only parts with these values (`value=100nF`, `dielectric=X7R`). A quantity without a tolerance is the nominal.
        params: Option<Vec<String>> = optional Texts,
        /// Only parts that are there for this (`Decoupling`).
        meaning: Option<String> = optional Text,
        /// Only parts whose footprint or package has this in its name (`0402`).
        footprint: Option<String> = optional Text,
        /// Only parts at or below this design path.
        prefix: Option<String> = optional Path,
        /// Say where each part has this parameter from.
        param: Option<String> = optional Text,
    } -> Vec<SimilarPart>;
    /// The nets with their pins and meanings.
    Nets "nets" about Design {
        /// Only nets whose name or one of whose pins is at or below this design path.
        prefix: Option<String> = optional Path,
    } -> Vec<NetInfo>;
    /// The fields with their current values.
    Fields "fields" about Design {
        /// Only what is at or below this design path.
        prefix: Option<String> = optional Path,
    } -> Vec<FieldInfo>;
    /// How one field got its value: every statement in force with origin (stated, derived, default, policy, target),
    /// reason and source location, superseded statements, overrides and the fields linked to it.
    Explain "explain" about Design {
        /// The field's design path, relative to the root component (`r_top.value`).
        path: String = required Path,
    } -> Box<FieldExplanation>;
    /// An instance, port or net as the tree of the inspector: parameters, ports, nets, content and results, each object
    /// with its fields, named in the reader's language.
    Inspect "inspect" about Design {
        /// The design path; empty for the root component.
        path: String = required Path,
        /// `en` (the default) or `zh`.
        language: Option<String> = optional Text,
    } -> Box<Inspection>;
    /// The headlines of diagnostic codes in a language; codes it has none for are left out.
    Headlines "headlines" about Text {
        /// The codes (`erc.no_driver`), or all of one kind (`ops.*`).
        codes: Vec<String> = required Texts,
        /// `en` or `zh`.
        language: String = required Text,
    } -> BTreeMap<String, String>;
    /// What the meanings of the nets require of them (`requires pull_up`).
    Obligations "obligations" about Design -> Vec<ObligationInfo>;
    /// The netlist in the reference format (spec section 15).
    Netlist "netlist" about Design -> String;
    /// The findings of the compiler, ERC, DRC and lints for the current text, with severity, code, message, design
    /// path, source location and hints. Every given condition must hold.
    Findings "findings" about Text {
        /// At least this severe: `error`, `warning`, `info` or `hint`.
        severity: Option<String> = optional Text,
        /// At or below this design path.
        path: Option<String> = optional Path,
        /// In this file (`src/main.zap`).
        file: Option<String> = optional Path,
        /// The code starts with this (`erc.`, `field.empty`).
        code: Option<String> = optional Text,
        /// Each finding also as the command line prints it, with the source it is about.
        rendered: Option<bool> = optional Flag,
        /// Of this context; by default of the one that is shown.
        context: Option<String> = optional Text,
    } -> FindingList;
    /// The bill of materials: the parts to fit, equal ones in one line, with the part the lock chose.
    Bom "bom" about Design {
        /// Of this context; by default of the one that is shown.
        context: Option<String> = optional Text,
    } -> Vec<BomInfo>;
    /// Where the parts lie on the laid-out board (the pick and place data).
    Positions "positions" about Design -> Vec<PositionInfo>;
    /// What the boards of the context cost for each of its quantities, as ranges in USD: the pinned quote and whether it is
    /// still for this design, with stages, lines, rules and sources, and the totals pinned for the other contexts. It
    /// asks no provider: `zap quote` makes a new one.
    Quote "quote" about Design -> Box<crate::quote::QuoteReport>;
    /// Whether the context can be ordered: `ready`, else in `blocks` every reason with the thing it is about, why it blocks
    /// and what to do; in `looks` what a person should have seen before the order. It routes and solves nothing.
    Ready "ready" about Text {
        /// Of this context; by default of the one that is shown.
        context: Option<String> = optional Text,
    } -> Box<crate::ready::ReadyReport>;
    /// What solving would pin, against what is shown now: the parts that move, the connections that get copper, the parts that
    /// are bought. It changes nothing: `design.solve` pins it. As slow as solving is.
    Solve "solve" about Design {
        /// The board (the places, the copper and the numbers of the parts), the parts that are bought, or the sheets.
        of: Option<crate::order::Solvable> = optional OneOf(&crate::order::Solvable::NAMES),
        /// As if nothing had been pinned.
        fresh: Option<bool> = optional Flag,
    } -> Box<crate::order::SolveReport>;
    /// Where a part is used: every design of the project and of the projects it depends on, in each of its contexts, with
    /// the instances that are the part.
    WhereUsed "where_used" about Text {
        /// A component by its name (`Ap2112k33`), or a manufacturer's part number.
        part: String = required Text,
    } -> crate::where_used::WhereUsed;
    /// The direct current through the copper of the laid-out board, for the currents the design states: of each net the
    /// drop from its source to each pin that draws, and the tracks, necks and vias that get warmest. A supply whose
    /// current nobody states is listed with the pins that say nothing.
    Currents "currents" about Design {
        /// Only this net.
        net: Option<String> = optional Path,
        /// Also the copper as pieces with their drop and current density, to draw it.
        map: Option<bool> = optional Flag,
    } -> Box<crate::current::CurrentReport>;
    /// Pins and gates that should trade their nets, as `swappable(..)` allows it, because the connections on the laid-out
    /// board get shorter. Each comes with the operations that write it into the source; nothing swaps without them.
    Swaps "swaps" about Design {
        /// Only for the parts at or below this design path.
        prefix: Option<String> = optional Path,
    } -> Vec<SwapInfo>;
    /// What can be placed and bought. By `words`: the components of the project, its packages and std, and the parts and land
    /// patterns of the libraries on this machine, each with parameters, ports and what `use` takes. By `fits` or `like`: the
    /// real parts that a resistor or capacitor can be, and where none fits, what to ask for instead. Both with the offers of
    /// the newest supply data; the best first. `zap library add` takes one that is not `available` yet into the project.
    Parts "parts" about Text {
        /// Words from the name, value, part number, keywords or description, in any case of letters; none for everything.
        words: Option<String> = optional Text,
        /// The real parts that this instance can be (`c_in`).
        fits: Option<String> = optional Path,
        /// With `fits`: also those in other packages than the one it states, to choose another.
        any_package: Option<bool> = optional Flag,
        /// The real parts that this one could be, written as in the source, each parameter a value or a range:
        /// `Capacitor(value: 80nF .. 120nF, v_rated: >= 25V, package: ChipCap(I0402))`.
        like: Option<String> = optional Text,
        /// Only parts, or only land patterns.
        what: Option<crate::parts::PartKind> = optional OneOf(&crate::parts::PartKind::NAMES),
        /// Only from here: `project`, `std`, a package of the project, a library (`kicad`), or a family (`Yageo RC`).
        source: Option<String> = optional Text,
        /// Only what the project can use as it is.
        available: Option<bool> = optional Flag,
        /// Only on a package whose name has this in it (`SOT-23`).
        package: Option<String> = optional Text,
        /// Only with so many pins.
        pins: Option<i64> = optional Int,
        /// Only what the newest supply data has in stock, `quantity` of it.
        in_stock: Option<bool> = optional Flag,
        /// Only what is offered for at most this for one piece, with its currency (`0.05 USD`).
        price: Option<String> = optional Text,
        /// How many are bought, for `price` and `in_stock`; one by default.
        quantity: Option<i64> = optional Int,
        /// At most so many; 20 by default.
        limit: Option<i64> = optional Int,
    } -> crate::parts::PartsAnswer;
    /// The page of one part, by `source` and `id` of a hit of `parts`: its pins with their pads, parameters, land pattern, the
    /// size of its body, offers and the statement that places it, with `drawings` also what it looks like. It writes
    /// nothing, also for a part of a library that the project does not have yet.
    Part "part" about Text {
        /// As the hit has it (`project`, `std`, `kicad`, `Yageo RC`).
        source: String = required Text,
        /// As the hit has it (`std::passive::Resistor`, `Regulator_Linear:AP2112K-3.3`).
        id: String = required Text,
        /// For a real part of a family: what the search was asked with (`like` of `parts`).
        like: Option<String> = optional Text,
        /// How many are bought, for the prices; one by default.
        quantity: Option<i64> = optional Int,
        /// Also the symbol, the land pattern and the body, each as SVG: some ten thousand characters.
        drawings: Option<bool> = optional Flag,
    } -> Box<crate::parts::PartPage>;
    /// A route for the interactive track tool on the laid-out board, around the copper of other nets
    /// (`zap_geom::board::route_preview`).
    Route "route" about Design {
        /// Where it starts: a pin (`r1.a`) or a point.
        from: RouteEnd = required End,
        /// Where it ends.
        to: RouteEnd = required End,
        /// `top`, `bottom` or a stackup layer name.
        layer: String = required Text,
        /// The net, when no end is a pin.
        net: Option<String> = optional Path,
        /// The width of the track in nanometers; the board's rule by default.
        width_nm: Option<i64> = optional Int,
    } -> RouteProposal;
    /// What a drag of a routing tool does to the board, as a preview: the copper drawn and pushed, what the design rules
    /// say about it, the lengths. With `finish` also `ops`, the operations that write it as one transaction.
    RouteDrag "route_drag" about Design {
        /// `route` draws a track, `multi_route` several side by side, `drag` moves the corner, segment or via at `from`,
        /// `tune` gives tracks lobes to a length, `gloss` smooths them.
        tool: RouteTool = required OneOf(&["route", "multi_route", "drag", "tune", "gloss"]),
        /// Where the drag starts: pins or points on copper; several for `multi_route`.
        from: Option<Vec<RouteEnd>> = optional Ends,
        /// Where the pointer is: a pin or a point. For `tune` and `gloss` it is not needed.
        to: Option<RouteEnd> = optional End,
        /// The corners put down before, in order: `{x_nm, y_nm, via_to, via_kind}`, `via_to` naming the layer a via there
                /// leads to.
        legs: Option<Vec<RouteLeg>> = optional Legs,
        /// The copper layer the line starts on (`top`, `inner(1)`, `bottom`); for the other tools the one looked at first.
        layer: Option<String> = optional Text,
        /// `shove` (the default), `walkaround`, `hug` or `highlight`.
        mode: Option<RouteMode> = optional OneOf(&RouteMode::NAMES),
        /// Turns the first bend of the line the other way.
        flip: Option<bool> = optional Flag,
        /// The width; that of the net by default.
        width_nm: Option<i64> = optional Int,
        /// The gap between the lines of `multi_route`.
        gap_nm: Option<i64> = optional Int,
        /// The diameter and drill of new vias, when the target's are not wanted; both or neither.
        via_nm: Option<i64> = optional Int,
        /// See `via_nm`.
        drill_nm: Option<i64> = optional Int,
        /// For `tune` and `gloss`: the tracks, by name or by net, besides what lies at `from`.
        names: Option<Vec<String>> = optional Paths,
        /// For `tune`: the length to reach; the longest of the tracks by default.
        length_nm: Option<i64> = optional Int,
        /// For `tune`: how far from it a length may be.
        tolerance_nm: Option<i64> = optional Int,
        /// For `tune`: the form of the lobes.
        shape: Option<LobeShape> = optional OneOf(&LobeShape::NAMES),
        /// For `tune`: how far a lobe reaches from the line.
        amplitude_nm: Option<i64> = optional Int,
        /// For `tune`: the gap between the legs of a lobe.
        spacing_nm: Option<i64> = optional Int,
        /// The drag ends here: smooth the lines and give the operations.
        finish: Option<bool> = optional Flag,
    } -> Box<RoutePreview>;
    /// The layout statements, tracks and zones as the layout tools show and edit them.
    Layout "layout" about Design -> Box<LayoutInfo>;
    /// What made one thing drawn in a view: the statement of the project, the inner one it led to, the automatic tool
    /// and the statements that changed it. Nothing when the view has no such thing.
    Provenance "provenance" about View {
        /// The sheet of this instance, empty for the root's; without it the board.
        sheet: Option<String> = optional Path,
        /// The `source` of an item of the view's scene, as text.
        item: Option<String> = optional Text,
        /// Instead of `item`: the design path or net name of the thing.
        name: Option<String> = optional Path,
    } -> Vec<crate::scene::Provenance>;
    /// The `source` of every item of a view that the innermost statement at a place in the code made or changed.
    MadeBy "made_by" about View {
        /// The sheet of this instance, empty for the root's; without it the board.
        sheet: Option<String> = optional Path,
        /// The file (`src/main.zap`).
        file: String = required Path,
        /// The place in it, as an offset in bytes.
        byte: u32 = required Int,
    } -> Vec<u64>;
    /// The design path and the statement of every item of a view, for a drawing with links to the source.
    Sources "sources" about View {
        /// The sheet of this instance, empty for the root's; without it the board.
        sheet: Option<String> = optional Path,
    } -> Vec<ItemSource>;
    /// The contexts of the project (what can be built, with which campaigns order them together), the one the session
    /// builds, and where each module of the project occurs in it.
    Contexts "contexts" about Text -> Box<crate::context::ContextList>;
    /// The JSON Schema of `zap.toml`, with descriptions and choices, as text.
    ManifestSchema "manifest_schema" about Text -> String;
    /// What the names of a source file are, for colouring.
    Tokens "tokens" about Text {
        /// The source file (`src/main.zap`).
        path: String = required Path,
    } -> SourceTokens;
    /// Runs the tests of the project (`test Name for Module`) on the current text, simulations included, and says of
    /// every assertion whether it holds, what was measured and why it does not. It answers when they are done, with the
    /// voltages over time of the nets that the assertions read.
    Tests "tests" about Text {
        /// Only the tests whose name contains this.
        name: Option<String> = optional Text,
        /// Nets whose voltages over time are wanted too, as the module under test names them (`v3`, `usb.vcc`).
        probes: Option<Vec<String>> = optional Paths,
    } -> TestReport;
    /// The placements that fit the shape in a STEP file, the best one first: on the pads of a part, or resting on each
    /// of its sides. The first question about a file takes as long as importing it.
    Model "model" about Design {
        /// The STEP file, project-relative (`models/usb_c.step`).
        path: String = required Path,
        /// The part whose pads it is laid on (`j_usb`).
        on: Option<String> = optional Path,
        /// Also the triangles, to show it.
        shape: Option<bool> = optional Flag,
    } -> Box<ModelInfo>;
    /// What a DXF or SVG file holds: layers, blocks, unit, and the lines and painted areas of the picked part as
    /// `import_shape` reads them; or the curves `import_raster` finds in a PNG or JPEG file.
    Drawing "drawing" about Text {
        /// The file in the project's directory (`assets/logo.svg`).
        path: Option<String> = optional Path,
        /// Its content in base64 instead, for a file that is not in the project.
        data: Option<FileData> = optional Text,
        /// Only this layer (DXF), or the object or group of this id or label (SVG); every shown one by default.
        layer: Option<String> = optional Text,
        /// This block of a DXF file, in its own coordinates.
        block: Option<String> = optional Text,
        /// The length of one unit of the drawing in nanometers, instead of what the file states.
        unit_nm: Option<i64> = optional Int,
        /// Scaled evenly into a box of this width and of `fit_height_nm`, its lower left corner at the origin.
        fit_width_nm: Option<i64> = optional Int,
        /// The height of that box.
        fit_height_nm: Option<i64> = optional Int,
        /// The width of a picture in nanometers. The other arguments from here on are about pictures too.
        width_nm: Option<i64> = optional Int,
        /// What becomes of a picture; the outline of its ink by default.
        trace: Option<String> = optional OneOf(crate::drawing::TRACES),
        /// The brightness in percent below which a pixel is ink; 50 by default.
        threshold: Option<i64> = optional Int,
        /// What is brighter is ink.
        invert: Option<bool> = optional Flag,
        /// How far a line may be from the one in the picture, in nanometers.
        tolerance_nm: Option<i64> = optional Int,
        /// Spots and holes with a smaller area, in square micrometers, are left out.
        min_area_um2: Option<i64> = optional Int,
        /// The distance of the dots of a halftone in nanometers.
        pitch_nm: Option<i64> = optional Int,
        /// The smallest dot of a halftone, and its smallest gap, in nanometers.
        smallest_nm: Option<i64> = optional Int,
        /// How far its grid is turned, in degrees; 45 by default.
        angle: Option<i64> = optional Int,
    } -> Box<DrawingInfo>;
    /// What is different between two states of the project: two Git revisions, the texts as they are now and a revision,
    /// or two contexts. Each state is laid out from its own pins, and what only a tool did anew says so (`solved`).
    Diff "diff" about Text {
        /// The older state, a Git revision (`v1.2`, `main~2`). By default `HEAD`, or the texts as they are now where only the
        /// contexts differ.
        from: Option<String> = optional Text,
        /// The newer state, a Git revision. By default the texts as they are now.
        to: Option<String> = optional Text,
        /// The context the older state is built in; by default the one that is shown.
        from_context: Option<String> = optional Text,
        /// The context the newer state is built in; by default the one that is shown.
        to_context: Option<String> = optional Text,
    } -> Box<DiffReport>;
    /// The commits that changed the project, the newest first.
    Revisions "revisions" about Text {
        /// How many at most, 50 by default.
        count: Option<i64> = optional Int,
    } -> Vec<RevisionInfo>;
    /// A Typst document of the project laid out: the sizes of its pages and what Typst says of it.
    Document "document" about Text {
        /// The Typst file (`docs/review-Proto.typ`).
        path: String = required Path,
    } -> Box<DocumentPages>;
    /// A page of a Typst document as a PNG picture.
    DocumentPage "document_page" about Text {
        /// The Typst file.
        path: String = required Path,
        /// The page, from 1.
        page: i64 = required Int,
        /// The width of the picture in pixels, 1000 by default and 4096 at most.
        width: Option<i64> = optional Int,
    } -> Box<PageImage>;
    /// What lies at a place of a page of a Typst document: the Typst that made it, and in a drawing of the design the item
    /// with the Zap statement behind it.
    DocumentPlace "document_place" about Text {
        /// The Typst file.
        path: String = required Path,
        /// The page, from 1.
        page: i64 = required Int,
        /// From the left edge of the page, in micrometers.
        x_um: i64 = required Int,
        /// From the upper edge of the page, in micrometers.
        y_um: i64 = required Int,
    } -> Box<DocumentPlace>;
    /// A Typst document of the project as PDF, the same file `zap doc` writes.
    DocumentPdf "document_pdf" about Text {
        /// The Typst file.
        path: String = required Path,
    } -> FileData;
}

impl Query {
    /// The query `name` with `given` read as its arguments.
    pub fn read(name: &str, given: &Args) -> Result<Query, RegistryError> {
        let spec = QUERIES
            .iter()
            .find(|q| q.name == name)
            .ok_or_else(|| RegistryError::unknown(format!("there is no query `{name}`")))?;
        let mut object: serde_json::Map<String, serde_json::Value> =
            registry::read_args(spec.args, given)?.into_iter().collect();
        object.insert("kind".to_owned(), name.into());
        serde_json::from_value(object.into())
            .map_err(|e| RegistryError::argument(format!("the arguments of `{name}` do not fit: {e}")))
    }

    /// The view whose items the query is about; `None` for the others.
    pub fn view(&self) -> Option<crate::ViewKey> {
        match self {
            Query::Provenance { sheet, .. } | Query::MadeBy { sheet, .. } | Query::Sources { sheet } => {
                Some(crate::ViewKey::of_sheet(sheet.as_deref()))
            }
            _ => None,
        }
    }

    /// The two states a [`Query::Diff`] is about.
    pub fn sides(&self) -> Option<Sides> {
        let Query::Diff {
            from,
            to,
            from_context,
            to_context,
        } = self
        else {
            return None;
        };
        Some(Sides::of(
            from.as_deref(),
            to.as_deref(),
            from_context.as_deref(),
            to_context.as_deref(),
        ))
    }
    /// The context it asks about where it names one.
    pub fn context(&self) -> Option<&str> {
        match self {
            Query::Bom { context } | Query::Ready { context } | Query::Findings { context, .. } => {
                context.as_deref()
            }
            _ => None,
        }
    }
    /// Whether it is about a Typst document, which the program around the session lays out.
    pub fn is_of_document(&self) -> bool {
        matches!(
            self,
            Query::Document { .. }
                | Query::DocumentPage { .. }
                | Query::DocumentPlace { .. }
                | Query::DocumentPdf { .. }
        )
    }

    pub fn about(&self) -> About {
        let name = self.name();
        QUERIES
            .iter()
            .find(|q| q.name == name)
            .map_or(About::Design, |q| q.about)
    }
}

/// One entry of the answer to [`Query::Sources`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ItemSource {
    /// The `source` of the items ([`zap_scene::SourceId`]).
    pub id: u64,
    /// The design path or net name; empty for the board.
    pub path: String,
    /// The statement: `src/main.zap:41:3`.
    pub src: String,
}
/// One end of a [`Query::Route`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RouteEnd {
    /// The pad of a pin (`r1.a`).
    Pin { path: String },
    /// A point on the board, in nanometers.
    Point { x_nm: i64, y_nm: i64 },
}

/// The answer to [`Query::Route`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RouteProposal {
    /// From end to end, in nanometers; empty when there is no route.
    pub points: Vec<(i64, i64)>,
    pub net: Option<String>,
    pub width_nm: i64,
    pub clearance_nm: i64,
    /// Why there is no route.
    pub error: Option<String>,
}

/// The layout as the layout tools see it (answer to [`Query::Layout`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LayoutInfo {
    /// The relations, zones, `route` statements and the outline, in
    /// statement order.
    pub statements: Vec<StatementInfo>,
    pub tracks: Vec<TrackInfo>,
    /// The copper layers from the top, as the source names them (`top`, `inner(1)`, `bottom`).
    #[serde(default)]
    pub layers: Vec<String>,
    /// The instance paths the placement solver reports a conflict for.
    pub conflicts: Vec<String>,
}

/// One layout statement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StatementInfo {
    /// `near`, `pattern`, `align`, `dist`, `zone`, `route` or `outline`.
    pub kind: String,
    /// The statement in canonical form: what `set_layout`'s `replace` and `remove_layout` take.
    pub text: String,
    /// The instances or nets it names.
    pub names: Vec<String>,
    /// Where it acts on the board: the anchors of a constraint, the corners of a zone or the outline.
    pub points: Vec<(i64, i64)>,
    /// The length it states (a distance, a pitch, a margin), in nanometers.
    pub value_nm: Option<i64>,
    /// The placement solver could not satisfy it.
    pub conflict: bool,
    /// The file it is written in (`src/main.pcb.zap`).
    pub file: Option<String>,
}

/// A track as laid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TrackInfo {
    /// The track's name as written (`t1`), the stating instance's path in front for a block's track.
    pub name: String,
    pub net: Option<String>,
    pub width_nm: Option<i64>,
    pub nodes: Vec<NodeInfo>,
    /// Every span has copper.
    pub complete: bool,
}

/// A node of a track, in chain order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct NodeInfo {
    /// The node's name, or the pin for a pad node.
    pub name: String,
    pub at: Option<(i64, i64)>,
    /// A pad node (it follows its part and cannot be dragged).
    pub pad: bool,
    pub via: bool,
}

/// The answer to [`Query::Tokens`]: the tokens of the file at the answer's revision, in source order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SourceTokens {
    /// The names of the classes (`net`, `component`, `parameter`).
    pub classes: Vec<String>,
    /// Start and end in bytes, and the position of the class in `classes`.
    pub tokens: Vec<(u32, u32, u32)>,
}

/// The answer to a [`Query`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Answer {
    /// The session's revision the answer describes.
    pub revision: Revision,
    /// Whether the design is the current text's; `false` while the text does not elaborate (the answer
    /// then describes the last design that did). For findings also whether all rules have run: ask again
    /// while it is `false`.
    pub current: bool,
    pub result: QueryResult,
}

/// How many findings of each severity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FindingSummary {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
    pub hints: usize,
}

impl FindingSummary {
    pub fn of(findings: &[Report]) -> FindingSummary {
        let mut s = FindingSummary::default();
        for f in findings {
            match f.severity {
                Severity::Error => s.errors += 1,
                Severity::Warning => s.warnings += 1,
                Severity::Info => s.infos += 1,
                Severity::Hint => s.hints += 1,
            }
        }
        s
    }
}

/// The answer to [`Query::Model`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModelInfo {
    /// The STEP file, project-relative.
    pub path: String,
    pub parts: u32,
    pub triangles: u32,
    /// The units the file is drawn in.
    pub units: Vec<String>,
    /// What the import left out or guessed, for people.
    pub notes: Vec<String>,
    /// How the first placement lies on the pads; none without a part, or if no side of the model fits its pads.
    pub pins: Option<ModelPins>,
    /// The best one first. The others with `pins` fit the pads as well: a part with symmetric pins does not show where
    /// pin 1 is.
    pub placements: Vec<ModelPlacement>,
    /// With `shape`: its triangles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<ModelShape>,
}

/// How a model lies on the pads of a part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModelPins {
    pub footprint: String,
    /// The pads with a contact or pin of the model on them, of `pads`.
    pub matched: u32,
    pub pads: u32,
    /// The pins and contacts beside the pads.
    pub extra: u32,
}

/// Where a model can stand, as [`crate::op::Operation::SetModel`] takes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModelPlacement {
    /// In the frame of the footprint, in nanometers.
    pub at_nm: [i64; 3],
    /// About x, then y, then z, in microdegrees.
    pub rot_udeg: [i64; 3],
    /// Its size along the axes of the footprint.
    pub size_nm: [i64; 3],
    /// `contacts`, `housing` or `lowest point`.
    pub rests_on: String,
    /// The same in the frame of the board, whose lower face lies at z = 0; none while the part has no place there.
    pub on_board: Option<([i64; 3], [i64; 3])>,
}

/// One solid of a model, in the frame of its file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModelShape {
    /// sRGB with alpha, where the file states one.
    pub color: Option<[u8; 4]>,
    /// In micrometers.
    pub positions_um: Vec<[i32; 3]>,
    /// Three per triangle.
    pub indices: Vec<u32>,
}

/// The answer to [`Query::Findings`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FindingList {
    /// Of all findings, not only the listed ones.
    pub summary: FindingSummary,
    pub findings: Vec<Report>,
    /// With `rendered`: the listed ones as text for people.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rendered: Vec<String>,
}

impl FindingList {
    /// Those of `all` that `query` asks for, `rendered` being the text of each or nothing; `None` when it is no
    /// [`Query::Findings`] or its `severity` is none.
    pub fn of(query: &Query, all: &[Report], rendered: &[String]) -> Option<FindingList> {
        let Query::Findings {
            severity,
            path,
            file,
            code,
            rendered: _,
            context: _,
        } = query
        else {
            return None;
        };
        let least = match severity {
            Some(name) => Some(Severity::parse(name)?),
            None => None,
        };
        let below = |path: &str, of: &str| {
            path.strip_prefix(of)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
        };
        let wanted = |f: &Report| {
            least.is_none_or(|least| f.severity <= least)
                && path
                    .as_deref()
                    .is_none_or(|of| f.path.as_deref().is_some_and(|p| below(p, of)))
                && file
                    .as_deref()
                    .is_none_or(|file| f.location.as_ref().is_some_and(|l| l.file == file))
                && code.as_deref().is_none_or(|code| f.code.starts_with(code))
        };
        let texts = rendered.iter().zip(all).filter(|(_, f)| wanted(f));
        Some(FindingList {
            summary: FindingSummary::of(all),
            findings: all.iter().filter(|f| wanted(f)).cloned().collect(),
            rendered: texts.map(|(text, _)| text.clone()).collect(),
        })
    }
}

/// One line of the bill of materials.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BomInfo {
    /// The parts, by designator.
    pub references: Vec<String>,
    /// The component (`Resistor`).
    pub component: String,
    pub value: Option<String>,
    pub package: String,
    pub footprint: String,
    pub manufacturer: Option<String>,
    pub mpn: Option<String>,
    /// From whom the lock buys it, and the number there.
    pub distributor: Option<String>,
    pub sku: Option<String>,
    /// What is known of its life at the manufacturer (`active`, `not recommended for new designs`, `obsolete`,
    /// `unknown`); nothing where no part is chosen.
    #[serde(default)]
    pub market: Option<String>,
}

/// Where one part lies on the board.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PositionInfo {
    /// Its designator (`R1`).
    pub reference: String,
    pub path: String,
    pub x_nm: i64,
    pub y_nm: i64,
    /// Counterclockwise, in microdegrees.
    pub rot_udeg: i64,
    pub bottom: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct InstanceInfo {
    pub path: String,
    /// The component it instantiates.
    pub component: String,
    /// Parameters with their values as readable text (quantity parameters as the field they became).
    pub params: BTreeMap<String, String>,
    pub location: Option<Location>,
}

/// A proposal of [`Query::Swaps`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SwapInfo {
    /// The part; several where its module has copies, which all follow.
    pub parts: Vec<String>,
    /// Pairs of its pins or ports, one after the other.
    pub swaps: Vec<(String, String)>,
    /// How far the pins are from their nets now and after the swaps, together.
    pub before_nm: i64,
    pub after_nm: i64,
    /// One transaction.
    #[cfg_attr(feature = "schema", schemars(with = "Vec<serde_json::Value>"))]
    pub ops: Vec<crate::op::Operation>,
}

/// A part of [`Query::Similar`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SimilarPart {
    pub path: String,
    /// Its designator (`C1`).
    pub reference: String,
    pub component: String,
    pub footprint: String,
    /// What it is there for, by name (`Decoupling`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meanings: Vec<String>,
    /// Its parameters with their values, as [`InstanceInfo::params`].
    pub params: BTreeMap<String, String>,
    /// Where the parameter that was asked for has its value from; nothing where it has no such parameter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<WrittenAt>,
}

/// Where a value is written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WrittenAt {
    pub by: WrittenBy,
    pub location: Option<Location>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum WrittenBy {
    /// An argument of its call, or of the call of a block that hands the value on.
    Argument,
    /// An `override` or a derived module.
    Patch,
    /// Nothing: the call would get the argument.
    Open,
    /// A `default`. An edit of many parts leaves it.
    Default,
    /// A calculation, a name or a transform. An edit of many parts leaves it.
    Computed,
}

impl WrittenBy {
    /// Whether an edit of many parts writes there.
    pub fn is_editable(self) -> bool {
        !matches!(self, WrittenBy::Default | WrittenBy::Computed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct NetInfo {
    pub name: String,
    pub pins: Vec<String>,
    /// The meanings of the net, implied ones included.
    pub meanings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FieldInfo {
    pub path: String,
    /// The current set as readable text (`10kΩ ± 1%`, `3.3V | 5V`, `any`, `empty`).
    pub value: String,
    /// Whether the field is contradictory (its set is empty).
    pub empty: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FieldExplanation {
    pub path: String,
    pub value: String,
    /// What the field could be before any statement (its kind).
    pub top: String,
    /// The statements in force, each narrowing the field.
    pub bounds: Vec<BoundInfo>,
    /// Statements set aside by an override, transform or waive.
    pub superseded: Vec<BoundInfo>,
    /// The replacements (`override`, `waive`) in force.
    pub replacements: Vec<BoundInfo>,
    /// The soft preferences, as text.
    pub prefers: Vec<String>,
    /// Fields joined to this one (through connected interfaces), whose statements narrow it too.
    pub linked: Vec<String>,
}

/// The answer to [`Query::Inspect`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Inspection {
    pub path: String,
    /// What an instance is an instance of (`Resistor`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    /// What that is called in the language asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// What an instance is there for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub purposes: Vec<InspectNode>,
    /// Where the limits of a part come from; absent where there is no reason to ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<LimitsInfo>,
    /// Those that have something, in the order of [`SectionKind`].
    pub sections: Vec<InspectSection>,
}

/// What is known of what a part bears and needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LimitsInfo {
    /// `unknown`, `catalogue` or `datasheet`.
    pub known: String,
    /// The place in the catalogue or datasheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The supply pins of which nobody says what they bear.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open: Vec<String>,
}

/// The sections of a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum SectionKind {
    Parameters,
    Ports,
    Nets,
    Content,
    Results,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct InspectSection {
    pub kind: SectionKind,
    pub nodes: Vec<InspectNode>,
}

/// What a node of an [`Inspection`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum InspectKind {
    Parameter,
    Port,
    Net,
    /// A part of a port or net: `bus.sda`, `io[2]`.
    Member,
    Instance,
    Field,
    /// `value` is the meaning as the source has it, `label` what it is called.
    Meaning,
    /// `value` is the purpose as the source has it (`PullUp(sda)`), `label` what its meaning is called.
    Purpose,
    /// The net a port is on, or the pins on a net, in `value`.
    Connection,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct InspectNode {
    pub kind: InspectKind,
    /// As the source has it, below the node above (`a`, `voltage`, `[2]`).
    pub name: String,
    /// The design path; for a value with an evaluated field, the one [`Query::Explain`] takes. Empty without one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// What it is called in the language asked for, or in English; absent where nobody named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// The field is contradictory.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub empty: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<InspectNode>,
}
/// One statement about a field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BoundInfo {
    pub set: String,
    /// `derived`, `stated`, `default`, `policy` or `target`.
    pub origin: String,
    pub reason: Option<String>,
    pub location: Option<Location>,
    /// The source text of the statement, when the location is known.
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ObligationInfo {
    pub net: String,
    pub meaning: String,
    pub requirement: String,
    pub location: Option<Location>,
}
