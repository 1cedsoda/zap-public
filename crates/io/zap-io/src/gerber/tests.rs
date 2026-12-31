//! End to end over a small board: a resistor on top, one turned 45° on the bottom, a two-pin header and
//! an unplaced part.

use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::board::{Board, Footprints, Placement};
use zap_geom::footprint::{Drill, PadKind, PadShape, placeholder};
use zap_geom::layers::{Side, Stackup};
use zap_model::{ComponentDef, Design, Path, PortType, Value};

use crate::gerber::{FabInput, Options, codes, export};

const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn fixed(name: &str) -> Value {
    let mut value = Value::variant("Package", "Fixed");
    if let Value::Variant { fields, .. } = &mut value {
        fields.insert("0".to_owned(), Value::Str(name.to_owned()));
    }
    value
}

/// The footprints of [`design`]: two rounded lands, and two plated posts.
pub(crate) fn footprints() -> Footprints {
    let named = |name: &str, kind: PadKind, paste: Option<Nm>| {
        let mut footprint = placeholder(2);
        name.clone_into(&mut footprint.name);
        for pad in &mut footprint.pads {
            pad.shape = PadShape::RoundRect { percent: 25 };
            pad.kind = kind;
            pad.paste = paste;
        }
        (name.to_owned(), Ok(footprint))
    };
    Footprints {
        named: [
            named("R_0402", PadKind::Smd, Some(Nm::ZERO)),
            named("Header", PadKind::Plated(Drill::round(Nm(500_000))), None),
        ]
        .into(),
        ..Footprints::default()
    }
}

pub(crate) fn design() -> Design {
    let mut d = Design::new();
    d.define_component(
        ComponentDef::new("R")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("R");
    d.define_component(
        ComponentDef::new("J")
            .part()
            .port("p1", PortType::Net)
            .port("p2", PortType::Net),
    )
    .expect("J");
    d.define_component(ComponentDef::new("Top")).expect("Top");
    d.instantiate(Path::root(), "Top", S).expect("top");
    let chip = fixed("R_0402");
    for name in ["r1", "r2", "r3"] {
        d.instantiate(p(name), "R", S).expect("r");
        d.record_param(&p(name), "package", chip.clone())
            .expect("package");
        d.record_param(&p(name), "value", Value::Str("10k".to_owned()))
            .expect("value");
    }
    d.instantiate(p("j1"), "J", S).expect("j1");
    d.record_param(&p("j1"), "package", fixed("Header"))
        .expect("header");
    d.declare_net(p("sig"), PortType::Net, S).expect("sig");
    d.connect(p("sig"), p("r1.a"), S).expect("sig~r1.a");
    d.connect(p("sig"), p("j1.p1"), S).expect("sig~j1.p1");
    d.connect(p("r1.b"), p("r2.a"), S).expect("r1.b~r2.a");
    d
}

pub(crate) fn board() -> Board {
    let mut b = Board::rectangle(mm(30), mm(20), Stackup::two_layer_fr4());
    b.place(p("r1"), Placement::at(Point2::new(mm(10), mm(10))));
    b.place(
        p("r2"),
        Placement::at(Point2::new(mm(15), mm(10)))
            .rotated(Angle(45_000_000))
            .on(Side::Bottom),
    );
    b.place(p("j1"), Placement::at(Point2::new(mm(22), mm(10))));
    b
}

fn text<'a>(fab: &'a crate::gerber::Fab, name: &str) -> &'a str {
    let file = fab.files.iter().find(|f| f.name == name).expect(name);
    std::str::from_utf8(&file.bytes).expect("utf-8")
}

#[test]
fn a_fab_folder_has_every_file_in_order() {
    let (d, b, f) = (design(), board(), footprints());
    let fab = export(&FabInput::new("demo", &d, &b, &f), &Options::default());
    let names: Vec<&str> = fab.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "demo-F_Paste.gbr",
            "demo-F_Silkscreen.gbr",
            "demo-F_Mask.gbr",
            "demo-F_Cu.gbr",
            "demo-B_Cu.gbr",
            "demo-B_Mask.gbr",
            "demo-B_Silkscreen.gbr",
            "demo-B_Paste.gbr",
            "demo-Edge_Cuts.gbr",
            "demo-pnp_top.gbr",
            "demo-pnp_bottom.gbr",
            "demo-PTH.drl",
            "demo-job.gbrjob",
            "demo-netlist.ipc",
            "demo-pos.csv",
            "demo-bom.csv",
            "demo-bom.json",
        ]
    );
    let codes: Vec<&str> = fab.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, [codes::UNPLACED.as_str()]);
    assert_eq!(fab.diagnostics[0].path.as_deref(), Some("r3"));
}

#[test]
fn copper_carries_functions_and_net_attributes() {
    let (d, b, f) = (design(), board(), footprints());
    let fab = export(&FabInput::new("demo", &d, &b, &f), &Options::default());
    let top = text(&fab, "demo-F_Cu.gbr");
    assert!(top.contains("%TF.FileFunction,Copper,L1,Top*%"), "{top}");
    assert!(top.contains("%TA.AperFunction,SMDPad,CuDef*%"));
    assert!(top.contains("%TA.AperFunction,ComponentPad*%"));
    assert!(top.contains("%TO.C,r1*%\n%TO.P,r1,1,a*%\n%TO.N,sig*%\n"), "{top}");
    // A pin connected to nothing is still a net of its own, named after the pin.
    assert!(top.contains("%TO.P,j1,2,p2*%\n%TO.N,j1.p2*%"), "{top}");
    assert!(top.ends_with("M02*\n"));
    let bottom = text(&fab, "demo-B_Cu.gbr");
    assert!(bottom.contains("%TF.FileFunction,Copper,L2,Bot*%"));
    // r2 sits at 45° on the bottom: its rounded pads need the macro, the header's pads reach through.
    assert!(bottom.contains("%AMRoundRect*"), "{bottom}");
    assert!(bottom.contains("%TO.P,j1,1,p1*%"));
    assert!(!bottom.contains("%TO.C,r1*%"));
    let mask = text(&fab, "demo-F_Mask.gbr");
    assert!(mask.contains("%TF.FilePolarity,Negative*%"));
    assert!(!mask.contains("%TO.N"), "only copper carries nets");
    let profile = text(&fab, "demo-Edge_Cuts.gbr");
    assert!(profile.contains("%TF.FileFunction,Profile,NP*%"));
    assert!(profile.contains("X30000000Y20000000D01*"));
}

#[test]
fn drills_placement_and_job() {
    let (d, b, f) = (design(), board(), footprints());
    let fab = export(&FabInput::new("demo", &d, &b, &f), &Options::default());
    let drill = text(&fab, "demo-PTH.drl");
    assert!(
        drill.contains("; #@! TF.FileFunction,Plated,1,2,PTH\n"),
        "{drill}"
    );
    assert_eq!(drill.matches("\nX").count(), 2, "{drill}");
    let pos = text(&fab, "demo-pos.csv");
    let rows: Vec<&str> = pos.lines().collect();
    assert_eq!(rows[0], crate::gerber::pnp::HEADER);
    assert_eq!(rows.len(), 4, "r3 has no placement: {pos}");
    assert!(rows[1].starts_with("\"j1\",\"J\","), "{pos}");
    assert!(rows[3].ends_with(",15,10,225,bottom"), "{pos}");
    let job = text(&fab, "demo-job.gbrjob");
    assert!(job.contains("\"Path\": \"demo-F_Cu.gbr\""));
    assert!(job.contains("\"FileFunction\": \"Plated,1,2,PTH\""));
    assert!(job.contains("\"BoardThickness\": 1.6"), "{job}");
}

#[test]
fn export_is_deterministic() {
    let (d, b, f) = (design(), board(), footprints());
    let input = FabInput::new("demo", &d, &b, &f);
    let a = export(&input, &Options::default());
    let b2 = export(&input, &Options::default());
    assert_eq!(a, b2);
    assert_eq!(a.zip().expect("zip"), b2.zip().expect("zip"));
}

#[test]
fn each_span_and_each_way_to_drill_has_a_file() {
    use zap_geom::board::copper::ViaMake;
    use zap_geom::stack::Backdrill;

    let (d, mut b, f) = (design(), board(), footprints());
    b.stackup = Stackup::four_layer_fr4();
    let copper = b.stackup.copper();
    let via = |x: i64, drill: i64, (from, to): (usize, usize), make: ViaMake| zap_geom::board::copper::Via {
        at: Point2::new(mm(x), mm(3)),
        drill: Nm(drill),
        diameter: Nm(400_000),
        from: copper[from],
        to: copper[to],
        net: Some("sig".to_owned()),
        by: Default::default(),
        make,
    };
    let micro = ViaMake {
        micro: true,
        fill: zap_model::Fill::Capped,
        ..ViaMake::default()
    };
    let drilled_back = ViaMake {
        tent: zap_model::Tent::Open,
        backdrill: vec![Backdrill {
            from: Side::Bottom,
            to: 1,
            stub: Nm(200_000),
        }],
        ..ViaMake::default()
    };
    b.vias = vec![
        via(2, 200_000, (0, 3), drilled_back),
        via(4, 100_000, (0, 1), micro),
        via(4, 200_000, (1, 2), ViaMake::default()),
        via(6, 200_000, (0, 1), ViaMake::default()),
    ];
    let fab = export(&FabInput::new("demo", &d, &b, &f), &Options::default());
    let drills: Vec<&str> = fab
        .files
        .iter()
        .map(|f| f.name.as_str())
        .filter(|n| n.ends_with(".drl"))
        .collect();
    assert_eq!(
        drills,
        [
            "demo-PTH-1-2.drl",
            "demo-PTH.drl",
            "demo-PTH-2-3.drl",
            "demo-Laser-1-2.drl",
            "demo-Backdrill-2-4.drl",
        ]
    );
    let has = |file: &str, lines: &[&str]| {
        let text = text(&fab, file);
        for line in lines {
            assert!(text.lines().any(|l| l == *line), "{line} in {file}: {text}");
        }
    };
    has(
        "demo-Laser-1-2.drl",
        &[
            "; #@! TF.FileFunction,Plated,1,2,Blind",
            "; #@! TA.AperFunction,Plated,Blind,ViaDrill,VII",
            "T1C0.1",
            "X4.0Y3.0",
        ],
    );
    has("demo-PTH-2-3.drl", &["; #@! TF.FileFunction,Plated,2,3,Buried"]);
    has(
        "demo-Backdrill-2-4.drl",
        &[
            "; #@! TF.FileFunction,NonPlated,2,4,Blind",
            "; #@! TA.AperFunction,NonPlated,Blind,BackDrill",
            "X2.0Y3.0",
        ],
    );
    // The second drill takes the pads beyond `L2` away; the open via has openings only where it has a pad.
    let flash = "X2000000Y3000000D03*";
    let shown = |file: &str| text(&fab, file).contains(flash);
    assert!(shown("demo-F_Cu.gbr") && shown("demo-In1_Cu.gbr") && shown("demo-F_Mask.gbr"));
    assert!(!shown("demo-In2_Cu.gbr") && !shown("demo-B_Cu.gbr") && !shown("demo-B_Mask.gbr"));
    let netlist = text(&fab, "demo-netlist.ipc");
    let vias = netlist.lines().filter(|l| l.contains("VIA"));
    let access: Vec<&str> = vias.filter_map(|l| l.get(38..41)).collect();
    assert_eq!(access, ["A00", "A02", "A01", "A01"], "{netlist}");
}
