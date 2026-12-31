//! What the board says of its routing, for every front end: the lengths and connections the router did not reach, read
//! from the board that is laid out anyway, and that a design has connections nobody has routed for good.

use std::collections::BTreeSet;

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::num::Nm;
use zap_geom::board::codes::{ROUTE_GENERATED, ROUTE_TUNE, ROUTE_UNROUTED};
use zap_geom::board::zones::{ZONE_EMPTY, ZONE_INVALID};
use zap_geom::stack::codes::LAYER_REGION;
use zap_model::{BoardLayout, Path};
use zap_rules::drc::codes::{DANGLING, UNROUTED};
use zap_solvers::board::pinned::Outcome;
use zap_solvers::board::vias::ViaMenu;
use zap_solvers::solver::State;

use crate::{Build, target};

/// The design leaves connections to the router, and no result is pinned (warning where they are missing on the board,
/// information where it shows what the router would do; at the subject).
pub const PIN_MISSING: Code = Code("pin.missing");

/// What a board without its routing leaves open.
struct Waiting {
    /// The nets the router has something to do for.
    nets: BTreeSet<String>,
    /// The tracks with a piece that is left to it.
    tracks: BTreeSet<Path>,
}

impl Build {
    /// Whether a statement lays copper that can fall short of what it asks for.
    pub(crate) fn is_routed(&self) -> bool {
        let layout = &self.elaborated().layout;
        !(layout.autoroutes.is_empty()
            && layout.tracks.is_empty()
            && layout.bundles.is_empty()
            && layout.tunes.is_empty()
            && layout.generated.is_empty())
    }

    /// `route.tune`, `route.generated` and `route.unrouted` of the board. Lays it out where the design routes anything.
    pub(crate) fn route_findings(&self) -> Vec<Diagnostic> {
        if !self.is_routed() {
            return Vec::new();
        }
        self.said_of(&[ROUTE_GENERATED, ROUTE_TUNE, ROUTE_UNROUTED])
    }

    /// `board.zone_invalid`, and `board.zone_empty` where no rules of a target say so. A layer that the board does not have
    /// is `layer.region` already where the statement names it by its number.
    fn zone_findings(&self, found: &[Diagnostic]) -> Vec<Diagnostic> {
        if self.elaborated().layout.zones.is_empty() {
            return Vec::new();
        }
        let program = &self.whole_program().diagnostics;
        let is_known = |d: &Diagnostic| {
            let mut others = found.iter().chain(program.iter());
            others.any(|o| o.span == d.span && (o.code == d.code || o.code == LAYER_REGION))
        };
        let mut said = self.said_of(&[ZONE_INVALID, ZONE_EMPTY]);
        said.retain(|d| !(is_known(d) || d.code == ZONE_EMPTY && self.drc().is_some()));
        said
    }

    /// What laying the board out said under one of `codes`, where its statements stand now.
    fn said_of(&self, codes: &[Code]) -> Vec<Diagnostic> {
        let layout = self.layout();
        let now = places(&self.elaborated().layout);
        let moved = |span: Span| {
            let at = layout.places.iter().position(|p| *p == span);
            at.and_then(|i| now.get(i)).copied().unwrap_or(span)
        };
        let said = layout.solution.diagnostics.iter();
        said.filter(|d| codes.contains(&d.code))
            .map(|d| Diagnostic {
                span: moved(d.span),
                ..d.clone()
            })
            .collect()
    }

    /// The findings on the finished copper: those of the target's rules with the levels of the manifest, and those of
    /// the routing. A connection that waits for its routing is none of them: `pin.missing` says so once for all.
    pub(crate) fn copper_findings(&self) -> Vec<Diagnostic> {
        if self.device().is_some() {
            return self.device_findings();
        }
        let mut found = self
            .drc()
            .map_or_else(Vec::new, |drc| target::drc_findings(self.manifest(), drc));
        found.extend(self.route_findings());
        let of_zones = self.zone_findings(&found);
        found.extend(of_zones);
        found.extend(self.panel_findings());
        let open = self.unrouted_copies();
        if !open.is_empty() {
            let is_open = |d: &Diagnostic| {
                let of = d.path.as_deref().and_then(Path::parse);
                of.is_some_and(|of| open.iter().any(|copy| of.starts_with(copy)))
            };
            found.retain(|d| ![UNROUTED, DANGLING].contains(&d.code) || !is_open(d));
        }
        if self.has_no_layout() {
            found = self.one_for_the_layout(found);
        }
        let Some(waiting) = self.waiting() else {
            return found;
        };
        let open: Vec<Diagnostic> = self
            .drc()
            .into_iter()
            .flat_map(|drc| &drc.violations)
            // A stated track may end where a wire is to go on.
            .filter(|v| [UNROUTED, DANGLING].contains(&v.code))
            .filter(|v| v.nets.iter().all(|n| waiting.nets.contains(n)))
            .map(|v| v.diagnostic())
            .collect();
        let waits = |d: &Diagnostic| match d.code {
            ROUTE_UNROUTED => true,
            ROUTE_TUNE => {
                let track = d.path.as_deref().and_then(Path::parse);
                track.is_some_and(|t| waiting.tracks.contains(&t))
            }
            UNROUTED | DANGLING => open.iter().any(|o| o.message == d.message && o.path == d.path),
            _ => false,
        };
        let waivers = &self.elaborated().waivers;
        let placements = &self.layout().board.placements;
        // One that `[lints]` makes an error still stops a release, and a waiver that lost its finding would be reported
        // as unused.
        found.retain(|d| !waits(d) || d.is_error() || waivers.iter().any(|w| w.covers(d, placements)));
        found
    }

    /// Whether nothing says where a part goes or how the copper runs.
    fn has_no_layout(&self) -> bool {
        let e = self.elaborated();
        let layout = &e.layout;
        !self.is_routed()
            && e.placements.is_empty()
            && layout.poses.is_empty()
            && layout.constraints.is_empty()
            && layout.zones.is_empty()
            && layout.artwork.is_empty()
    }

    /// `found` with one finding at the root in place of one per open net; a net with a waiver keeps its own.
    fn one_for_the_layout(&self, found: Vec<Diagnostic>) -> Vec<Diagnostic> {
        let e = self.elaborated();
        let Some(root) = e.design.instance(&Path::root()) else {
            return found;
        };
        let placements = &self.layout().board.placements;
        let (open, mut rest): (Vec<Diagnostic>, Vec<Diagnostic>) = found
            .into_iter()
            .partition(|d| d.code == UNROUTED && !e.waivers.iter().any(|w| w.covers(d, placements)));
        if let Some(first) = open.first() {
            let nets = match open.len() {
                1 => "1 net is".to_owned(),
                n => format!("{n} nets are"),
            };
            let message = format!("`{}` has no layout: {nets} not connected", root.type_name());
            let mut one = Diagnostic::warning(UNROUTED, root.span, message)
                .with_hint("state `route(all)` in the layout file beside it (`main.pcb.zap` for `main.zap`), then `zap solve`");
            one.severity = first.severity;
            rest.push(one);
        }
        rest
    }

    /// The drills the vias may have that wait for the router.
    pub(crate) fn awaited_drills(&self) -> BTreeSet<Nm> {
        match self.waiting() {
            Some(_) => ViaMenu::of(&self.layout().board, &self.setup().rules)
                .drills()
                .collect(),
            None => BTreeSet::new(),
        }
    }
    pub(crate) fn is_waiting(&self) -> bool {
        self.waiting().is_some()
    }
    /// What waits for the router, where this build only reads and nothing is pinned.
    fn waiting(&self) -> Option<Waiting> {
        if !self.options().solve.read || !self.is_routed() {
            return None;
        }
        let route = &self.layout().pinned.as_ref()?.route;
        if route.state != State::Open || route.conflicts.is_empty() {
            return None;
        }
        let e = self.elaborated();
        let netlist = e.design.netlist();
        let waits = |path: &Path| {
            let prefix = format!("{path}: ");
            route.conflicts.iter().any(|c| c.item.starts_with(&prefix))
        };
        let bundled = |path: &Path| {
            let mut bundles = e.layout.bundles.iter();
            bundles.any(|b| b.members.contains(path) && waits(&b.path))
        };
        let tracks = e.layout.tracks.iter();
        let tracks: Vec<_> = tracks.filter(|t| waits(&t.path) || bundled(&t.path)).collect();
        let of_tracks = tracks.iter().flat_map(|t| t.on_net());
        let of_routes = e.layout.autoroutes.iter().filter_map(|r| r.net.as_ref());
        let mut nets: BTreeSet<String> = of_tracks
            .chain(of_routes)
            .filter_map(|path| Some(netlist.net_of(path)?.name.clone()))
            .collect();
        if e.layout.autoroutes.iter().any(|r| r.net.is_none()) {
            nets.extend(netlist.nets().iter().map(|n| n.name.clone()));
        }
        Some(Waiting {
            nets,
            tracks: tracks.iter().map(|t| t.path.clone()).collect(),
        })
    }
}

/// Where the statements stand that `route.tune`, `route.generated` and `route.unrouted` are about. Two layouts with one fingerprint have
/// the same statements in the same order.
pub(crate) fn places(layout: &BoardLayout) -> Vec<Span> {
    let tracks = layout.tracks.iter();
    let tracks = tracks.flat_map(|t| t.spans.iter().map(|s| s.span).chain([t.span]));
    tracks
        .chain(layout.bundles.iter().map(|b| b.span))
        .chain(layout.autoroutes.iter().map(|r| r.span))
        .chain(layout.tunes.iter().map(|t| t.span))
        .chain(layout.generated.iter().map(|g| g.span))
        .chain(layout.zones.iter().map(|z| z.span))
        .collect()
}
/// `pin.missing` for the routing of `subject`.
pub(crate) fn missing(subject: &str, route: &Outcome, at: Span) -> Option<Diagnostic> {
    let found = match (route.state, route.conflicts.len()) {
        (State::Open, 1..) => {
            let count = match route.conflicts.len() {
                1 => "1 connection waits".to_owned(),
                n => format!("{n} connections wait"),
            };
            let message = format!("nothing of `{subject}` is routed yet: {count} for the router");
            Diagnostic::warning(PIN_MISSING, at, message)
        }
        (State::Provisional, _) if route.items > 0 => {
            let message = format!(
                "the routing of `{subject}` is not pinned: the board shows what the router finds now, and an edit may \
                 change all of it"
            );
            Diagnostic::info(PIN_MISSING, at, message)
        }
        _ => return None,
    };
    let found = found.with_hint("route it and pin the result with `zap solve route`");
    Some(match route.state {
        State::Open => found.with_hint("`zap drc` checks the board as the router would make it now"),
        _ => found,
    })
}
