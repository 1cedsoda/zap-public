use super::*;
use crate::schematic::symbol::{Drawn, keep_out, make, posed};

const M: Metrics = Metrics { g: 2_540_000 };

fn pins(names: &[(&str, Option<RailKind>)]) -> Vec<PinIn> {
    names
        .iter()
        .map(|&(name, rail)| PinIn {
            path: Path::parse(&format!("b.{name}")).unwrap(),
            name: name.to_owned(),
            role: None,
            rail,
            net: None,
            label: None,
            number: None,
            group: None,
            slot: None,
            bus: None,
            member_of: None,
        })
        .collect()
}

fn module() -> Vec<PinIn> {
    pins(&[
        ("d10", None),
        ("d2", None),
        ("gnd", Some(RailKind::Ground)),
        ("vcc", Some(RailKind::Supply)),
    ])
}

fn block_of(pins: Vec<PinIn>, fields: usize) -> Sym {
    let field = |k: usize| Field {
        text: format!("field {k}"),
        name: k == 0,
        italic: false,
    };
    make(
        Path::parse("b").unwrap(),
        "b".to_owned(),
        (0..fields).map(field).collect(),
        Drawn::Box { part: false },
        pins,
        M,
    )
}

/// The points of the edge with the ports, relative to the first port's height and the shoulders.
fn edge(sym: &Sym) -> Vec<Xy> {
    let first = sym.pins.iter().map(|p| p.at.1).max().unwrap();
    let points = outline(&sym.shape, M).unwrap();
    points[..6]
        .iter()
        .map(|p| (p.0 - points[0].0, p.1 - first))
        .collect()
}

#[test]
fn a_block_is_concave_and_its_tab_convex_with_all_ports_on_the_edge() {
    let (block, tab) = (block_of(module(), 2), tab(Path::parse("b").unwrap(), module(), M));
    // Between the shoulders the edge of both is the same.
    assert_eq!(edge(&block)[1..5], edge(&tab)[1..5]);
    for (sym, side) in [(&block, Side::Right), (&tab, Side::Left)] {
        let points = outline(&sym.shape, M).unwrap();
        assert!(sym.pins.iter().all(|p| p.side == side), "{:?}", sym.pins);
        assert!(sym.pins.iter().all(|p| p.attach.0 == points[2].0), "on the wall");
        // Four corners of a rectangle, four more of the notch or the bump: no cut corners.
        assert_eq!(points.len(), 8);
    }
    let Shape::Block { body, .. } = block.shape else {
        panic!("{:?}", block.shape)
    };
    assert_eq!(edge(&block)[2].0, -M.g);
    assert!(
        block
            .pins
            .iter()
            .all(|p| p.attach.0 < body.1.0 && p.at.0 > body.1.0)
    );
    let Shape::Tab { body, .. } = tab.shape else {
        panic!("{:?}", tab.shape)
    };
    assert!(tab.pins.iter().all(|p| p.attach.0 < body.0.0));
}

#[test]
fn ports_go_supplies_signals_grounds_a_square_apart() {
    let block = block_of(module(), 2);
    let mut order: Vec<(i64, &str)> = block.pins.iter().map(|p| (-p.at.1, p.name.as_str())).collect();
    order.sort_unstable();
    assert_eq!(
        order.iter().map(|o| o.1).collect::<Vec<_>>(),
        ["vcc", "d2", "d10", "gnd"]
    );
    assert!(order.windows(2).all(|w| w[1].0 - w[0].0 == M.g));
}

#[test]
fn everything_lies_on_the_grid_and_inside_the_box_of_the_symbol() {
    for n in 0..4 {
        for fields in 0..7 {
            let block = block_of(module().split_off(4 - n), fields);
            for quarter in 0..4 {
                let sym = posed(&block, quarter, quarter == 1);
                assert!(sym.pins.iter().all(|p| p.at.0 % M.g == 0 && p.at.1 % M.g == 0));
                assert!(
                    [sym.min.0, sym.min.1, sym.max.0, sym.max.1]
                        .iter()
                        .all(|v| v % M.g == 0)
                );
            }
            let (lo, hi) = keep_out(&block, M);
            for p in outline(&block.shape, M).unwrap() {
                assert!(lo.0 <= p.0 && p.0 <= hi.0 && lo.1 <= p.1 && p.1 <= hi.1);
            }
            assert!(block.min.0 <= lo.0 && hi.0 <= block.max.0 && block.min.1 <= lo.1 && hi.1 <= block.max.1);
        }
    }
}

#[test]
fn an_expanded_block_holds_the_tab_in_its_notch() {
    let g = M.g;
    let tab = tab(Path::parse("b").unwrap(), module(), M);
    for mirror in [false, true] {
        let frame = Xf {
            mirror,
            quarter: 0,
            off: (40 * g, -7 * g),
        };
        let contents = if mirror {
            ((38 * g, -30 * g), (90 * g, g))
        } else {
            ((0, -30 * g), (42 * g, g))
        };
        let name = vec![Field {
            text: "b".to_owned(),
            name: true,
            italic: false,
        }];
        let block = expanded(
            tab.instance.clone(),
            "b".to_owned(),
            name,
            module(),
            &Interior {
                tab: Some((tab.clone(), frame)),
                contents,
            },
            M,
        );
        let place = Xf {
            mirror,
            ..Xf::default()
        };
        let notch: Vec<Xy> = outline(&block.shape, M)
            .unwrap()
            .into_iter()
            .map(|p| place.apply(p))
            .collect();
        let bump: Vec<Xy> = outline(&tab.shape, M)
            .unwrap()
            .into_iter()
            .map(|p| frame.apply(p))
            .collect();
        assert_eq!(notch[1..5], bump[1..5], "the edges coincide");
        assert_eq!(notch[0].0, bump[0].0);
        for (outer, inner) in block.pins.iter().zip(&tab.pins) {
            let (o, i) = (place.apply(outer.at), frame.apply(inner.at));
            assert_eq!(
                (outer.path.clone(), o.1),
                (inner.path.clone(), i.1),
                "the ports line up"
            );
            assert_eq!(o.0 % g, 0);
            // From the circuit inside, through the tab, to the parent outside.
            assert!(if mirror { o.0 < i.0 } else { o.0 > i.0 });
        }
    }
}

#[test]
fn a_module_without_ports_is_a_plain_rectangle() {
    let block = block_of(Vec::new(), 1);
    assert_eq!(outline(&block.shape, M).unwrap().len(), 4);
}
