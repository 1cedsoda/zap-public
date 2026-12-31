//! Answers to [`Query`]s about a [`Build`], as plain readable data: the same for the editor server, the command
//! line, the language server and agents.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use zap_base::diag::{Diagnostic, Location, SourceLookup, Span, render, report_all};
use zap_base::units::{DisplayOptions, Quantity, format_range};
use zap_base::world::{Root, VPath};
use zap_build::testing::Engine;
use zap_build::{Build, BuildOptions, Checks};
use zap_lang::facts::production::{Stage, StageKind, Stock};
use zap_lang::project::Sources;
use zap_model::fast::FastMap;
use zap_model::field::ValueSet;
use zap_model::{Design, Path, Value};
use zap_protocol::context::{CampaignInfo, ContextList, ModuleInfo, ModuleName};
use zap_protocol::op::{ObjectPath, Operation};
use zap_protocol::order::OrderInfo;
use zap_protocol::query::{
    BomInfo, BoundInfo, FieldExplanation, FieldInfo, FindingList, InstanceInfo, NetInfo, ObligationInfo,
    PositionInfo, Query, QueryResult, SourceTokens, SwapInfo,
};
use zap_protocol::where_used::{PartUse, UsingDesign, WhereUsed};
use zap_solvers::board::pinned::Solve;
use zap_solvers::board::swap::SwapProposal;
use zap_syntax::highlight::Class;

use super::similar::similar;
use crate::editor::{codes, compare, drawing, parts, provenance, testing, views};

/// Why a query has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoAnswer {
    /// One of [`codes`].
    pub code: &'static str,
    /// For people.
    pub message: String,
}

impl NoAnswer {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> NoAnswer {
        let message = message.into();
        NoAnswer { code, message }
    }
}

/// The names and texts of the files spans point into.
pub(crate) struct Texts(Sources);

impl Texts {
    pub(crate) fn of(build: &Build) -> Texts {
        let mut sources = Sources::new();
        for file in sources_of(build) {
            sources.add_file(build.world(), file);
        }
        Texts(sources)
    }

    pub(crate) fn name(&self, file: zap_base::diag::FileId) -> Option<&str> {
        self.0.name(file)
    }

    pub(crate) fn text(&self, file: zap_base::diag::FileId) -> Option<&str> {
        self.0.text(file)
    }
    fn location(&self, span: Span) -> Option<Location> {
        zap_base::diag::locate(span, &self.0)
    }

    fn source(&self, span: Span) -> Option<String> {
        let text = self.0.text(span.file)?;
        text.get(span.start as usize..span.end as usize)
            .map(str::to_owned)
    }
}

pub(super) fn sources_of(build: &Build) -> impl Iterator<Item = zap_base::diag::FileId> + '_ {
    let files = build.files().files().unwrap_or_default();
    files.into_iter().filter(|file| {
        build
            .world()
            .path(*file)
            .is_some_and(|p| p.path.to_string().ends_with(".zap"))
    })
}

/// The contexts of the project of `build` and what it builds.
pub fn contexts(build: &Build) -> ContextList {
    let name = |(file, name): &(String, String)| ModuleName {
        file: file.clone(),
        name: name.clone(),
    };
    let options = build.options();
    ContextList {
        contexts: build.context_names(),
        context: build.context_name(),
        chosen: options.context.is_some() || options.module.is_some(),
        module: options.module.as_ref().map(name),
        designators: Default::default(),
        designator_places: Vec::new(),
        renumbers: build.designators().differs(),

        order: order(build),
        campaigns: build
            .campaigns()
            .into_iter()
            .map(|c| CampaignInfo {
                name: c.name,
                contexts: c.contexts,
            })
            .collect(),
        modules: build
            .blocks()
            .into_iter()
            .map(|(module, instances)| ModuleInfo {
                module: name(&module),
                instances,
            })
            .collect(),
    }
}

/// What the context in force says of an order.
fn order(build: &Build) -> OrderInfo {
    let Some(production) = build.production() else {
        return OrderInfo::default();
    };
    let stages = &production.stages;
    let count = |kind: StageKind| stages.iter().filter(|s| s.kind == kind).count();
    let (fabs, smts, hands) = (
        count(StageKind::Fab),
        count(StageKind::Smt),
        count(StageKind::Hand),
    );
    let mut by_hand = stages.iter().filter(|s| s.kind == StageKind::Hand);
    let is_plain = |s: &Stage| s.by == "InHouse" && !s.custom && s.stock == Stock::Consigned;
    let others = by_hand.clone().any(|s| !is_plain(s)) || hands > smts;
    OrderInfo {
        fab: production.target.as_ref().map(|target| target.name.to_string()),
        quantity: production.quantity.clone(),
        assembled: stages.iter().any(|s| s.kind.assembles()),
        staged: !stages.is_empty(),
        by_hand: by_hand
            .next()
            .map(|s| s.parts.iter().map(ToString::to_string).collect())
            .unwrap_or_default(),
        own_stages: others || fabs > 1 || smts > 1 || fabs + smts + hands < stages.len(),
    }
}
/// The options of `build` for a build that is only asked: it shows what is pinned and solves nothing.
pub(crate) fn read_only(build: &Build) -> BuildOptions {
    BuildOptions {
        solve: Solve {
            read: true,
            ..Default::default()
        },
        module: None,
        // Another board would push out what the edits of the one that is shown go by.
        layouts: Default::default(),
        ..build.options().clone()
    }
}

/// The project of `build` in another context.
pub(crate) fn in_context(build: &Build, context: &str) -> Result<Build, NoAnswer> {
    if !build.context_names().iter().any(|name| name == context) {
        let message = format!("there is no context `{context}`");
        return Err(NoAnswer::new(codes::NO_CONTEXT, message));
    }
    let options = BuildOptions {
        context: Some(context.to_owned()),
        ..read_only(build)
    };
    Ok(Build::new(build.files().clone(), build.root(), options))
}
/// The answer to `query`, or why there is none. `engine` runs the simulations of [`Query::Tests`]; without one the
/// tests that need it say so.
pub fn answer(build: &Build, query: &Query, engine: Option<&Engine>) -> Result<QueryResult, NoAnswer> {
    if let Some(context) = query.context()
        && build.context_name().as_deref() != Some(context)
    {
        return answer(&in_context(build, context)?, query, engine);
    }
    match query {
        Query::Tests { name, probes } => {
            let wanted = testing::Wanted::of(name, probes);
            Ok(QueryResult::Tests(testing::test(build, engine, &wanted)))
        }
        Query::Parts { .. } => parts::search(build, query).map(QueryResult::Parts),
        Query::Part {
            source,
            id,
            like,
            quantity,
            drawings,
        } => parts::page_of(
            build,
            (source, id),
            like.as_deref(),
            *quantity,
            drawings.unwrap_or_default(),
        )
        .map(|page| QueryResult::Part(Box::new(page))),
        Query::Contexts => Ok(QueryResult::Contexts(Box::new(contexts(build)))),
        Query::ManifestSchema => Ok(QueryResult::ManifestSchema(zap_build::target::manifest_schema())),
        Query::Tokens { path } => tokens(build, path).map(QueryResult::Tokens),
        Query::Model { .. } => Err(NoAnswer::new(
            codes::NO_MODELS,
            "a model is imported by an editor session, not from a build",
        )),
        Query::Drawing { path, data, .. } => {
            let bytes = match (path, data) {
                (None, Some(data)) => data.0.clone(),
                (Some(path), None) => read(build, path)?,
                _ => return Err(NoAnswer::new(codes::BAD_QUERY, drawing::ONE_SOURCE)),
            };
            drawing::answer(&bytes, query).map(|info| QueryResult::Drawing(Box::new(info)))
        }
        Query::Revisions { count } => compare::revisions(build, *count).map(QueryResult::Revisions),
        Query::Document { .. }
        | Query::DocumentPage { .. }
        | Query::DocumentPlace { .. }
        | Query::DocumentPdf { .. } => Err(NoAnswer::new(
            codes::BAD_QUERY,
            "a document is laid out by the program around a build",
        )),
        Query::Headlines { codes, language } => {
            Ok(QueryResult::Headlines(super::inspect::headlines(codes, language)))
        }
        Query::Findings { .. } => {
            let analysis = build.analysis(Checks::All);
            findings(&analysis.diagnostics, &analysis.sources, query)
        }
        Query::Ready { .. } => {
            let sources = build.analysis(Checks::All).sources.clone();
            let report = super::ready::report(build, &build.ready(), sources, false);
            Ok(QueryResult::Ready(Box::new(report)))
        }
        Query::WhereUsed { part } => Ok(QueryResult::WhereUsed(where_used(build, part))),

        _ if !build.elaborated().elaborated => Err(NoAnswer::new(
            codes::NO_DESIGN,
            "the design has not elaborated yet",
        )),
        Query::Solve { of, fresh } => {
            let solved = super::solve::solve(build, of.unwrap_or_default(), fresh.unwrap_or(false))?;
            Ok(QueryResult::Solve(Box::new(solved.report)))
        }
        Query::Diff { .. } => {
            let made = compare::Comparison::new(build, &query.sides().unwrap_or_default())?;
            Ok(QueryResult::Diff(Box::new(made.report)))
        }
        Query::Provenance { .. } | Query::MadeBy { .. } | Query::Sources { .. } => {
            let view = query
                .view()
                .filter(|v| views::exists(v, Some(build.elaborated())));
            let drawn = view.and_then(|view| views::draw(&view, Some(build)));
            let drawn =
                drawn.ok_or_else(|| NoAnswer::new(codes::UNKNOWN_VIEW, "the design has no such sheet"))?;
            provenance::answer(&drawn.trace(build), build, query)
        }
        _ => about_design(build, query).map_err(|message| NoAnswer::new(codes::UNKNOWN_PATH, message)),
    }
}

fn read(build: &Build, path: &str) -> Result<Vec<u8>, NoAnswer> {
    let missing = || NoAnswer::new(codes::UNREADABLE, format!("the project has no file `{path}`"));
    let vpath = VPath::new(path).map_err(|_| missing())?;
    let id = build
        .world()
        .resolve(&Root::Project, &vpath)
        .map_err(|_| missing())?;
    let bytes = build.world().bytes(id).map_err(|_| missing())?;
    Ok(bytes.as_slice().to_vec())
}

/// Those of `diagnostics` that `query` asks for.
pub(crate) fn findings(
    diagnostics: &[Diagnostic],
    sources: &Sources,
    query: &Query,
) -> Result<QueryResult, NoAnswer> {
    let rendered = match query {
        Query::Findings {
            rendered: Some(true), ..
        } => diagnostics.iter().map(|d| render(d, sources)).collect(),
        _ => Vec::new(),
    };
    FindingList::of(query, &report_all(diagnostics, sources), &rendered)
        .map(QueryResult::Findings)
        .ok_or_else(|| NoAnswer::new(codes::BAD_QUERY, "a severity is error, warning, info or hint"))
}
fn where_used(build: &Build, part: &str) -> WhereUsed {
    let found = build.where_used(part);
    let designs = found.designs.into_iter().map(|design| UsingDesign {
        project: design.project,
        context: design.context,
        root: design.root,
        uses: design
            .uses
            .into_iter()
            .map(|of| PartUse {
                path: of.path,
                component: of.component,
                part: of.part,
                fitted: of.fitted,
            })
            .collect(),
    });
    WhereUsed {
        designs: designs.collect(),
        unread: found.unread,
    }
}
/// The bill of materials with what the lock chose; without a readable lock with what the design says.
fn bom(build: &Build) -> Vec<BomInfo> {
    build
        .bom(&zap_base::units::DisplayOptions::default())
        .into_iter()
        .map(|line| {
            let market = Some(line.market_text().to_owned()).filter(|m| !m.is_empty());
            let bought = line.supply.filter(|s| !s.distributor.is_empty());
            let (distributor, sku) = bought.map(|s| (s.distributor, s.sku)).unzip();
            BomInfo {
                references: line.references,
                component: line.part,
                value: line.value.map(|v| v.text),
                package: line.package,
                footprint: line.footprint,
                manufacturer: line.manufacturer,
                mpn: line.mpn,
                distributor,
                sku,
                market,
            }
        })
        .collect()
}

fn positions(build: &Build) -> Vec<PositionInfo> {
    let design = &build.elaborated().design;
    let placements = &build.layout().board.placements;
    let designators = &build.designators().assembly;
    let parts = design
        .instances()
        .iter()
        .filter(|(path, i)| design.component(&i.def).is_some_and(|def| def.part) && design.is_fitted(path));
    parts
        .filter_map(|(path, _)| {
            let world = placements.world(path)?;
            Some(PositionInfo {
                reference: designators.reference(path),
                path: path.to_string(),
                x_nm: world.frame.translation.x.0,
                y_nm: world.frame.translation.y.0,
                rot_udeg: world.frame.rotation.0,
                bottom: world.side == zap_geom::layers::Side::Bottom,
            })
        })
        .collect()
}
fn about_design(build: &Build, query: &Query) -> Result<QueryResult, String> {
    let design = &**build.elaborated();
    let texts = &Texts::of(build);
    let d = &design.design;
    Ok(match query {
        Query::Instances { prefix } => {
            let (mut places, mut written) = (provenance::Places::new(texts), Values::default());
            let asked = d.instances().iter();
            QueryResult::Instances(
                asked
                    .filter(|(path, _)| !path.is_root() && within(path, prefix.as_deref()))
                    .map(|(path, instance)| InstanceInfo {
                        path: path.to_string(),
                        component: instance.type_name().to_owned(),
                        params: params(d, path, &mut written),
                        location: places.location(instance.span),
                    })
                    .collect(),
            )
        }
        Query::Similar { .. } => QueryResult::Similar(similar(build, texts, query)?),
        Query::Nets { prefix } => QueryResult::Nets(
            design
                .nets
                .iter()
                .filter(|net| {
                    within(&net.name, prefix.as_deref())
                        || net.pins.iter().any(|p| within(p, prefix.as_deref()))
                })
                .map(|net| NetInfo {
                    name: net.name.to_string(),
                    pins: net.pins.iter().map(ToString::to_string).collect(),
                    meanings: design.meanings.get(&net.name).cloned().unwrap_or_default(),
                })
                .collect(),
        ),
        Query::Fields { prefix } => QueryResult::Fields(
            d.fields()
                .iter()
                .filter(|(path, _)| within(path, prefix.as_deref()))
                .map(|(path, field)| FieldInfo {
                    path: path.to_string(),
                    value: field_text(d, path),
                    empty: field.is_empty(),
                })
                .collect(),
        ),
        Query::Explain { path } => {
            let parsed = Path::parse(path).ok_or_else(|| format!("`{path}` is not a design path"))?;
            let field = d
                .field(&parsed)
                .ok_or_else(|| format!("`{path}` is not a field of the design"))?;
            let bound = |set: String, origin: &str, reason: Option<String>, span: Span| BoundInfo {
                set,
                origin: origin.to_owned(),
                reason,
                location: texts.location(span),
                source: texts.source(span),
            };
            let mut linked: Vec<String> = d
                .field_links()
                .iter()
                .filter_map(|l| {
                    if l.a == parsed {
                        Some(l.b.to_string())
                    } else if l.b == parsed {
                        Some(l.a.to_string())
                    } else {
                        None
                    }
                })
                .collect();
            linked.sort();
            QueryResult::Explain(Box::new(FieldExplanation {
                path: parsed.to_string(),
                value: field_text(d, &parsed),
                top: field.top().to_string(),
                bounds: field
                    .bounds()
                    .iter()
                    .map(|b| {
                        bound(
                            b.set.to_string(),
                            b.origin.kind.name(),
                            b.origin.reason.clone(),
                            b.origin.span,
                        )
                    })
                    .collect(),
                superseded: field
                    .superseded()
                    .into_iter()
                    .map(|b| {
                        bound(
                            b.set.to_string(),
                            b.origin.kind.name(),
                            b.origin.reason.clone(),
                            b.origin.span,
                        )
                    })
                    .collect(),
                replacements: field
                    .replacements()
                    .iter()
                    .map(|r| {
                        let b = r.bound();
                        bound(
                            b.set.to_string(),
                            r.kind().name(),
                            b.origin.reason.clone(),
                            b.origin.span,
                        )
                    })
                    .collect(),
                prefers: field
                    .prefers()
                    .iter()
                    .map(|p| format!("{:?} ({})", p.prefer, p.origin.kind.name()))
                    .collect(),
                linked,
            }))
        }
        Query::Inspect { path, language } => QueryResult::Inspect(Box::new(super::inspect::inspect(
            build,
            path,
            language.as_deref().unwrap_or("en"),
        )?)),
        Query::Obligations => QueryResult::Obligations(
            design
                .obligations
                .iter()
                .map(|o| ObligationInfo {
                    net: o.net.to_string(),
                    meaning: o.meaning.clone(),
                    requirement: o.requirement.clone(),
                    location: texts.location(o.span),
                })
                .collect(),
        ),
        Query::Netlist => QueryResult::Netlist(design.netlist_text.to_string()),
        Query::Bom { .. } => QueryResult::Bom(bom(build)),
        Query::Positions => QueryResult::Positions(positions(build)),
        Query::Quote => QueryResult::Quote(Box::new(super::quote::quote(build)?)),
        Query::Currents { net, map } => QueryResult::Currents(Box::new(super::current::currents(
            build,
            net.as_deref(),
            map.unwrap_or_default(),
        ))),
        Query::Swaps { prefix } => QueryResult::Swaps(swaps(build, prefix.as_deref())),
        Query::ManifestSchema
        | Query::Contexts
        | Query::Parts { .. }
        | Query::Part { .. }
        | Query::Tokens { .. }
        | Query::Model { .. }
        | Query::Drawing { .. }
        | Query::Provenance { .. }
        | Query::MadeBy { .. }
        | Query::Sources { .. }
        | Query::Document { .. }
        | Query::DocumentPage { .. }
        | Query::DocumentPlace { .. }
        | Query::DocumentPdf { .. }
        | Query::Diff { .. }
        | Query::Solve { .. }
        | Query::Revisions { .. }
        | Query::Findings { .. }
        | Query::Ready { .. }
        | Query::WhereUsed { .. }
        | Query::Tests { .. }
        | Query::Headlines { .. } => {
            return Err("the query is not about the design".to_owned());
        }
        Query::Route {
            from,
            to,
            layer,
            net,
            width_nm,
        } => {
            return crate::editor::layout::route(build, (from, to), layer, net.as_deref(), *width_nm);
        }
        Query::RouteDrag { .. } => {
            let answer = crate::editor::routing::Routing::default().answer(build, query);
            return answer.ok_or_else(|| "the query is not about routing".to_owned());
        }
        Query::Layout => crate::editor::layout::layout(build, texts),
    })
}

fn swaps(build: &Build, prefix: Option<&str>) -> Vec<SwapInfo> {
    let design = &build.elaborated().design;
    let info = |found: SwapProposal| {
        let part = found.parts.iter().find(|p| within(p, prefix))?;
        // The module that has the part is where the swap is written.
        let around = part.owner(|p| design.instance(p).is_some());
        let module = design.instance(&around)?.type_name();
        let instance = ObjectPath::new([module, &part.below(&around)?.to_string()]);
        let op = |(a, b): &(Path, Path)| Operation::SwapPins {
            instance: instance.clone(),
            a: a.to_string(),
            b: b.to_string(),
        };
        Some(SwapInfo {
            ops: found.swaps.iter().map(op).collect(),
            parts: found.parts.iter().map(ToString::to_string).collect(),
            swaps: found
                .swaps
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            before_nm: found.before.0,
            after_nm: found.after.0,
        })
    };
    build.swaps().into_iter().filter_map(info).collect()
}
/// The classes of the tokens of a source file.
fn tokens(build: &Build, path: &str) -> Result<SourceTokens, NoAnswer> {
    let file = VPath::new(path)
        .ok()
        .filter(|_| path.ends_with(".zap"))
        .and_then(|p| build.world().resolve(&Root::Project, &p).ok())
        .ok_or_else(|| {
            NoAnswer::new(
                codes::UNKNOWN_PATH,
                format!("the project has no source file `{path}`"),
            )
        })?;
    let found = build.tokens(file);
    let classes = Class::ALL;
    Ok(SourceTokens {
        classes: classes.iter().map(|c| c.name().to_owned()).collect(),
        tokens: found
            .iter()
            .filter_map(|t| {
                let class = classes.iter().position(|c| *c == t.class)?;
                Some((t.start, t.end, u32::try_from(class).ok()?))
            })
            .collect(),
    })
}

/// Whether `path` is `prefix` or below it (`r` contains `r.value` and `r[2]`, not `r2`).
pub(super) fn within(path: &Path, prefix: Option<&str>) -> bool {
    let Some(prefix) = prefix.filter(|p| !p.is_empty()) else {
        return true;
    };
    let text = path.to_string();
    text == prefix
        || text
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
}

/// The texts of parameters. A design has thousands of parts and few values, and writing a range with its units takes longer
/// than everything else about an instance.
#[derive(Default)]
pub(super) struct Values<'a>(FastMap<&'a str, Vec<(&'a Value, String)>>);

impl<'a> Values<'a> {
    /// A parameter with another value at every instance would be compared with all of them.
    const EACH: usize = 16;

    fn text(&mut self, name: &'a str, value: &'a Value) -> String {
        let known = self.0.entry(name).or_default();
        if let Some((_, text)) = known.iter().find(|(v, _)| *v == value) {
            return text.clone();
        }
        let text = value_text(value);
        if known.len() < Self::EACH {
            known.push((value, text.clone()));
        }
        text
    }
}

/// The parameters of the instance at `path`: discrete ones as written, quantity ones as the field they
/// became.
pub(super) fn params<'a>(
    design: &'a Design,
    path: &Path,
    written: &mut Values<'a>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(instance) = design.instance(path) else {
        return out;
    };
    for (name, value) in &instance.params {
        let text = match value {
            Value::Str(text) => text.clone(),
            other => written.text(name, other),
        };
        out.insert(name.clone(), text);
    }
    if let Some(def) = design.component(&instance.def) {
        for name in def.params.keys() {
            let field = path.child(name.as_str());
            if !out.contains_key(name) && design.field(&field).is_some() {
                out.insert(name.clone(), field_text(design, &field));
            }
        }
    }
    out
}

/// The parameters of one instance.
pub(super) fn params_text(design: &Design, path: &Path) -> BTreeMap<String, String> {
    params(design, path, &mut Values::default())
}
/// A field's value as text: a single quantity around its nominal (`10kΩ ± 1%`), else the set.
pub(crate) fn field_text(design: &Design, path: &Path) -> String {
    let Some(field) = design.field(path) else {
        return String::new();
    };
    let set = field.value();
    let nominal = set.dim().zip(design.nominal(path));
    set_text(set, nominal.map(|(dim, n)| Quantity::new(dim, n)).as_ref())
}

/// A value as a person writes it: a range of a quantity around its nominal (`10kΩ ± 1%`), as [`field_text`] has it.
fn value_text(value: &Value) -> String {
    if let Value::Range(range) = value
        && let Some(Value::Quantity(nominal)) = range.nominal()
        && let Some(set) = range.to_set()
    {
        return set_text(&set, Some(nominal));
    }
    value.to_string()
}

fn set_text(set: &ValueSet, nominal: Option<&Quantity>) -> String {
    let single = set.parts().and_then(|parts| match parts.as_slice() {
        [one] => Some(*one),
        _ => None,
    });
    match (set.dim(), single) {
        (Some(dim), Some(si)) => format_range(
            &Quantity { dim, si },
            nominal,
            table(),
            None,
            &DisplayOptions::default(),
        ),
        _ => set.to_string(),
    }
}

pub(super) fn table() -> &'static zap_base::units::UnitTable {
    static TABLE: OnceLock<zap_base::units::UnitTable> = OnceLock::new();
    TABLE.get_or_init(zap_base::units::UnitTable::standard)
}
