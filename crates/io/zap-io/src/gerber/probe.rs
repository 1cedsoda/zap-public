//! Where needles can touch the nets of a board: the coverage of each net, and the places that a test fixture takes.
//!
//! The places are those of the IPC-D-356A netlist ([`super::ipc356`]), so both name the same net, position and size. On a
//! board with parts not all of them can be used:
//!
//! - a test point, and a pad whose part is not on the board when the test runs, from its side
//! - the joint of a part with a hole, from the side the part is not on
//! - a via without solder mask, from both sides
//! - the pad of a part that stands on it, only where the stage names the pin (`probes`): a needle meets solder there that
//!   has no defined shape
//!
//! Nothing under the courtyard of another part counts. A fixture takes one place for each net, nets with the fewest places
//! first, and none closer to another than the pitch of its needles.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
use zap_geom::layers::Side;
use zap_geom::poly::Shape;
use zap_model::Path;

use super::fmt::{csv, mm};
use super::ipc356::{Record, records};
use super::model::{FabData, PlacedPart};

/// What a test stage finds on the board and asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestStage {
    /// The parts that are on the board when it runs.
    pub standing: BTreeSet<Path>,
    /// The pins (`j1.pin[0]`) that needles may touch although their part stands on them.
    pub named: BTreeSet<String>,
    /// The only side with needles.
    pub side: Option<Side>,
    /// The least width of what a needle has to hit.
    pub min_pad: Nm,
    /// The least distance between two needles, from middle to middle.
    pub pitch: Nm,
}

/// What a needle touches, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    TestPoint,
    /// The joint of a pin in a hole.
    Joint,
    /// A pad without a part.
    Pad,
    Via,
    /// A pad under the terminal of a part, which the stage names.
    Terminal,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::TestPoint => "test point",
            Kind::Joint => "joint",
            Kind::Pad => "pad",
            Kind::Via => "via",
            Kind::Terminal => "terminal",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub kind: Kind,
    pub side: Side,
    /// The reference and the pad as the IPC-D-356A netlist has them; `VIA` and none for a via.
    pub reference: String,
    pub pad: String,
    pub at: Point2,
    pub size: (Nm, Nm),
    /// The hole in it.
    pub hole: Option<Nm>,
}

impl Place {
    fn width(&self) -> Nm {
        self.size.0.min(self.size.1)
    }
}

/// A net and where it can be touched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetCoverage {
    pub net: String,
    /// How many pads of parts are on it.
    pub pads: usize,
    /// The best first.
    pub places: Vec<Place>,
    /// The place that the fixture takes, by position in `places`.
    pub probe: Option<usize>,
    /// Why it takes none, and what helps.
    pub why: Option<&'static str>,
}

impl NetCoverage {
    pub fn probe(&self) -> Option<&Place> {
        self.places.get(self.probe?)
    }

    pub fn is_open_from(&self, side: Side) -> bool {
        self.places.iter().any(|p| p.side == side)
    }
}

const NO_PLACE: &str = "no copper is open to a needle: add a `TestPoint`, or name a pin in `probes`";
const TOO_SMALL: &str = "every place is smaller than `min_pad`";
const TOO_CLOSE: &str = "every place is closer than `pitch` to the needle of another net";

/// The nets with at least two pads, or with a test point, by name.
pub fn coverage(data: &FabData, stage: &TestStage) -> Vec<NetCoverage> {
    let parts: BTreeMap<&str, &PlacedPart> = data.parts.iter().map(|p| (&*p.reference, p)).collect();
    let mut nets: BTreeMap<String, NetCoverage> = BTreeMap::new();
    let stands = |path: &str| Path::parse(path).is_some_and(|p| stage.standing.contains(&p));
    let bodies: Vec<(&str, Side, Shape)> = data
        .parts
        .iter()
        .filter(|b| stands(&b.path))
        .filter_map(|b| {
            let room = Shape::from_contours(std::slice::from_ref(&b.courtyard)).ok()?;
            Some((&*b.path, b.side, room))
        })
        .collect();
    for record in records(data).into_iter().filter(|r| r.net != "N/C") {
        let net = nets.entry(record.net.clone()).or_insert_with(|| NetCoverage {
            net: record.net.clone(),
            pads: 0,
            places: Vec::new(),
            probe: None,
            why: None,
        });
        net.pads += usize::from(!record.midpoint);
        let part = parts.get(&*record.reference).copied();
        for side in [Side::Top, Side::Bottom] {
            if stage.side.is_some_and(|only| only != side) || !record.is_open_from(side, data.copper_count) {
                continue;
            }
            let Some(kind) = kind(&record, part, &data.test_points, side, stage) else {
                continue;
            };
            let own = part.map(|p| &*p.path);
            let mut others = bodies
                .iter()
                .filter(|(path, on, _)| *on == side && Some(*path) != own);
            let is_under = others.any(|(.., room)| room.contains(record.at));
            if !is_under {
                net.places.push(Place {
                    kind,
                    side,
                    reference: record.reference.clone(),
                    pad: record.pad.clone(),
                    at: record.at,
                    size: record.size,
                    hole: record.hole.map(|(d, _)| d),
                });
            }
        }
    }
    let mut out: Vec<NetCoverage> = nets.into_values().collect();
    out.retain(|n| n.pads > 1 || n.places.iter().any(|p| p.kind == Kind::TestPoint));
    for net in &mut out {
        net.places.sort_by_key(|p| {
            let size = std::cmp::Reverse(p.width());
            (
                p.kind,
                size,
                p.reference.clone(),
                p.pad.clone(),
                p.at.x,
                p.at.y,
                p.side,
            )
        });
    }
    choose(&mut out, stage);
    out
}

/// What a needle from `side` meets at a place that is open there; `None` where it must not touch it.
fn kind(
    record: &Record,
    part: Option<&PlacedPart>,
    test_points: &BTreeSet<String>,
    side: Side,
    stage: &TestStage,
) -> Option<Kind> {
    if record.midpoint {
        return Some(Kind::Via);
    }
    if test_points.contains(&record.reference) {
        return Some(Kind::TestPoint);
    }
    let Some(part) = part else {
        // A part that is not fitted left its pads.
        return Some(Kind::Pad);
    };
    if !Path::parse(&part.path).is_some_and(|p| stage.standing.contains(&p)) {
        return Some(Kind::Pad);
    }
    if record.kind == 317 && side != part.side {
        return Some(Kind::Joint);
    }
    let pin = format!("{}.{}", part.path, record.pin.as_deref()?);
    stage.named.contains(&pin).then_some(Kind::Terminal)
}

/// Takes a place for each net.
fn choose(nets: &mut [NetCoverage], stage: &TestStage) {
    let mut order: Vec<usize> = (0..nets.len()).collect();
    let fits = |p: &Place| p.width() >= stage.min_pad;
    order.sort_by_key(|i| nets[*i].places.iter().filter(|p| fits(p)).count());
    let mut taken: Vec<(Side, Point2)> = Vec::new();
    let pitch = i128::from(stage.pitch.0).pow(2);
    let is_free = |taken: &[(Side, Point2)], p: &Place| {
        taken.iter().all(|(side, at)| {
            let (dx, dy) = (i128::from(at.x.0 - p.at.x.0), i128::from(at.y.0 - p.at.y.0));
            *side != p.side || dx * dx + dy * dy >= pitch
        })
    };
    for i in order {
        let net = &mut nets[i];
        let found = net.places.iter().position(|p| fits(p) && is_free(&taken, p));
        net.probe = found;
        net.why = match found {
            Some(at) => {
                taken.push((net.places[at].side, net.places[at].at));
                None
            }
            None if net.places.is_empty() => Some(NO_PLACE),
            None if !net.places.iter().any(fits) => Some(TOO_SMALL),
            None => Some(TOO_CLOSE),
        };
    }
}

/// The report: a line for each net with how it can be touched from both sides, the needle of the fixture, and why there is
/// none.
pub fn write_coverage(nets: &[NetCoverage]) -> String {
    let mut out = "net,pads,top,bottom,probe,without a probe\n".to_owned();
    for net in nets {
        let from = |side: Side| {
            let best = net.places.iter().find(|p| p.side == side);
            best.map_or("", |p| p.kind.name())
        };
        let probe = net.probe().map_or_else(String::new, named);
        let row = [
            csv(&net.net),
            net.pads.to_string(),
            from(Side::Top).to_owned(),
            from(Side::Bottom).to_owned(),
            csv(&probe),
            csv(net.why.unwrap_or_default()),
        ];
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}

/// The needles of the fixture: millimetres from the origin of the Gerbers, y up, both sides seen from the top.
pub fn write_fixture(nets: &[NetCoverage]) -> String {
    let mut out = "net,side,x_mm,y_mm,width_mm,height_mm,hole_mm,kind,reference,pad\n".to_owned();
    for net in nets {
        let Some(p) = net.probe() else { continue };
        let row = [
            csv(&net.net),
            if p.side == Side::Top { "top" } else { "bottom" }.to_owned(),
            mm(p.at.x),
            mm(p.at.y),
            mm(p.size.0),
            mm(p.size.1),
            p.hole.map_or_else(String::new, mm),
            p.kind.name().to_owned(),
            csv(&p.reference),
            csv(&p.pad),
        ];
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}

fn named(p: &Place) -> String {
    let side = if p.side == Side::Top { "top" } else { "bottom" };
    match p.pad.is_empty() {
        true => format!("{} {side}", p.reference),
        false => format!("{}.{} {side}", p.reference, p.pad),
    }
}
