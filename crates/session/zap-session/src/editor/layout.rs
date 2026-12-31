//! Answers for the layout tools: the layout statements with where they act on the laid-out board
//! ([`zap_protocol::Query::Layout`]) and routes the interactive track tool proposes
//! ([`zap_protocol::Query::Route`]). Both lay the board out the way the board view does.

use zap_solvers::board::tracks::{GridRouter, PreviewRules, RouteEnd};
use zap_solvers::route::Unrouted;

use zap_geom::board::Board;
use zap_solvers::board::BoardSetup;

use zap_base::num::{Nm, Point2};
use zap_build::Build;
use zap_lang::outcome::Elaborated;
use zap_model::{LayoutRule, LengthBound, NodePos, OutlineSpec, Path, PlaceAnchor, TrackLayer};
use zap_protocol::query::{
    LayoutInfo, NodeInfo, QueryResult, RouteEnd as WireEnd, RouteProposal, StatementInfo, TrackInfo,
};

use crate::editor::query::Texts;

/// The placement solver's conflicts: solving alone takes milliseconds, unlike routing and pouring.
fn conflicts(elaborated: &Elaborated, setup: &BoardSetup) -> Vec<zap_base::diag::Diagnostic> {
    let design = &elaborated.design;
    let mut options =
        zap_solvers::board::affinity::place_options(design, &elaborated.affinities, &setup.footprints);
    options.held.extend(elaborated.placements.keys().cloned());
    zap_solvers::board::solve_layout(
        design,
        &zap_geom::board::Placements::from_placed(&elaborated.placements),
        &elaborated.layout,
        &setup.footprints,
        None,
        &options,
    )
    .diagnostics
    .into_iter()
    .filter(|d| d.code.as_str() == "solve.conflict")
    .collect()
}

fn pair(p: Point2) -> (i64, i64) {
    (p.x.0, p.y.0)
}

/// A track layer from its written name.
pub(crate) fn track_layer(name: &str) -> TrackLayer {
    match name {
        "top" => TrackLayer::Top,
        "bottom" => TrackLayer::Bottom,
        other => TrackLayer::Named(other.to_owned()),
    }
}

pub(crate) fn route(
    build: &Build,
    (from, to): (&WireEnd, &WireEnd),
    layer: &str,
    net: Option<&str>,
    width_nm: Option<i64>,
) -> Result<QueryResult, String> {
    let end = |e: &WireEnd| -> Result<RouteEnd, String> {
        Ok(match e {
            WireEnd::Pin { path } => {
                RouteEnd::Pin(Path::parse(path).ok_or_else(|| format!("`{path}` is no design path"))?)
            }
            WireEnd::Point { x_nm, y_nm } => RouteEnd::Point(Point2::new(Nm(*x_nm), Nm(*y_nm))),
        })
    };
    let (from, to) = (end(from)?, end(to)?);
    let setup = build.setup();
    let elaborated = build.elaborated();
    let board = &build.layout().board;
    let rules = PreviewRules {
        net: net.map(str::to_owned),
        width: width_nm.map(Nm).or(Some(setup.rules.width)),
        clearance: Some(setup.rules.clearance),
        edge: setup.rules.edge,
        bare_hole: setup.rules.bare_hole,
    };
    let router = GridRouter::default();
    let found = zap_solvers::board::tracks::route_preview(
        &elaborated.design,
        board,
        &elaborated.layout,
        &setup.footprints,
        (&from, &to),
        &track_layer(layer),
        &rules,
        &router,
    );
    Ok(QueryResult::Route(match found {
        Ok(p) => RouteProposal {
            points: p.points.into_iter().map(pair).collect(),
            net: p.net,
            width_nm: p.width.0,
            clearance_nm: p.clearance.0,
            error: None,
        },
        Err(e) => RouteProposal {
            points: Vec::new(),
            net: net.map(str::to_owned),
            width_nm: width_nm.unwrap_or(zap_solvers::board::tracks::DEFAULT_WIDTH.0),
            clearance_nm: zap_solvers::board::tracks::DEFAULT_CLEARANCE.0,
            error: Some(why(&e)),
        },
    }))
}

/// Why there is no route, for people.
fn why(unrouted: &Unrouted) -> String {
    match unrouted {
        Unrouted::NoPath => "every way between the two is blocked".to_owned(),
        Unrouted::TooLarge { cells } => format!("the board is too large to search: {cells} cells"),
        Unrouted::OutsideOutline => "an end lies outside the board".to_owned(),
        Unrouted::Relations(said) => said.clone(),
        Unrouted::Waiting => "nobody has asked for a route since the ends changed".to_owned(),
    }
}
/// The name of a relation and the length it states.
fn related(rule: &LayoutRule) -> (&'static str, Option<i64>) {
    match rule {
        LayoutRule::Dist { bound, .. } => ("dist", Some(bound_value(bound))),
        LayoutRule::Align { .. } => ("align", None),
        LayoutRule::Pattern { step, .. } => ("pattern", Some(step.0.0.abs().max(step.1.0.abs()))),
        LayoutRule::Gap { bound, .. } => {
            let kind = if matches!(bound, zap_model::LengthBound::AtLeast(_)) {
                "apart"
            } else {
                "near"
            };
            (kind, Some(bound_value(bound)))
        }
        LayoutRule::Clearance { min, .. } => ("clearance", Some(min.0)),
        LayoutRule::Region { margin, outside, .. } => {
            (if *outside { "outside" } else { "inside" }, Some(margin.0))
        }
        LayoutRule::SameSide { .. } => ("same_side", None),
        LayoutRule::On { .. } => ("on", None),
        LayoutRule::Symmetric { .. } => ("symmetric", None),
        LayoutRule::Order { .. } => ("order", None),
        LayoutRule::Distribute { .. } => ("distribute", None),
        LayoutRule::Arrange { step, .. } => ("align", step.map(|s| s.0)),
        LayoutRule::Hull { .. } => ("compact", None),
        LayoutRule::Loop { .. } => ("loop", None),
    }
}
/// Where an anchor lies on the board: a pin's pad center, else the part's origin.
fn anchor_point(
    anchor: &PlaceAnchor,
    board: &Board,
    pads: &[zap_geom::board::PadCopper],
) -> Option<(i64, i64)> {
    match anchor {
        PlaceAnchor::Pin { pin, .. } => pads
            .iter()
            .find(|p| p.pin.as_ref() == Some(pin))
            .map(|p| pair(p.center)),
        PlaceAnchor::Pad { pin, pad, .. } => pads
            .iter()
            .find(|p| {
                let number = p.terminal.as_ref().and_then(|t| t.pad.as_deref());
                p.pin.as_ref() == Some(pin) && number.is_none_or(|n| n == pad)
            })
            .map(|p| pair(p.center)),
        PlaceAnchor::Origin(part) | PlaceAnchor::Center(part) => origin(part, board),
        PlaceAnchor::Item { .. } => None,
        PlaceAnchor::Offset { anchor, by } => {
            let of = anchor.instance();
            let placements = &board.placements;
            let frame = placements
                .world(of)
                .map(|w| w.frame)
                .or_else(|| placements.frame(of));
            let frame = frame.unwrap_or(zap_geom::sketch::Frame::IDENTITY);
            let by = frame.apply_vec(zap_base::num::Vec2::new(by.x, by.y))?;
            let from = match &**anchor {
                PlaceAnchor::Origin(_) => pair(frame.apply_point(Point2::ORIGIN)?),
                anchor => anchor_point(anchor, board, pads)?,
            };
            Some((from.0 + by.x.0, from.1 + by.y.0))
        }
    }
}

fn origin(part: &Path, board: &Board) -> Option<(i64, i64)> {
    let world = board.placements.world(part)?;
    world.frame.apply_point(Point2::new(Nm(0), Nm(0))).map(pair)
}

fn bound_value(bound: &LengthBound) -> i64 {
    match bound {
        LengthBound::Equal(v) | LengthBound::AtMost(v) | LengthBound::AtLeast(v) => v.0,
    }
}

/// The statement at `span` in canonical form, else as written.
pub(crate) fn statement_text(texts: &Texts, span: zap_base::diag::Span) -> String {
    let text = texts.text(span.file).unwrap_or("");
    let own = text
        .get(span.start as usize..span.end as usize)
        .unwrap_or("")
        .trim();
    // The span of a fact is its call; the statement may give it a name.
    let whole = zap_syntax::layout::statement_at(text, span).unwrap_or(own);
    zap_syntax::layout::canonical_statement(whole).unwrap_or_else(|| whole.to_owned())
}

pub(crate) fn layout(build: &Build, texts: &Texts) -> QueryResult {
    let (elaborated, setup) = (build.elaborated(), build.setup());
    let design = &elaborated.design;
    let layout = &elaborated.layout;
    let board = &build.layout().board;
    let pads = zap_geom::board::pad_copper(design, board, &setup.footprints);
    let found = conflicts(elaborated, setup);
    let conflicts: Vec<&zap_base::diag::Diagnostic> = found.iter().collect();
    let in_conflict = |span: zap_base::diag::Span| {
        conflicts
            .iter()
            .any(|d| d.span == span || d.labels.iter().any(|l| l.span == span))
    };
    let file = |span: zap_base::diag::Span| texts.name(span.file).map(str::to_owned);
    let mut statements = Vec::new();
    for c in &layout.constraints {
        let (kind, points, value) = match &c.rule {
            LayoutRule::Dist { a, b, bound, .. } => (
                "dist",
                [anchor_point(a, board, &pads), anchor_point(b, board, &pads)]
                    .into_iter()
                    .flatten()
                    .collect(),
                Some(bound_value(bound)),
            ),
            LayoutRule::Align { anchors, .. } => (
                "align",
                anchors
                    .iter()
                    .filter_map(|a| anchor_point(a, board, &pads))
                    .collect(),
                None,
            ),
            LayoutRule::Pattern { parts, step } => (
                "pattern",
                parts.iter().filter_map(|p| origin(p, board)).collect(),
                Some(step.0.0.abs().max(step.1.0.abs())),
            ),
            rule => {
                let (kind, value) = related(rule);
                let mut points: Vec<(i64, i64)> = Vec::new();
                for part in rule.involved() {
                    points.extend(origin(part, board).filter(|p| !points.contains(p)));
                }
                (kind, points, value)
            }
        };
        statements.push(StatementInfo {
            kind: kind.to_owned(),
            text: statement_text(texts, c.span),

            names: c.rule.movable().into_iter().map(ToString::to_string).collect(),
            points,
            value_nm: value,
            conflict: in_conflict(c.span),
            file: file(c.span),
        });
    }
    if let Some((spec, span)) = &layout.outline {
        let value = match spec {
            OutlineSpec::Fit { margin, .. } => Some(margin.0),
            _ => None,
        };
        statements.push(StatementInfo {
            kind: "outline".to_owned(),
            text: statement_text(texts, *span),

            names: Vec::new(),
            points: board.outline.outer.iter().copied().map(pair).collect(),
            value_nm: value,
            conflict: false,
            file: file(*span),
        });
    }
    let judge = zap_geom::board::relation::Judge::new(design, &setup.footprints, &board.placements);
    for zone in &layout.zones {
        // Of an area in several pieces, the piece that reaches furthest shows where the zone is.
        let points = match zap_geom::board::zones::zone_contours(zone, &judge) {
            Some(contours) => contours
                .into_iter()
                .max_by_key(|c| zap_geom::poly::Shape::polygon(c).map_or(0, |s| s.area()))
                .unwrap_or_default(),
            None => board.outline.outer.clone(),
        };
        let points = points.into_iter().map(pair).collect();
        statements.push(StatementInfo {
            kind: "zone".to_owned(),
            text: statement_text(texts, zone.span),

            names: vec![zone.net.to_string()],
            points,
            value_nm: Some(zone.clearance.0),
            conflict: false,
            file: file(zone.span),
        });
    }
    for route in &layout.autoroutes {
        statements.push(StatementInfo {
            kind: "route".to_owned(),
            text: statement_text(texts, route.span),

            names: vec![
                route
                    .net
                    .as_ref()
                    .map_or_else(|| "all".to_owned(), ToString::to_string),
            ],
            points: Vec::new(),
            value_nm: route.width.map(|w| w.0),
            conflict: false,
            file: file(route.span),
        });
    }
    let netlist = design.netlist();
    let tracks = layout
        .tracks
        .iter()
        .map(|t| {
            let net = t.pins().find_map(|p| netlist.net_of(p)).map(|n| n.name.clone());
            let frame = board.placements.frame(&t.instance);
            let nodes = t
                .nodes
                .iter()
                .map(|n| {
                    let at = match &n.pos {
                        NodePos::Pad { pin, .. } => pads
                            .iter()
                            .find(|p| p.pin.as_ref() == Some(pin))
                            .map(|p| pair(p.center)),
                        NodePos::Fixed(p) if t.instance.is_root() => Some(pair(*p)),
                        NodePos::Fixed(p) => frame.and_then(|f| f.apply_point(*p)).map(pair),
                        _ => None,
                    };
                    NodeInfo {
                        name: n.name.clone(),
                        at,
                        pad: matches!(n.pos, NodePos::Pad { .. }),
                        via: n.via.is_some(),
                    }
                })
                .collect();
            TrackInfo {
                name: t.path.to_string(),
                net,
                width_nm: t.width.map(|w| w.0),
                nodes,
                complete: true,
            }
        })
        .collect();
    let conflict_paths = conflicts.iter().filter_map(|d| d.path.clone()).collect();
    QueryResult::Layout(Box::new(LayoutInfo {
        statements,
        tracks,
        layers: {
            let count = board.stackup.copper().len();
            (0..count)
                .map(|l| crate::editor::routing::layer_name(l, count))
                .collect()
        },
        conflicts: conflict_paths,
    }))
}
