//! What a design says to the tools that lay out, route, draw and export it: the design model of `zap-model` and the
//! statements of its facts as plain data.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use zap_base::diag::{Diagnostic, Span};
use zap_base::world::Date;
use zap_geom::board::PartFootprint;
use zap_geom::footprint::Options;
use zap_geom::layers::FabProfile;
use zap_geom::stack::BoardStack;
use zap_model::{Affinity, BoardLayout, Design as Model, Path, PlaceAxis, Placed, Purpose, SchLayout};

use super::packages;
use super::query::design::{self, Design};
use super::query::fragment::Finding;
use super::query::path::Path as LocalPath;
use super::query::world::World;
use super::symbols::{self, PartSymbol};
use crate::outcome::{DerivedNet, Note, Obligation, PinSpec, Todo, Waiver};

mod again;
pub mod assembly;
pub mod codes;
mod current;
mod dimension;
mod document;
mod generated;
mod layers;
mod layout;
pub mod mech;
mod mirror;
mod model;
pub mod needles;
mod notes;
pub mod numbering;
pub mod panel;
mod placed;
pub mod production;
pub mod quote;
mod read;
mod relation;
pub mod release;
mod rules;
mod schematic;
mod shape;
mod signal;
mod stackup;
mod stage;
mod statement;
mod target;

mod swap;
mod track;
mod tracked;
mod tune;
pub use super::query::eval::board::{StatedFact, Statements};
pub use super::query::eval::current::Rail;
pub use again::{Earlier, Kept};
pub(super) use layers::of_board_in_part;
pub(super) use model::dim_of_type;
pub use rules::{BoardFinding, has_rules_of_a_board, over_board};
pub(super) use shape::given;

/// A design in the form the engines and views read.
#[derive(Clone, Debug, Default)]
pub struct Lowered {
    /// The instances with their ports and parameters, the nets and the settled fields.
    pub design: Model,
    /// The nets with at least one pin, in path order of their names.
    pub nets: Arc<Vec<DerivedNet>>,
    /// The netlist reference format (spec 16.2).
    pub netlist_text: Arc<String>,
    /// The meanings of every net that has any, implied ones included, by net name.
    pub meanings: Arc<BTreeMap<Path, Vec<String>>>,
    /// The meanings a part states on its own pins.
    pub pin_meanings: Arc<BTreeMap<Path, Vec<String>>>,
    /// `require`, `provide` and `unavailable` in force.
    pub specs: Vec<PinSpec>,
    /// What the meanings of the nets with a pin ask for, met or not.
    pub obligations: Vec<Obligation>,
    /// The project file that declares each component of the design.
    pub declared_in: BTreeMap<String, String>,
    /// The land pattern of every part that has one.
    pub parts: Arc<BTreeMap<Path, PartFootprint>>,
    /// How every part with a drawing of its own is drawn.
    pub symbols: Arc<BTreeMap<Path, PartSymbol>>,
    /// Poses with a position by instance path, each in the frame of the instance around it.
    pub placements: BTreeMap<Path, Placed>,
    /// Poses without a position, relations the placer solves, the outline, tracks, zones and routes.
    pub layout: BoardLayout,
    /// The stackups of the board and its bends; empty where the layout states none and the target's holds.
    pub regions: BoardStack,
    /// The facts behind `layout`, for the rules about the finished board ([`over_board`]).
    pub statements: Statements,
    /// What stated purposes and relations want close together.
    pub affinities: Vec<Affinity>,
    pub purposes: Vec<Purpose>,
    /// `swappable`: which connections of a part can take each other's place.
    pub swaps: Vec<zap_model::SwapGroup>,
    pub schematic: SchLayout,
    /// Stated bodies: of parts, and of what stands beside the board.
    pub mechanics: zap_geom::mech::Mechanics,
    /// The dimensions of the board's drawings; nothing is laid out by them.
    pub dimensions: Vec<zap_model::DimensionSpec>,
    /// `drawing` and `section`.
    pub documents: zap_model::Documents,
    pub notes: Vec<Note>,
    pub todos: Vec<Todo>,
    /// Every `waive`, with the findings it took away; one of several subjects is one for each.
    pub waivers: Vec<Waiver>,
    /// The findings of the query core and of the facts that no waiver covers, by file path and place.
    pub diagnostics: Vec<Diagnostic>,
    findings: Vec<(LocalPath, Finding)>,
    /// The first thing the design model did not take, which is a defect of the lowering and never the design's fault.
    pub refused: Option<String>,
    /// For [`lower_design`] after the next edit; `None` where the model did not take everything.
    pub kept: Option<Arc<Kept>>,
    /// How many instances the model took anew; the others are those of the earlier design.
    pub anew: usize,
    /// How many `track` statements were read; the tracks of the others are those of the earlier design.
    pub tracks_read: usize,
}

/// The design with everything its facts state.
///
/// `options` are the values of the board's manufacturer for the land patterns. `today` decides which waivers have
/// expired, unless the context has a date; without either none has.
pub fn lower(w: &World<'_>, design: &Design, options: &Options, today: Option<Date>) -> Lowered {
    let target = production::of(w, design).target;
    lower_for(w, design, target.as_ref(), options, today)
}

/// [`lower`] for another target than the one the context states.
pub fn lower_for(
    w: &World<'_>,
    design: &Design,
    target: Option<&FabProfile>,
    options: &Options,
    today: Option<Date>,
) -> Lowered {
    lowered(w, design, target, options, today, None, true)
}

/// [`lower_for`] without the rules that go over the whole design, for whoever shows the design before they have run:
/// [`judge`] runs them. A waiver of what they find counts as unused until then.
///
/// `earlier` saves work where the edit since then left the structure as it was; the result is the same without it.
pub fn lower_design(
    w: &World<'_>,
    design: &Design,
    target: Option<&FabProfile>,
    options: &Options,
    today: Option<Date>,
    earlier: Option<&Earlier<'_>>,
) -> Lowered {
    lowered(w, design, target, options, today, earlier, false)
}

/// What the model refused, with the path it is about.
fn said(error: &zap_model::ModelError) -> String {
    use zap_model::ModelErrorKind::{
        DuplicatePath, MissingScope, UnknownField, UnknownInstance, UnknownObject,
    };
    match error.kind() {
        DuplicatePath { path }
        | MissingScope { path }
        | UnknownField { path }
        | UnknownInstance { path }
        | UnknownObject { path } => format!("{error} (`{path}`)"),
        _ => error.to_string(),
    }
}

/// What the rules over a design find, and the waivers that took something away.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Judged {
    /// By file path and place.
    pub found: Vec<Diagnostic>,
    /// The statements of the waivers, each once.
    pub used: Vec<Span>,
}

/// Runs the rules that need no board over the design that [`lower_design`] lowered; `waivers` are those of its result.
pub fn judge(w: &World<'_>, design: &Design, waivers: &[Waiver]) -> Judged {
    w.set_rates(design.context.value("rates"));
    let read = read::Read::new(w, design);
    notes::judged(&read, rules::over_design(&read), waivers)
}

fn lowered(
    w: &World<'_>,
    design: &Design,
    target: Option<&FabProfile>,
    options: &Options,
    today: Option<Date>,
    earlier: Option<&Earlier<'_>>,
    with_rules: bool,
) -> Lowered {
    // The same rates the design was built with: `w` may be another view of the program.
    w.set_rates(design.context.value("rates"));
    let today = production::date_of(&design.context).or(today);
    let read = read::Read::new(w, design);
    let same = earlier.and_then(|e| Some((e, e.same(w, design)?)));
    let carried = same.as_ref().and_then(|(e, same)| model::again(&read, e, same));
    let mut out = carried.unwrap_or_else(|| {
        let mut out = Lowered::default();
        model::build(&read, &mut out);
        out
    });
    // Asked for here, the netlist goes on to the next design with the model.
    out.design.netlist();
    let model = out.design.clone();
    mech::build(&read, &mut out);
    shape::faults(&read, &mut out);
    stackup::build(&read, &mut out);
    let poses = layout::build(&read, &mut out, same.as_ref().map(|(e, same)| (*e, same)));
    let tracks = same.as_ref().map(|(e, _)| &*e.kept.tracks);
    let tracks = track::build(&read, &mut out, tracks);
    out.tracks_read = tracks.read;
    layers::faults(&read, target, &mut out);
    let same = same.as_ref();
    let (mut is_well_packed, mut is_well_drawn) = (true, true);
    match same.and_then(|(e, same)| e.parts(w, design, same, options)) {
        Some(parts) => out.parts = parts,
        None => {
            let packages = packages::build(w, design, options);
            is_well_packed = packages.findings.is_empty();
            out.parts = Arc::new(packages.parts);
            out.findings.extend(packages.findings);
        }
    }
    match same.and_then(|(e, same)| e.symbols(w, design, same)) {
        Some(symbols) => out.symbols = symbols,
        None => {
            let symbols = symbols::build(w, design);
            is_well_drawn = symbols.findings.is_empty();
            out.symbols = Arc::new(symbols.parts);
            out.findings.extend(symbols.findings);
        }
    }
    out.kept = out.refused.is_none().then(|| {
        Arc::new(Kept {
            model,
            nets: Arc::clone(&out.nets),
            netlist_text: Arc::clone(&out.netlist_text),
            meanings: Arc::clone(&out.meanings),
            pin_meanings: Arc::clone(&out.pin_meanings),
            declared_in: out.declared_in.clone(),
            tracks: Arc::new(tracks),
            poses,
            options: *options,
            reads: w.reads(),
            parts: is_well_packed.then(|| Arc::clone(&out.parts)),
            symbols: is_well_drawn.then(|| Arc::clone(&out.symbols)),
        })
    });
    stage::build(&read, &mut out);
    release::build(&read, &mut out);
    mirror::build(&read, &mut out);
    relation::build(&read, &mut out);
    signal::build(&read, &mut out);
    current::build(&read, &mut out);
    swap::build(&read, &mut out);
    tune::build(&read, &mut out);
    generated::build(&read, &mut out);
    out.layout.apart = rules::apart(&read);
    schematic::build(&read, &mut out);
    dimension::build(&read, &mut out);
    document::build(&read, &mut out);
    notes::build(&read, &mut out);
    notes::repeated(&read, &mut out);
    if with_rules {
        out.findings.extend(rules::over_design(&read));
    }
    notes::settle(&read, &mut out, today);
    out
}

/// A path of the query core as the design model says it.
pub fn model_path(of: &LocalPath) -> Path {
    model::path(of)
}

/// The findings of a project without a module that can be the root: its `package` and `symbol` modules are checked.
pub fn without_design(w: &World<'_>, options: &Options) -> Vec<Diagnostic> {
    let mut found = design::findings(w, None);
    found.extend(packages::alone(w, options));
    found.extend(symbols::alone(w));
    design::reported(w, found)
}
impl Lowered {
    /// The placements reference format (spec section 16.3).
    pub fn placements_text(&self) -> String {
        let decimal = |micro: i64| {
            let text = format!(
                "{}.{:06}",
                micro.unsigned_abs() / 1_000_000,
                micro.unsigned_abs() % 1_000_000
            );
            let sign = if micro < 0 { "-" } else { "" };
            format!("{sign}{}", text.trim_end_matches('0').trim_end_matches('.'))
        };
        let mut out = String::new();
        for (path, p) in &self.placements {
            let (x, y) = (decimal(p.position.x.0), decimal(p.position.y.0));
            let _ = write!(out, "{path}: ({x}mm, {y}mm) rot {}deg", decimal(p.rotation.0));
            out.push_str(match p.mirror {
                Some(PlaceAxis::X) => " mirror x",
                Some(PlaceAxis::Y) => " mirror y",
                None => "",
            });
            out.push_str(if p.bottom { " bottom" } else { "" });
            out.push_str(if p.locked { " locked\n" } else { "\n" });
        }
        out
    }
    /// Adds a finding about a fact the instance `at` states.
    fn found(&mut self, read: &read::Read<'_, '_>, at: usize, finding: Finding) {
        let path = read
            .design
            .instances
            .get(at)
            .map_or_else(LocalPath::root, |i| i.path.clone());
        self.findings.push((path, finding));
    }
}
