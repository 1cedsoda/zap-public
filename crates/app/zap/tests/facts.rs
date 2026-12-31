// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What the facts of a design say to the solvers and the views. Of the sensor node every pose, statement of the layout,
//! line of the drawing, wish, purpose and color is a line in `recorded/facts.sensor_node.txt`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use zap_base::diag::Span;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::facts::{Lowered, lower};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::{check, query};
use zap_model::{AffinityEnd, AffinityKind, NodePos, Path, Placed};
use zap_test::{CASE_PATH, Recorded, discover};

fn lowered(file: &str, case: &str) -> Lowered {
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let files = discover(&corpus).0;
    let file = files.into_iter().find(|f| f.stem() == file).expect("the file");
    let case = file.cases.into_iter().find(|c| c.name == case).expect("the case");
    let mut builder = MemoryWorld::builder();
    for (path, text) in case.all_files() {
        builder = builder.file(path.to_owned(), text.to_owned());
    }
    let world = ProjectWorld::new(builder.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new(CASE_PATH).unwrap())
        .unwrap();
    let checked = check(&world, root, &ProjectLinks::default());
    let w = query::world::World::new(&checked);
    let design = query::design::build(&w).expect("a design");
    lower(&w, &design, &zap_geom::footprint::Options::default(), None)
}

fn poses(placements: &BTreeMap<Path, Placed>) -> Vec<String> {
    let bare = |p: &Placed| Placed {
        span: Span::DETACHED,
        ..*p
    };
    let line = |(path, p): (&Path, &Placed)| format!("{path} {:?}", bare(p));
    placements.iter().map(line).collect()
}

/// The layout without the places and the names of its statements.
fn statements(of: &Lowered) -> Vec<String> {
    let layout = &of.layout;
    let netlist = of.design.netlist();
    let net = |p: &Path| netlist.net_of(p).map(|n| n.name.clone());
    let mut out = Vec::new();
    out.extend(layout.constraints.iter().map(|c| format!("{:?}", c.rule)));
    let pose = |(path, p): (&Path, &zap_model::Pose)| {
        format!("pose {path} {:?} {} {}", p.rotation, p.bottom, p.locked)
    };
    out.extend(layout.poses.iter().map(pose));
    out.extend(layout.outline.iter().map(|(o, _)| format!("{o:?}")));
    for t in &layout.tracks {
        let node = |n: &zap_model::TrackNode| match &n.pos {
            NodePos::Pad { pin, .. } => format!("{pin}"),
            pos => format!("{} {pos:?} {:?} {:?}", n.name, n.width, n.via),
        };
        let nodes: Vec<String> = t.nodes.iter().map(node).collect();
        let spans = t.spans.iter().map(|s| format!("{:?} {:?}", s.mode, s.width));
        let spans: Vec<String> = spans.collect();
        out.push(format!(
            "track {nodes:?} {spans:?} {:?} {:?} {:?}",
            t.width, t.clearance, t.layer
        ));
    }
    for z in &layout.zones {
        let how = (z.clearance, z.connect, z.priority, z.keep_islands);
        out.push(format!(
            "zone {:?} {:?} {:?} {how:?}",
            net(&z.net),
            z.layer,
            z.shape
        ));
    }
    for r in &layout.autoroutes {
        let of = r.net.as_ref().map(net);
        out.push(format!("route {of:?} {:?} {:?}", r.width, r.clearance));
    }
    let bundle = |b: &zap_model::BundleSpec| format!("bundle {} {:?}", b.members.len(), b.spacing);
    out.extend(layout.bundles.iter().map(bundle));
    out.sort();
    out
}

fn drawing(of: &Lowered) -> Vec<String> {
    let s = &of.schematic;
    let mut out = poses(&s.placements);
    let near = s.near.iter();
    out.extend(near.map(|(p, n)| format!("{p} near {} {:?} {}", n.anchor, n.rotation, n.mirror)));
    let wires = s.wires.iter();
    out.extend(wires.map(|w| format!("{} -> {} {:?}", w.from, w.to, w.via)));
    let labels = s.labels.iter();
    out.extend(labels.map(|l| format!("label {} {:?}", l.target, l.style)));
    out.sort();
    out
}

fn wishes(of: &Lowered) -> Vec<String> {
    let wish = |a: &zap_model::Affinity| {
        let mut kind = a.kind.clone();
        // The pins of a net have no order.
        if let AffinityKind::Distance {
            b: AffinityEnd::Pins(pins),
            ..
        } = &mut kind
        {
            pins.sort();
        }
        format!("{kind:?} {:?} {:?}", a.bound, a.prefer)
    };
    of.affinities.iter().map(wish).collect()
}

/// The color of every net but that of a spare pin.
fn colors(of: &Lowered) -> Vec<String> {
    let options = zap_model::schematic::stated_options(&of.schematic, &of.purposes);
    let nets = zap_geom::schematic::DesignNets::new(&of.design);
    let colors = zap_scene::NetColors::of(&nets, &options);
    let spare = |n: &zap_model::Net| n.pins.iter().any(|pin| pin.to_string() == n.name) && n.pins.len() == 1;
    let joining = nets.nets().iter().filter(|n| !spare(n));
    let line = |n: &zap_model::Net| format!("{} {:?}", n.name, colors.get(&n.name));
    joining.map(line).collect()
}

#[test]
fn the_sensor_node_states_what_is_recorded() {
    let of = lowered("sensor_node", "ok");
    let found: Vec<&str> = of.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(found, [""; 0]);
    assert_eq!(of.refused, None);
    let purposes = of.purposes.iter();
    let sections = [
        ("pose", poses(&of.placements)),
        ("statement", statements(&of)),
        ("drawing", drawing(&of)),
        ("wish", wishes(&of)),
        (
            "purpose",
            purposes.map(|p| format!("{}: {}", p.part, p.text())).collect(),
        ),
        ("color", colors(&of)),
    ];
    let mut out = Recorded::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/recorded/facts.sensor_node.txt"
    ));
    for (section, lines) in sections {
        for line in lines {
            out.add(section, line);
        }
    }
    out.assert();
}

#[test]
fn a_stated_color_reaches_the_net() {
    let of = lowered("schematic", "ok");
    let options = zap_model::schematic::stated_options(&of.schematic, &of.purposes);
    let nets = zap_geom::schematic::DesignNets::new(&of.design);
    let colors = zap_scene::NetColors::of(&nets, &options);
    assert!(!options.net_colors.is_empty());
    for name in options.net_colors.keys() {
        assert_eq!(
            colors.get(name),
            zap_base::color::Rgba::opaque(255, 0, 0),
            "{name}"
        );
    }
}

#[test]
fn areas_reach_the_solvers() {
    use zap_model::ZoneLayer::{Bottom, Top};
    let layout = lowered("layout", "board").layout;
    let mut said: Vec<_> = layout
        .keepouts
        .iter()
        .map(|k| (k.layers.clone(), k.copper, k.parts))
        .collect();
    said.sort_by_key(|(on, ..)| on.len());
    assert_eq!(said, [(vec![Top], true, false), (vec![Top, Bottom], true, true)]);
    let rooms: Vec<String> = layout.rooms.iter().map(|r| r.subject.to_string()).collect();
    assert_eq!(rooms, ["b"]);
    let checks = lowered("layout", "board_checks").layout;
    assert_eq!(checks.zones[0].keepouts, checks.keepouts);
}
