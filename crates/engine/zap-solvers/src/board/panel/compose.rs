//! A panel from boards that were each laid out as they are alone: nothing is routed or poured again, everything is moved.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::Point2;
use zap_geom::board::copper::{CopperGeometry, CopperItem, LaidBy, Via};
use zap_geom::board::distances::Distances;
use zap_geom::board::joins::Terminal;
use zap_geom::board::{Board, Legend, Marking, Placements};
use zap_geom::poly::Shape;
use zap_geom::sketch::Frame;
use zap_model::{BoardLayout, Design, Path, Placed};

use crate::board::setup::BoardSetup;
use crate::board::view::{outline_of, scores_of};

/// One board of the panel with the design and the statements it was laid out from.
#[derive(Clone, Copy, Debug)]
pub struct Laid<'a> {
    /// The instance on the panel.
    pub at: &'a Path,
    pub design: &'a Design,
    pub layout: &'a BoardLayout,
    pub board: &'a Board,
}

/// The panel `design` with its `boards`. What the panel states itself (rails, marks, holes) is in `placed` and `layout`; it
/// has no copper of its own.
pub fn compose(
    design: &Design,
    placed: &BTreeMap<Path, Placed>,
    layout: &BoardLayout,
    setup: &BoardSetup,
    boards: &[Laid<'_>],
) -> Board {
    let mut placements = Placements::from_placed(placed);
    for of in boards {
        for (path, placement) in of.board.placements.iter() {
            if !path.is_root() {
                placements.place(of.at.join(path), *placement);
            }
        }
    }
    let mut out = Board::new(
        outline_of(design, layout, &placements, &setup.footprints),
        setup.stackup.clone(),
    );
    out.regions = setup.regions.clone();
    out.placements = placements;
    out.scores = scores_of(layout);
    for of in boards {
        // A board without a place lies at the origin, as every module does.
        let frame = out.placements.frame(of.at).unwrap_or(Frame::IDENTITY);
        let moved = Moved::new(design, layout, *of, frame);
        let first = out.copper.len();
        out.copper.extend(of.board.copper.iter().map(|c| moved.copper(c)));
        out.vias.extend(of.board.vias.iter().map(|v| moved.via(v)));
        let untuned = of.board.untuned.iter();
        out.untuned
            .extend(untuned.map(|(i, course)| (first + i, moved.points(course))));
        out.markings
            .extend(of.board.markings.iter().map(|m| moved.marking(m)));
        out.legends
            .extend(of.board.legends.iter().map(|l| moved.legend(l)));
        let gaps = of.board.silk_gaps.iter();
        out.silk_gaps.extend(
            gaps.map(|(part, gaps)| (of.at.join(part), gaps.iter().map(|g| moved.shape(g)).collect())),
        );
    }
    out.distances = Distances::of(layout, design, &out, &setup.footprints).map(Arc::new);
    out
}

/// How the parts of one board are called and where they are on the panel.
struct Moved<'a> {
    at: &'a Path,
    frame: Frame,
    /// The nets of the panel by those of the board.
    nets: BTreeMap<&'a str, String>,
    /// The statements of the panel by those of the board.
    tracks: Vec<usize>,
    routes: Vec<Option<usize>>,
    zones: Vec<usize>,
    artwork: Vec<usize>,
    generated: Vec<usize>,
}

impl<'a> Moved<'a> {
    fn new(design: &Design, layout: &BoardLayout, of: Laid<'a>, frame: Frame) -> Moved<'a> {
        let (panel, own) = (design.netlist(), of.design.netlist());
        let copper = of.board.copper.iter().map(|c| &c.net);
        let named = copper.chain(of.board.vias.iter().map(|v| &v.net)).flatten();
        let mut nets = BTreeMap::new();
        for name in named {
            nets.entry(name.as_str()).or_insert_with(|| {
                // By a pin of it: the panel may call the net by something else.
                let there = own.net(name).and_then(|net| {
                    let mut members = net.pins.iter().chain(&net.members);
                    members.find_map(|m| panel.net_of(&of.at.join(m)))
                });
                there.map_or_else(|| format!("{}.{name}", of.at), |net| net.name.clone())
            });
        }
        // A `route(all)` names no net: those of two copies of a board say the same.
        let routes = of.layout.autoroutes.iter().map(|own| {
            let net = own.net.as_ref().map(|n| of.at.join(n));
            let mut there = layout.autoroutes.iter();
            there.position(|r| r.span == own.span && r.net == net)
        });
        let routes = routes.collect();
        // Lowering goes through the instances in one order, so the statements of a board are in the order they have alone.
        let inside = |instance: &Path| instance.starts_with(of.at);
        Moved {
            at: of.at,
            frame,
            nets,
            tracks: here(layout.tracks.iter().map(|t| inside(&t.instance))),
            routes,
            zones: here(layout.zones.iter().map(|z| inside(&z.instance))),
            artwork: here(layout.artwork.iter().map(|a| inside(&a.instance))),
            generated: here(layout.generated.iter().map(|g| inside(&g.instance))),
        }
    }

    fn point(&self, p: Point2) -> Point2 {
        self.frame.apply_point(p).unwrap_or(p)
    }

    fn points(&self, of: &[Point2]) -> Vec<Point2> {
        of.iter().map(|p| self.point(*p)).collect()
    }

    fn shape(&self, of: &Shape) -> Shape {
        let rings: Vec<Vec<Point2>> = of.rings().map(|r| self.points(r.points())).collect();
        Shape::from_contours(&rings).unwrap_or_else(|_| Shape::empty())
    }

    fn net(&self, of: &str) -> String {
        let there = self.nets.get(of).cloned();
        there.unwrap_or_else(|| format!("{}.{of}", self.at))
    }

    fn by(&self, of: &LaidBy) -> LaidBy {
        let map = |all: &[usize], i: usize| all.get(i).copied();
        let end = |t: &Terminal| Terminal {
            pin: self.at.join(&t.pin),
            pad: t.pad.clone(),
        };
        let route = |r: &Option<usize>| r.and_then(|r| self.routes.get(r).copied().flatten());
        match of {
            LaidBy::Hand => LaidBy::Hand,
            LaidBy::Track { path, index, span } => {
                map(&self.tracks, *index).map_or(LaidBy::Hand, |index| LaidBy::Track {
                    path: self.at.join(path),
                    index,
                    span: *span,
                })
            }
            LaidBy::Zone(i) => map(&self.zones, *i).map_or(LaidBy::Hand, LaidBy::Zone),
            LaidBy::Artwork(i) => map(&self.artwork, *i).map_or(LaidBy::Hand, LaidBy::Artwork),
            LaidBy::Generated(i) => map(&self.generated, *i).map_or(LaidBy::Hand, LaidBy::Generated),
            LaidBy::Router { net, route: r, ends } => LaidBy::Router {
                net: self.net(net),
                route: route(r),
                ends: (end(&ends.0), end(&ends.1)),
            },
            LaidBy::FanOut { net, route: r, pin } => LaidBy::FanOut {
                net: self.net(net),
                route: route(r),
                pin: end(pin),
            },
        }
    }

    fn copper(&self, of: &CopperItem) -> CopperItem {
        CopperItem {
            layer: of.layer,
            net: of.net.as_deref().map(|n| self.net(n)),
            geometry: match &of.geometry {
                CopperGeometry::Track { points, width } => CopperGeometry::Track {
                    points: self.points(points),
                    width: *width,
                },
                CopperGeometry::Area(shape) => CopperGeometry::Area(self.shape(shape)),
            },
            by: self.by(&of.by),
        }
    }

    fn via(&self, of: &Via) -> Via {
        Via {
            at: self.point(of.at),
            net: of.net.as_deref().map(|n| self.net(n)),
            by: self.by(&of.by),
            ..of.clone()
        }
    }

    fn marking(&self, of: &Marking) -> Marking {
        Marking {
            instance: self.at.join(&of.instance),
            index: self.artwork.get(of.index).copied().unwrap_or(of.index),
            shape: self.shape(&of.shape),
            ..of.clone()
        }
    }

    fn legend(&self, of: &Legend) -> Legend {
        let is_quarter = self.frame.rotation.0.rem_euclid(180_000_000) == 90_000_000;
        Legend {
            part: self.at.join(&of.part),
            center: self.point(of.center),
            vertical: of.vertical != is_quarter,
            strokes: of.strokes.iter().map(|s| self.points(s)).collect(),
            ..of.clone()
        }
    }
}

/// The positions of the statements that are on the board.
fn here(is_here: impl Iterator<Item = bool>) -> Vec<usize> {
    let all = is_here.enumerate();
    all.filter(|(_, here)| *here).map(|(i, _)| i).collect()
}
