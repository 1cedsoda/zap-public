//! The small board of the Gerber tests as one file, validated against the consortium's schema and read by a parser that is not
//! ours (the crate `ipc2581`, which brings the schema).

use ::ipc2581::Ipc2581;
use ::ipc2581::types::ecad::{LayerFunction, PlatingStatus};

use zap_geom::layers::Side;
use zap_model::{Design, Path};

use super::{OtherBoard, Variant, write};
use crate::gerber::tests::{board, design, footprints};
use crate::gerber::{FabInput, Options, Software, variant};

fn of(name: &str, change: impl FnOnce(&mut Design)) -> Variant {
    let (mut d, b, f) = (design(), board(), footprints());
    change(&mut d);
    variant(&FabInput::new("demo", &d, &b, &f), &Options::default(), name).0
}

fn without_r2(d: &mut Design) {
    d.leave_out(Path::parse("r2").unwrap());
}

fn file(variants: &[Variant]) -> String {
    write(variants, &Software::default(), 0).unwrap().unwrap()
}

#[test]
fn the_schema_accepts_the_file_and_another_reader_finds_the_board_in_it() {
    let text = file(&[of("Main", |_| {})]);
    ::ipc2581::validate(&text).unwrap();
    let read = Ipc2581::parse(&text).unwrap();
    assert_eq!(read.revision(), "C");
    let data = &read.ecad().unwrap().cad_data;
    let coppers = data
        .layers
        .iter()
        .filter(|l| l.layer_function == LayerFunction::Signal);
    let coppers: Vec<&str> = coppers.map(|l| read.resolve(l.name)).collect();
    assert_eq!(coppers, ["L1", "L2"]);
    let thickness = data.stackups[0]
        .layers
        .iter()
        .filter_map(|l| l.thickness)
        .sum::<f64>();
    assert!((thickness - data.stackups[0].overall_thickness.unwrap()).abs() < 1e-9);
    let step = &data.steps[0];
    let parts: Vec<&str> = step.components.iter().map(|c| read.resolve(c.ref_des)).collect();
    assert_eq!(parts, ["j1", "r1", "r2"]);
    let sig = step
        .logical_nets
        .iter()
        .find(|n| read.resolve(n.name) == "sig")
        .unwrap();
    let pins: Vec<(&str, &str)> = sig
        .pin_refs
        .iter()
        .map(|p| (read.resolve(p.component_ref), read.resolve(p.pin)))
        .collect();
    assert_eq!(pins, [("j1", "1"), ("r1", "1")]);
    let holes: Vec<_> = step
        .layer_features
        .iter()
        .flat_map(|l| &l.sets)
        .flat_map(|s| &s.holes)
        .collect();
    assert_eq!(holes.len(), 2);
    assert!(
        holes
            .iter()
            .all(|h| h.plating_status == PlatingStatus::Plated && (h.diameter - 0.5).abs() < 1e-9)
    );
    let list = read.bom().unwrap();
    let named: Vec<&str> = list
        .items
        .iter()
        .flat_map(|i| &i.ref_des_list)
        .map(|r| read.resolve(r.name))
        .collect();
    assert_eq!(named, ["j1", "r1", "r2"]);
}

/// The package is turned first and mirrored then: turned by -45 degrees, mirrored at the y axis, the pins of the part on the
/// bottom are where the copper has them.
#[test]
fn a_part_on_the_bottom_is_mirrored_after_it_is_turned() {
    let main = of("Main", |_| {});
    let text = file(std::slice::from_ref(&main));
    let component = text.split("<Component refDes=\"r2\"").nth(1).unwrap();
    assert!(
        component.contains("<Xform rotation=\"315\" mirror=\"true\"/>"),
        "{component}"
    );
    let part = main.data.parts.iter().find(|p| p.reference == "r2").unwrap();
    assert_eq!(part.side, Side::Bottom);
    let (sin, cos) = 315f64.to_radians().sin_cos();
    for pin in &part.pins {
        let (x, y) = (pin.own.x.0 as f64, pin.own.y.0 as f64);
        let turned = (x * cos - y * sin, x * sin + y * cos);
        let found = (
            part.position.x.0 as f64 - turned.0,
            part.position.y.0 as f64 + turned.1,
        );
        assert!((found.0 - pin.at.x.0 as f64).abs() < 2.0 && (found.1 - pin.at.y.0 as f64).abs() < 2.0);
    }
}

#[test]
fn each_variant_has_a_list_that_says_what_is_fitted() {
    let text = file(&[of("Main", |_| {}), of("Small", without_r2)]);
    ::ipc2581::validate(&text).unwrap();
    assert!(
        text.contains("<BomRef name=\"Main\"/>\n  <BomRef name=\"Small\"/>"),
        "{text}"
    );
    let small = text.split("<Bom name=\"Small\">").nth(1).unwrap();
    let small = small.split("</Bom>").next().unwrap();
    assert!(
        small.contains("<RefDes name=\"Small:r1\" packageRef=\"R_0402\" populate=\"true\""),
        "{small}"
    );
    assert!(
        small.contains("<RefDes name=\"Small:r2\" packageRef=\"R_0402\" populate=\"false\""),
        "{small}"
    );
    // The part that is not fitted is on the board and in the netlist all the same.
    let alone = file(&[of("Small", without_r2)]);
    ::ipc2581::validate(&alone).unwrap();
    assert!(alone.contains("<Component refDes=\"r2\""), "{alone}");
    assert!(
        alone.contains("<PinRef componentRef=\"r2\" pin=\"1\"/>"),
        "{alone}"
    );
}

#[test]
fn variants_on_other_boards_are_refused() {
    let (d, mut b, f) = (design(), board(), footprints());
    b.outline.outer[0].x.0 -= 1_000_000;
    let other = variant(&FabInput::new("demo", &d, &b, &f), &Options::default(), "Wide").0;
    let refused = write(&[of("Main", |_| {}), other], &Software::default(), 0);
    let what = OtherBoard {
        variant: "Wide".to_owned(),
        what: "the outline".to_owned(),
    };
    assert_eq!(refused, Err(what));
}

#[test]
fn names_with_marks_of_xml_are_read_back() {
    let mut main = of("Main", |_| {});
    main.data.parts[0].reference = "J<1> & \"x\":y".to_owned();
    let text = file(&[main]);
    ::ipc2581::validate(&text).unwrap();
    let read = Ipc2581::parse(&text).unwrap();
    let parts = &read.ecad().unwrap().cad_data.steps[0].components;
    assert_eq!(read.resolve(parts[0].ref_des), "J<1> & \"x\"_y");
}
