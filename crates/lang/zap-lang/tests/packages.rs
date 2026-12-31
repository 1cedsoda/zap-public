// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The land patterns of std against `recorded/packages.*.txt`: every family member at every density, with the lands and
//! heights parts state and with the drawing rules of a manufacturer.

use std::fmt::Write as _;

use zap_base::num::Point2;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::footprint::{Density, Footprint, Options, Solid, um};
use zap_lang::packages::{self, Packages};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::{design, world};
use zap_lang::{Checked, check};
use zap_test::Recorded;

fn checked(text: &str) -> Checked {
    let files = MemoryWorld::builder().file("main.zap".to_owned(), text.to_owned());
    let world = ProjectWorld::new(files.build().expect("a world"), embedded());
    let main = VPath::new("main.zap").expect("a path");
    let root = world.resolve(&Root::Project, &main).expect("a file");
    let checked = check(&world, root, &ProjectLinks::default());
    let found: Vec<String> = checked.diagnostics.iter().map(|d| format!("{d:?}")).collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
    checked
}

fn built(text: &str, options: &Options) -> Packages {
    let checked = checked(text);
    let w = world::World::new(&checked);
    let design = design::build(&w).expect("a design");
    packages::build(&w, &design, options)
}

/// Where a ring starts and which way it runs says nothing about a prism.
fn normal(mut footprint: Footprint) -> Footprint {
    for part in &mut footprint.body.parts {
        if let Solid::Prism { profile, .. } = &mut part.solid {
            let twice: i128 = (0..profile.len())
                .map(|i| {
                    let (a, b) = (profile[i], profile[(i + 1) % profile.len()]);
                    i128::from(a.x.0) * i128::from(b.y.0) - i128::from(b.x.0) * i128::from(a.y.0)
                })
                .sum();
            if twice < 0 {
                profile.reverse();
            }
            let least = (0..profile.len()).min_by_key(|i| profile[*i]).unwrap_or(0);
            profile.rotate_left(least);
        }
    }
    footprint
}

const CHIP_SIZES: [&str; 10] = [
    "I01005", "I0201", "I0402", "I0603", "I0805", "I1206", "I1210", "I1812", "I2010", "I2512",
];
/// Packages as they are written.
fn members() -> Vec<String> {
    let mm = |um: i64| format!("{}mm", um as f64 / 1e3);
    let mut all = Vec::new();
    for family in ["Chip", "ChipCap"] {
        all.extend(CHIP_SIZES.map(|size| format!("{family}({size})")));
    }
    all.extend([3, 5, 6].map(|pins| format!("Sot23({pins})")));
    all.extend((2..=32).map(|k| format!("Soic({})", 2 * k)));
    all.extend([8, 14, 16, 20, 24].map(|pins| format!("Tssop({pins})")));
    let single = [
        "Sod123",
        "Sod323",
        "Sod523",
        "Sma",
        "Smb",
        "SoicEp8 {}",
        "SoicEp8 { ep_width: 2.4mm, ep_length: 3.3mm }",
        "ScrewTerminal(2)",
        "ScrewTerminal(5)",
        "JstPhSide(2)",
        "JstPhSide(6)",
        "PowerInductor { side: 6mm, height: 4.5mm, gap: 2.8mm, length: 1.7mm, width: 5.7mm }",
        "AluminumCan { diameter: 6.3mm, height: 7.7mm, base: 6.6mm, gap: 2.2mm ± 0.2mm, terminal: 2.4mm ± 0.2mm, lead: 0.5mm .. 0.8mm }",
        "UsbC16",
        "To252",
        "Crystal3225",
        "Sot223",
        "Sot223Tab2",
        "Sod123F",
        "Smc",
        "Smaf",
        "Smbf",
        "Sot89(3)",
        "Sot89(5)",
        "To252Tab4",
        "To263 {}",
        "To263 { tab: 4 }",
        // SOIC-16W, SC-70-3 and SC-70-5, MSOP-10 with an exposed pad.
        "GullWing { pins: 16, width: 7.5mm, length: 10.3mm, pitch: 1.27mm, span: 10.3mm, foot: 0.835mm, lead: 0.41mm, height: 2.65mm }",
        "GullWing { pins: 3, width: 1.25mm, length: 2mm, pitch: 0.65mm, span: 2.1mm, foot: 0.3mm, lead: 0.3mm, height: 0.95mm }",
        "GullWing { pins: 5, width: 1.25mm, length: 2mm, pitch: 0.65mm, span: 2.1mm, foot: 0.3mm, lead: 0.25mm, height: 0.95mm }",
        "GullWing { pins: 10, width: 3mm, length: 3mm, pitch: 0.5mm, span: 4.9mm, foot: 0.55mm, lead: 0.22mm, height: 1.1mm, ep_width: 1.68mm, ep_length: 1.88mm }",
        "Qfp { pins: 48, width: 7mm, span: 9mm, lead: 0.17mm .. 0.27mm }",
        "Qfp { pins: 128, width: 14mm, length: 20mm, span: 16mm, lead: 0.17mm .. 0.27mm }",
        "Qfp { pins: 64, width: 10mm, span: 12mm, lead: 0.17mm .. 0.27mm, ep_width: 5mm, ep_length: 5mm }",
        "QuadNoLead { pins: 28, width: 3.5mm, length: 5.5mm, ep_width: 2.05mm, ep_length: 4.05mm }",
        "QuadNoLead { pins: 10, width: 1.4mm, length: 1.8mm, pitch: 0.4mm }",
        "Crystal { pins: 2, length: 3.2mm, width: 1.5mm, height: 0.9mm, land_length: 1mm, land_width: 1.8mm, x: 1.25mm }",
        "Crystal { pins: 4, length: 5mm, width: 3.2mm, height: 1.1mm, land_length: 1.6mm, land_width: 1.3mm, x: 1.65mm, y: 1mm }",
    ];
    all.extend(single.map(str::to_owned));
    let qfn = [
        (16, 3000, 500, 0),
        (20, 4000, 500, 0),
        (32, 5000, 500, 0),
        (48, 7000, 500, 0),
        (56, 7000, 400, 3200),
        (24, 4000, 500, 2100),
        (16, 4000, 650, 2600),
        (12, 3000, 500, 4000),
        (8, 1500, 400, 200),
    ];
    all.extend(qfn.map(|(pins, body, pitch, ep)| {
        format!(
            "Qfn {{ pins: {pins}, body: {}, pitch: {}, ep: {} }}",
            mm(body),
            mm(pitch),
            mm(ep)
        )
    }));
    let dfn = [
        (6, (2000, 2000), 650, (860, 1550)),
        (8, (3000, 3000), 500, (0, 0)),
        (10, (3000, 3000), 500, (1650, 2380)),
        (8, (2000, 3000), 500, (1500, 1750)),
        (2, (1000, 600), 400, (0, 0)),
    ];
    all.extend(dfn.map(|(pins, (w, l), pitch, (ew, el))| {
        format!(
            "Dfn {{ pins: {pins}, width: {}, length: {}, pitch: {}, ep_width: {}, ep_length: {} }}",
            mm(w),
            mm(l),
            mm(pitch),
            mm(ew),
            mm(el)
        )
    }));
    for pitch in [2540, 2000, 1270] {
        for (rows, n) in [(1, 1), (1, 2), (1, 10), (2, 5), (2, 20)] {
            all.push(format!(
                "PinHeader {{ rows: {rows}, n: {n}, pitch: {} }}",
                mm(pitch)
            ));
        }
    }
    let holes = [(3200, 0), (3200, 6000), (2150, 0), (2700, 5450)];
    all.extend(
        holes.map(|(drill, pad)| format!("MountingHole {{ drill: {}, pad: {} }}", mm(drill), mm(pad))),
    );
    all
}
/// What a footprint is, in words and as a hash.
fn record(out: &mut Recorded, name: &str, footprint: &Footprint) {
    let about = format!(
        "{} pads, {} bodies",
        footprint.pads.len(),
        footprint.body.parts.len()
    );
    out.add_hash(name, &about, &format!("{footprint:?}"));
}

fn recorded(test: &str) -> Recorded {
    Recorded::new(format!(
        "{}/tests/recorded/packages.{test}.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
}

/// Compares every member under `options` with what is recorded for `test`; `stated` are further parameters of the parts.
fn compare(test: &str, options: &Options, stated: &str) {
    let mut out = recorded(test);
    let members = members();
    let mut text =
        "use std::units::*\nuse std::electrical::*\nuse std::package::*\nuse std::layout::*\n".to_owned();
    let mut body = String::new();
    for (i, package) in members.iter().enumerate() {
        let _ = writeln!(text, "component P{i}(package: Package = {package}{stated}) {{}}");
        let _ = writeln!(body, "  let p{i} = P{i}()");
    }
    let _ = write!(text, "module Main() {{\n{body}}}\n");
    let packages = built(&text, options);
    let wrong = packages
        .findings
        .iter()
        .map(|(p, f)| format!("{p}: {}", f.message))
        .collect::<Vec<_>>();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    for (i, name) in members.iter().enumerate() {
        let path = zap_model::Path::parse(&format!("p{i}")).expect("a path");
        let part = packages
            .parts
            .get(&path)
            .unwrap_or_else(|| panic!("{name}: no footprint"));
        record(&mut out, name, &normal((*part.footprint).clone()));
    }
    out.assert();
}

fn at(density: Density) -> Options {
    Options {
        density,
        ..Options::default()
    }
}

#[test]
fn every_member_is_as_recorded_at_most() {
    compare("most", &at(Density::Most), "");
}

#[test]
fn every_member_is_as_recorded_at_nominal() {
    compare("nominal", &at(Density::Nominal), "");
}

#[test]
fn every_member_is_as_recorded_at_least() {
    compare("least", &at(Density::Least), "");
}

#[test]
fn a_part_states_its_density_land_and_height() {
    let options = Options {
        density: Density::Least,
        ..Options::default()
    };
    let stated = ", density: Density = Least, land: Land = Land { z: 3.805mm, g: 1.607mm, x: 0.553mm }, height: Length = 0.55mm";
    compare("stated", &options, stated);
}

#[test]
fn the_drawings_follow_the_manufacturer() {
    let options = Options {
        mask: um(38),
        paste: um(-20),
        silk_width: um(153),
        silk_clearance: um(150),
        ..Options::default()
    };
    compare("manufacturer", &options, "");
}

#[test]
fn a_part_without_a_package_gets_the_placeholder() {
    let mut out = recorded("placeholder");
    for pins in [0, 1, 2, 5, 12] {
        let port = if pins == 0 {
            String::new()
        } else {
            format!("port p: [Net; {pins}]")
        };
        let text = format!(
            "use std::electrical::*\nuse std::package::*\ncomponent P(package: Package = Unspecified) {{ {port} }}\n\
             module Main() {{ let p = P(){} }}\n",
            if pins == 0 { "" } else { " { _: nc }" }
        );
        let packages = built(&text, &Options::default());
        let part = packages.parts.values().next().expect("a part");
        record(&mut out, &format!("{pins} pins"), &part.footprint);
        assert_eq!(part.pins.iter().flatten().count(), pins);
    }
    out.assert();
}

#[test]
fn a_header_of_two_rows_takes_them_in_turns() {
    let text = "use std::electrical::*\nuse std::package::*\n\
                component P(package: Package = PinHeader { rows: 2, n: 2 }) { port a: [Net; 2]; port b: [Net; 2] }\n\
                module Main() { let p = P() { _: nc } }\n";
    let packages = built(text, &Options::default());
    let part = packages.parts.values().next().expect("a part");
    let pins: Vec<String> = part.pins.iter().flatten().map(ToString::to_string).collect();
    assert_eq!(pins, ["p.a[0]", "p.b[0]", "p.a[1]", "p.b[1]"]);
    assert_eq!(part.footprint.pads[0].center, Point2::new(um(-1270), um(1270)));
}

#[test]
fn a_package_of_the_project_takes_density_and_style_like_those_of_std() {
    let options = Options {
        density: Density::Least,
        silk_width: um(153),
        ..Options::default()
    };
    let width = |argument: &str| {
        let text = format!(
            "use std::units::*\nuse std::geometry::*\nuse std::layers::*\nuse std::layout::*\nuse std::electrical::*\n\
             use std::package::*\n\
             package Mine(density: Density = Nominal, style: Style = Style {{}}) -> [layout] {{\n\
             pad(\"1\", shape: rect(match density {{ Least => 1mm, _ => 2mm }}, 1mm), at: (0mm, 0mm))\n\
             line(silk(near), shape: segment((-2mm, 2mm), (2mm, 2mm)), width: style.silk_width)\n}}\n\
             component P(package: Package = Custom(Mine({argument}))) {{ port a: Net }}\n\
             module Main() {{ let p = P() {{ _: nc }} }}\n"
        );
        let packages = built(&text, &options);
        assert!(packages.findings.is_empty(), "{:?}", packages.findings);
        let part = packages.parts.values().next().expect("a part");
        (part.footprint.silk[0].width, part.footprint.pads[0].size.0)
    };
    let (silk, pad) = width("");
    assert_eq!((silk, pad), (um(153), um(1000)));
    let (silk, _) = width("style: Style { silk_width: 0.2mm }");
    assert_eq!(silk, um(200));
}

/// The findings about the parts of `text`, with the path of the part.
fn findings(text: &str) -> Vec<String> {
    let packages = built(text, &Options::default());
    let line =
        |(path, f): &(_, zap_lang::query::fragment::Finding)| format!("{path}: {} {}", f.code, f.message);
    packages.findings.iter().map(line).collect()
}

const TWO_PADS: &str = "use std::units::*\nuse std::electrical::*\nuse std::package::*\n\
    package Land(gap: Length = 1mm) -> [layout, body] {\n  assert gap > 0mm because \"the pads need a gap\"\n\
    pad(\"1\", shape: rect(1mm, 1mm), at: (-gap, 0mm))\n  pad(\"2\", shape: rect(1mm, 1mm), at: (gap, 0mm))\n}\n";

#[test]
fn a_map_names_members_and_elements() {
    let text = format!(
        "use std::iface::Power\n{TWO_PADS}component P(package: Package = Custom(Land()), pads: {{Pin: PadId}} = {{pwr.vcc: 2, pwr.gnd: 1}}) {{\n\
         port pwr: Power }}\n\
         component Q(package: Package = Custom(Land()), pads: {{Pin: PadId}} = {{io[0]: 2, io[1]: 1}}) {{\n\
         port io: [Net; 2] }}\n\
         module Main() {{ let p = P() {{ _: nc }}\n let q = Q() {{ _: nc }} }}\n"
    );
    let packages = built(&text, &Options::default());
    assert!(packages.findings.is_empty(), "{:?}", packages.findings);
    let pins = packages.parts.values().map(|part| {
        let pins = part.pins.iter().flatten().map(ToString::to_string);
        pins.collect::<Vec<_>>()
    });
    let pins: Vec<_> = pins.collect();
    assert_eq!(pins, [["p.pwr.gnd", "p.pwr.vcc"], ["q.io[1]", "q.io[0]"]]);
}

#[test]
fn a_pattern_that_refuses_its_arguments_is_reported_at_the_part() {
    let text = format!(
        "{TWO_PADS}component P(package: Package = Custom(Land(gap: 0mm))) {{ port a: Net }}\n\
         module Main() {{ let p = P() {{ _: nc }} }}\n"
    );
    let found = findings(&text);
    assert_eq!(found, ["p: assert.failed no land pattern: the pads need a gap"]);
    let text = "use std::electrical::*\nuse std::package::*\n\
                component P(package: Package = Soic(7)) { port a: Net }\n\
                module Main() { let p = P() { _: nc } }\n";
    let found = findings(text);
    assert!(
        found.len() == 1 && found[0].starts_with("p: assert.failed no land pattern: "),
        "{found:?}"
    );
}

#[test]
fn a_pin_without_a_pad_is_reported() {
    let text = format!(
        "{TWO_PADS}component P(package: Package = Custom(Land())) {{ port a: [Net; 3] }}\n\
         module Main() {{ let p = P() {{ _: nc }} }}\n"
    );
    let found = findings(&text);
    assert_eq!(
        found,
        ["p: package.pad the land pattern `Land` has no pad for `p.a[2]`"]
    );
}

#[test]
fn a_can_is_a_cylinder_and_a_tilt_turns_it() {
    let text = "use std::units::*\nuse std::electrical::*\nuse std::package::*\nuse std::geometry::*\nuse std::mech::*\n\
        package Land() -> [layout, body] {\n  pad(\"1\", shape: rect(1mm, 1mm), at: (0mm, 0mm))\n\
        let shell = body(cylinder(d: 5mm, height: 11mm), material: Metal, at: (1mm, 0mm, 0.5mm))\n\
        let lens = body(cylinder(d: 2mm, height: 3mm), material: Glass, at: (0mm, 0mm, 1mm), tilt: (90deg, 0deg))\n}\n\
        component P(package: Package = Custom(Land())) { port a: Net }\n\
        module Main() { let p = P() { _: nc } }\n";
    let packages = built(text, &Options::default());
    assert!(packages.findings.is_empty(), "{:?}", packages.findings);
    let part = packages.parts.values().next().expect("a part");
    let parts = &part.footprint.body.parts;
    assert!(
        parts.iter().all(|p| matches!(p.solid, Solid::Cylinder { .. })),
        "{parts:?}"
    );
    let um = |v: [i64; 3]| v.map(|v| zap_base::num::Nm(v * 1000));
    let of = |material| {
        parts
            .iter()
            .find(|p| p.material == material)
            .expect("a part")
            .solid
            .bounds()
    };
    use zap_geom::footprint::Material;
    assert_eq!(
        of(Material::Metal),
        (um([-1500, -2500, 500]), um([3500, 2500, 11500]))
    );
    assert_eq!(of(Material::Glass), (um([-1000, -3000, 0]), um([1000, 0, 2000])));
}
