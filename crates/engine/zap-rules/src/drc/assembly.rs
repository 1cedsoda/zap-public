//! What an assembler asks of a board: whether its machines take the parts, and whether what is printed, placed and
//! soldered holds ([`AssemblyMeasure`]).

use std::collections::BTreeMap;

use zap_base::num::math::sqrt;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2};
use zap_geom::board::apart::Prepared;
use zap_geom::board::measure::{AssemblyMeasure, Item, Owner, PackageClass, Spot};
use zap_geom::board::zones::TOLERANCE;
use zap_geom::board::{Board, Footprints, names_part, resolve};
use zap_geom::footprint::{Footprint, Pad, PadKind, PadShape};
use zap_geom::poly::{Join, Rect, Shape, stroke_track};
use zap_geom::stack::Fill;
use zap_model::{BreakLineSpec, Design, Path};

use super::elements::{Copper, Elements, place};
use super::index::{Grid, grow, touch};
use super::measure::{CELL, dot, gap, item, nearest_on, same_net, spot, union_box};
use super::stack::SMALL_PAD;

/// How far around a land copper is looked for: that it leaves the land there is what counts, not how it goes on.
const RIM: Nm = Nm(20_000);
/// Lands count as one row where they are out of line by less.
const IN_LINE: i64 = 10_000;
/// A body this close to the edge is a connector that stands flush with it; a land there breaks `drc.edge_clearance`.
const FLUSH: Nm = Nm(100_000);

/// An opening of the stencil over a land.
struct Aperture {
    number: String,
    bbox: Rect,
    /// The area by the length of the edge: the paste stays in a stencil that is too thick for it.
    release: f64,
}

/// A part that is put on the board, as an assembler sees it.
pub(super) struct Part {
    path: Path,
    bottom: bool,
    class: Option<PackageClass>,
    /// The length of the body of a part with two lands and nothing else.
    chip: Option<Nm>,
    leads: Option<Nm>,
    balls: Option<Nm>,
    /// Body and lands.
    bbox: Rect,
    edges: Prepared,
    apertures: Vec<Aperture>,
    /// A mark for the machine and no part.
    fiducial: Option<Point2>,
}

/// The boxes around body and lands of the parts on `board`, for whoever has to keep clear of them as the rules measure it.
pub fn part_boxes(design: &Design, board: &Board, footprints: &Footprints) -> Vec<Rect> {
    parts(design, board, footprints)
        .into_iter()
        .map(|p| p.bbox)
        .collect()
}
/// The fitted parts of the board and its fiducials, in path order.
pub(super) fn parts(design: &Design, board: &Board, footprints: &Footprints) -> Vec<Part> {
    let paths = design.instances().keys();
    let mut out = Vec::new();
    for path in paths.filter(|p| design.is_on_board(p) && design.is_fitted(p)) {
        let Some(world) = board.placements.world(path) else {
            continue;
        };
        let resolved = resolve(design, path, footprints);
        let footprint = &resolved.footprint;
        let fiducial = footprint.is_fiducial();
        if resolved.placeholder || resolved.is_made_with_board(names_part(design, path)) && !fiducial {
            continue;
        }
        let placed = |points: &[Point2]| place(&world.frame, points);
        let body = body_of(footprint);
        let lands = footprint.pads.iter().filter_map(|p| placed(&p.copper()));
        let pieces: Vec<Shape> = lands.chain(body.and_then(|b| placed(&corners(&b)))).collect();
        let outline = Shape::union_all(&pieces);
        let Some(bbox) = outline.bbox() else { continue };
        let apertures = footprint.pads.iter().filter_map(|pad| {
            let paste = pad.paste.filter(|_| pad.drill().is_none())?;
            let points = pad.outline(paste);
            Some(Aperture {
                number: pad.number.clone(),
                bbox: placed(&points)?.bbox()?,
                release: release(&points)?,
            })
        });
        let chip = chip_length(footprint, body.as_ref());
        let (leads, balls) = pitches(&footprint.pads);
        out.push(Part {
            path: path.clone(),
            bottom: world.side.is_bottom(),
            class: match chip {
                Some(length) => chip_class(length),
                None => named_class(&footprint.name),
            },
            chip,
            leads,
            balls,
            bbox,
            edges: Prepared::new(&outline),
            apertures: apertures.collect(),
            fiducial: footprint
                .pads
                .first()
                .filter(|_| fiducial)
                .and_then(|p| world.frame.apply_point(p.center)),
        });
    }
    out
}

fn corners(r: &Rect) -> [Point2; 4] {
    [
        r.min,
        Point2::new(r.max.x, r.min.y),
        r.max,
        Point2::new(r.min.x, r.max.y),
    ]
}

fn around(points: impl Iterator<Item = Point2>) -> Option<Rect> {
    points.map(dot).reduce(|a, b| union_box(&a, &b))
}

/// The box of the body in the frame of the footprint; from the assembly drawing where there is no body.
fn body_of(footprint: &Footprint) -> Option<Rect> {
    let body = footprint.body_bounds().map(|b| Rect {
        min: b.min,
        max: b.max,
    });
    body.or_else(|| around(footprint.fab.iter().flat_map(|l| l.points.iter().copied())))
}

fn size(r: &Rect) -> (Nm, Nm) {
    (Nm(r.max.x.0 - r.min.x.0), Nm(r.max.y.0 - r.min.y.0))
}

fn area(r: &Rect) -> i128 {
    let (w, h) = size(r);
    i128::from(w.0) * i128::from(h.0)
}
fn chip_length(footprint: &Footprint, body: Option<&Rect>) -> Option<Nm> {
    let [a, b] = footprint.pads.as_slice() else {
        return None;
    };
    if a.kind != PadKind::Smd || b.kind != PadKind::Smd {
        return None;
    }
    let (w, h) = size(body?);
    let along_x = (a.center.x.0 - b.center.x.0).abs() >= (a.center.y.0 - b.center.y.0).abs();
    Some(if along_x { w } else { h })
}

/// The chip whose nominal length is nearest; nothing for a part much longer than the 3.2 mm of a 1206.
fn chip_class(length: Nm) -> Option<PackageClass> {
    let up_to = [
        (800_000, PackageClass::Chip0201),
        (1_300_000, PackageClass::Chip0402),
        (1_800_000, PackageClass::Chip0603),
        (2_600_000, PackageClass::Chip0805),
        (3_500_000, PackageClass::Chip1206),
    ];
    up_to.iter().find(|(most, _)| length.0 <= *most).map(|(_, c)| *c)
}

/// The family that the name of a footprint has as one of its words (`TSSOP-16_..`, `LQFP-48_..`), with up to three
/// letters before it for its kind. Other packages, connectors above all, are in no family.
fn named_class(name: &str) -> Option<PackageClass> {
    const FAMILIES: [(&str, PackageClass); 10] = [
        ("BGA", PackageClass::Bga),
        ("CSP", PackageClass::Bga),
        ("QFN", PackageClass::Qfn),
        ("DFN", PackageClass::Qfn),
        ("SON", PackageClass::Qfn),
        ("LGA", PackageClass::Qfn),
        ("QFP", PackageClass::Qfp),
        ("SOT", PackageClass::Sot),
        ("SOIC", PackageClass::Sop),
        ("SOP", PackageClass::Sop),
    ];
    let words = name.split(|c: char| !c.is_ascii_alphabetic());
    let mut words = words.map(str::to_ascii_uppercase);
    words.find_map(|word| {
        let of = |(family, _): &&(&str, PackageClass)| {
            word.strip_suffix(family).is_some_and(|kind| kind.len() <= 3)
        };
        FAMILIES.iter().find(of).map(|(_, class)| *class)
    })
}

/// The least distances from centre to centre between leads of one row, and between balls.
fn pitches(pads: &[Pad]) -> (Option<Nm>, Option<Nm>) {
    let smd: Vec<&Pad> = pads.iter().filter(|p| p.kind == PadKind::Smd).collect();
    if smd.len() < 3 {
        return (None, None);
    }
    let is_ball = |p: &&&Pad| p.shape == PadShape::Oval && p.size.0 == p.size.1 && p.polygon.is_none();
    let balls: Vec<&Pad> = smd.iter().filter(is_ball).copied().collect();
    let spread = |axis: fn(&Pad) -> i64| balls.iter().any(|p| axis(p) != axis(balls[0]));
    let is_array = balls.len() >= 4
        && 2 * balls.len() >= smd.len()
        && spread(|p| p.center.x.0)
        && spread(|p| p.center.y.0);
    if is_array {
        return (None, least(&balls, |dx, dy, _| Some(sqrt(dx * dx + dy * dy))));
    }
    let in_line = IN_LINE as f64;
    let along = |dx: f64, dy: f64, alike: bool| match (dx <= in_line, dy <= in_line) {
        (true, false) if alike => Some(dy),
        (false, true) if alike => Some(dx),
        _ => None,
    };
    (least(&smd, along), None)
}

/// The least of what `distance` makes of two pads: how far apart they are along x and y, and whether they are as large.
fn least(pads: &[&Pad], distance: impl Fn(f64, f64, bool) -> Option<f64>) -> Option<Nm> {
    let sizes: Vec<(i64, i64)> = pads
        .iter()
        .map(|p| {
            let b = p.bounds();
            (b.max.x.0 - b.min.x.0, b.max.y.0 - b.min.y.0)
        })
        .collect();
    let mut out: Option<f64> = None;
    for (i, a) in pads.iter().enumerate() {
        for (j, b) in pads.iter().enumerate().skip(i + 1) {
            if a.number == b.number {
                continue;
            }
            let (dx, dy) = (a.center.x.0 - b.center.x.0, a.center.y.0 - b.center.y.0);
            let alike =
                (sizes[i].0 - sizes[j].0).abs() <= IN_LINE && (sizes[i].1 - sizes[j].1).abs() <= IN_LINE;
            if let Some(d) = distance(dx.abs() as f64, dy.abs() as f64, alike) {
                out = Some(out.map_or(d, |o| o.min(d)));
            }
        }
    }
    out.and_then(round_f64_to_i64).map(Nm)
}

/// The area of an opening by the length of its edge, in nanometres.
fn release(points: &[Point2]) -> Option<f64> {
    let next = points.iter().cycle().skip(1);
    let (mut double_area, mut edge) = (0i128, 0f64);
    for (a, b) in points.iter().zip(next) {
        double_area += i128::from(a.x.0) * i128::from(b.y.0) - i128::from(b.x.0) * i128::from(a.y.0);
        let (dx, dy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
        edge += sqrt(dx * dx + dy * dy);
    }
    (edge > 0.0).then(|| double_area.unsigned_abs() as f64 / 2.0 / edge)
}

impl Part {
    fn owner(&self) -> Owner {
        Owner::Part {
            part: self.path.clone(),
        }
    }

    fn item(&self) -> Item {
        Item {
            owner: self.owner(),
            net: None,
            source: None,
        }
    }

    fn land(&self, number: &str) -> Item {
        Item {
            owner: Owner::Pad {
                part: self.path.clone(),
                number: number.to_owned(),
            },
            net: None,
            source: None,
        }
    }

    fn told(&self, size: Nm, limit: Nm) -> Spot {
        spot(vec![self.item()], Some(self.bbox), None, size, limit)
    }
}

pub(super) fn spots(
    asked: AssemblyMeasure,
    all: &[Part],
    e: &Elements,
    board: &Board,
    breaks: &[BreakLineSpec],
) -> Vec<Spot> {
    let parts = || all.iter().filter(|p| p.fiducial.is_none());
    match asked {
        AssemblyMeasure::FinePitch { leads, balls } => {
            let fine = |p: &Part| {
                let is_fine = |pitch: Option<Nm>, limit: Nm| Some((pitch.filter(|p| *p < limit)?, limit));
                let (pitch, limit) = is_fine(p.balls, balls).or_else(|| is_fine(p.leads, leads))?;
                Some(p.told(pitch, limit))
            };
            parts().filter_map(fine).collect()
        }
        AssemblyMeasure::SmallChips { below } => parts()
            .filter_map(|p| Some(p.told(p.chip.filter(|c| *c < below)?, below)))
            .collect(),
        AssemblyMeasure::PartGaps { of, to, below } => {
            let is = |p: &Part, classes: zap_geom::board::measure::PackageClasses| {
                p.class.is_some_and(|c| classes.contains(c))
            };
            let parts: Vec<&Part> = parts().filter(|p| is(p, of) || is(p, to)).collect();
            part_gaps(&parts, below, |a, b| {
                is(a, of) && is(b, to) || is(a, to) && is(b, of)
            })
        }
        AssemblyMeasure::PartsAtEdge { below } => {
            let Some(beyond) = beyond(board, all, e, breaks) else {
                return Vec::new();
            };
            // What reaches over the edge or ends at it does so on purpose, as a socket has to.
            parts()
                .filter(|p| !p.edges.apart(&beyond, below) && p.edges.apart(&beyond, FLUSH))
                .map(|p| p.told(gap(&p.edges, &beyond, below), below))
                .collect()
        }
        AssemblyMeasure::CopperAtEdge { below } => {
            let Some(beyond) = beyond(board, all, e, breaks) else {
                return Vec::new();
            };
            let near = e.copper.iter().filter(|c| !c.edges().apart(&beyond, below));
            near.map(|c| {
                let items = vec![item(board, &c.owner, c.net.as_ref())];
                let layer = c.layers.first().copied();
                spot(items, Some(c.bbox), layer, gap(c.edges(), &beyond, below), below)
            })
            .collect()
        }
        AssemblyMeasure::PartsOn { bottom } => {
            let on = || parts().filter(|p| p.bottom == bottom);
            let at = on().map(|p| p.bbox).reduce(|a, b| union_box(&a, &b));
            let items: Vec<Item> = on().map(Part::item).collect();
            let whole = at.map(|at| spot(items, Some(at), None, Nm::ZERO, Nm::ZERO));
            whole.into_iter().collect()
        }
        AssemblyMeasure::Fiducials { bottom } => {
            let marks = all.iter().filter(|p| p.bottom == bottom);
            marks
                .filter_map(|p| {
                    let size = to_edge(board, p.fiducial?);
                    Some(p.told(size, Nm::ZERO))
                })
                .collect()
        }
        AssemblyMeasure::ThinApertures { stencil, ratio } => parts()
            .filter_map(|p| thin_apertures(p, stencil, ratio))
            .collect(),
        AssemblyMeasure::UnlikeLands { up_to, solid } => {
            let joined = Joined::of(e);
            let small = parts().filter(|p| p.chip.is_some_and(|c| c <= up_to));
            small.filter_map(|p| joined.unlike(board, p, solid)).collect()
        }
        AssemblyMeasure::SolidHoles { plane, solid } => {
            let joined = Joined::of(e);
            parts()
                .filter_map(|p| joined.solid_holes(board, p, plane, solid))
                .collect()
        }
        AssemblyMeasure::OpenVias { drill } => open_vias(e, board, all, drill),
    }
}

fn part_gaps(parts: &[&Part], below: Nm, wanted: impl Fn(&Part, &Part) -> bool) -> Vec<Spot> {
    let boxes: Vec<Rect> = parts.iter().map(|p| p.bbox).collect();
    let grid = Grid::new(&boxes, below, CELL);
    let mut out = Vec::new();
    for (i, j) in grid.pairs(&boxes, below) {
        let (a, b) = (parts[i], parts[j]);
        if a.bottom != b.bottom || !wanted(a, b) || a.edges.apart(&b.edges, below) {
            continue;
        }
        // The larger one first: what is said about the small parts around it is said in one place.
        let (a, b) = if area(&a.bbox) >= area(&b.bbox) {
            (a, b)
        } else {
            (b, a)
        };
        let at = union_box(&a.bbox, &b.bbox);
        let size = gap(&a.edges, &b.edges, below);
        out.push(spot(vec![a.item(), b.item()], Some(at), None, size, below));
    }
    out
}

/// What lies beyond the outer edge, as far as there is anything on the board. Cutouts are no edge a machine holds or a
/// panel is broken at. A panel has its break lines instead: its own edge is a rail or stays where it is.
fn beyond(board: &Board, parts: &[Part], e: &Elements, breaks: &[BreakLineSpec]) -> Option<Prepared> {
    if !breaks.is_empty() {
        let lines = breaks
            .iter()
            .filter_map(|b| stroke_track(&[b.from, b.to], Nm(2_000), TOLERANCE).ok());
        let lines: Vec<Shape> = lines.collect();
        return Some(Prepared::new(&Shape::union_all(&lines)));
    }
    let area = Shape::polygon(&board.outline.outer).ok()?;
    let boxes = parts
        .iter()
        .map(|p| p.bbox)
        .chain(e.copper.iter().map(|c| c.bbox));
    let all = boxes.chain(area.bbox()).reduce(|a, b| union_box(&a, &b))?;
    let far = grow(&all, Nm(1_000_000));
    let far = Shape::rect(far.min, far.max).ok()?;
    Some(Prepared::new(&far.difference(&area)))
}

fn to_edge(board: &Board, at: Point2) -> Nm {
    let ring = &board.outline.outer;
    let next = ring.iter().cycle().skip(1);
    let distance = |(a, b): (&Point2, &Point2)| {
        let near = nearest_on(at, *a, *b);
        let (dx, dy) = ((at.x.0 - near.x.0) as f64, (at.y.0 - near.y.0) as f64);
        sqrt(dx * dx + dy * dy)
    };
    let least = ring.iter().zip(next).map(distance).reduce(f64::min);
    Nm(least.and_then(round_f64_to_i64).unwrap_or(0))
}

fn thin_apertures(part: &Part, stencil: Nm, ratio: u32) -> Option<Spot> {
    if ratio == 0 {
        return None;
    }
    let thickest = |a: &Aperture| a.release * 1000.0 / f64::from(ratio);
    let mut thin: Vec<&Aperture> = part.apertures.iter().collect();
    thin.retain(|a| thickest(a) < stencil.0 as f64);
    thin.sort_by(|a, b| a.release.total_cmp(&b.release));
    let worst = thin.first()?;
    let at = thin.iter().map(|a| a.bbox).reduce(|a, b| union_box(&a, &b));
    let size = Nm(round_f64_to_i64(thickest(worst).floor()).unwrap_or(0));
    Some(Spot {
        count: thin.len(),
        ..spot(vec![part.land(&worst.number)], at, None, size, stencil)
    })
}

/// The copper of a board for the question how a land is joined to it.
struct Joined<'a> {
    e: &'a Elements,
    grid: Grid,
    /// The lands of each part.
    lands: BTreeMap<&'a Path, Vec<&'a Copper>>,
}

impl<'a> Joined<'a> {
    fn of(e: &'a Elements) -> Joined<'a> {
        let boxes: Vec<Rect> = e.copper.iter().map(|c| c.bbox).collect();
        let mut lands: BTreeMap<&Path, Vec<&Copper>> = BTreeMap::new();
        for c in &e.copper {
            if let Owner::Pad { part, .. } = &c.owner {
                lands.entry(part).or_default().push(c);
            }
        }
        Joined {
            e,
            grid: Grid::new(&boxes, RIM, CELL),
            lands,
        }
    }

    /// Around how many thousandths of its edge copper leaves a land on a layer; with `plane` only copper of an area at
    /// least as large as that square counts.
    fn share(&self, land: &Copper, layer: usize, plane: Option<Nm>) -> u32 {
        let Ok(grown) = land.shape.offset(RIM, Join::Round, TOLERANCE) else {
            return 0;
        };
        let rim = grown.difference(&land.shape);
        let around = grow(&land.bbox, RIM);
        let is_wanted = |c: &&Copper| {
            let is_area = matches!(c.owner, Owner::Copper { track: false, .. });
            !matches!(c.owner, Owner::Pad { .. })
                && c.layers.contains(&layer)
                && same_net(c.net.as_ref(), land.net.as_ref())
                && touch(&around, &c.bbox)
                && (is_area || plane.is_none())
        };
        let near = self.grid.near(&around).into_iter().map(|i| &self.e.copper[i]);
        let least = plane.map_or(0, |p| i128::from(p.0) * i128::from(p.0));
        let window = grown.bbox().unwrap_or(around);
        let mut leaving = Vec::new();
        for c in near.filter(is_wanted) {
            for piece in c.shape.polygons() {
                if least == 0 || piece.double_area().abs() / 2 >= least {
                    let piece = Shape::from_polygon(piece.clone()).near(&window);
                    leaving.push(piece.intersection(&rim));
                }
            }
        }
        let (part, whole) = (Shape::union_all(&leaving).area(), rim.area());
        if whole <= 0 {
            return 0;
        }
        u32::try_from(part * 1000 / whole).unwrap_or(1000)
    }

    fn unlike(&self, board: &Board, part: &Part, solid: u32) -> Option<Spot> {
        let lands = self.lands.get(&part.path)?;
        let [a, b] = lands.as_slice() else { return None };
        let share = |land: &Copper| Some(self.share(land, *land.layers.first()?, None));
        let (of_a, of_b) = (share(a)?, share(b)?);
        let (hot, cold, most, least) = match of_a >= of_b {
            true => (a, b, of_a, of_b),
            false => (b, a, of_b, of_a),
        };
        if most < solid || 2 * least >= solid {
            return None;
        }
        let items = [hot, cold].map(|c| item(board, &c.owner, c.net.as_ref()));
        let layer = hot.layers.first().copied();
        Some(spot(items.to_vec(), Some(part.bbox), layer, Nm::ZERO, Nm::ZERO))
    }

    fn solid_holes(&self, board: &Board, part: &Part, plane: Nm, solid: u32) -> Option<Spot> {
        let through = self.lands.get(&part.path)?.iter().filter(|c| c.layers.len() > 1);
        let hit: Vec<(&Copper, usize)> = through
            .filter_map(|c| {
                let mut layers = c.layers.iter().copied();
                Some((*c, layers.find(|l| self.share(c, *l, Some(plane)) >= solid)?))
            })
            .collect();
        let (_, layer) = hit.first()?;
        let at = hit.iter().map(|(c, _)| c.bbox).reduce(|a, b| union_box(&a, &b));
        let items = hit.iter().map(|(c, _)| item(board, &c.owner, c.net.as_ref()));
        Some(Spot {
            count: hit.len(),
            ..spot(items.collect(), at, Some(*layer), Nm::ZERO, Nm::ZERO)
        })
    }
}

fn open_vias(e: &Elements, board: &Board, parts: &[Part], drill: Nm) -> Vec<Spot> {
    let boxes: Vec<Rect> = e.copper.iter().map(|c| c.bbox).collect();
    let grid = Grid::new(&boxes, Nm(1), CELL);
    let mut out = Vec::new();
    for hole in &e.holes {
        let Owner::Via { index } = hole.owner else {
            continue;
        };
        let Some(via) = board.vias.get(index).filter(|v| v.make.fill == Fill::None) else {
            continue;
        };
        for i in grid.near(&hole.bbox) {
            let land = &e.copper[i];
            let (Owner::Pad { part, number }, [layer]) = (&land.owner, land.layers.as_slice()) else {
                continue;
            };
            let is_pasted = parts.binary_search_by(|p| p.path.cmp(part)).is_ok_and(|p| {
                let printed = &parts[p].apertures;
                printed.iter().any(|a| a.number == *number)
            });
            if !is_pasted || !(via.from..=via.to).contains(layer) || !touch(&hole.bbox, &land.bbox) {
                continue;
            }
            let (w, h) = size(&land.bbox);
            let is_inside = land.shape.contains(via.at);
            let takes_solder = match w.min(h) <= SMALL_PAD {
                true => !is_inside && land.shape.overlaps(&hole.shape),
                false => is_inside && via.drill > drill,
            };
            if takes_solder {
                let items = vec![
                    item(board, &land.owner, land.net.as_ref()),
                    item(board, &hole.owner, hole.net.as_ref()),
                ];
                out.push(spot(items, Some(hole.bbox), Some(*layer), via.drill, drill));
            }
        }
    }
    out
}
