//! Symbols from pin tables. IC pins are placed by meaning: supplies on top, grounds at the bottom, outputs
//! on the right, the rest on the left; passives and discrete semiconductors get their standard shapes.

use zs_ir::*;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PinRow {
    pub number: String,
    pub name: String,
    pub pin_type: PinType,
}

/// The side of an IC symbol a pin goes to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Top,
    Bottom,
    Left,
    Right,
}

pub fn classify(name: &str) -> (Place, PinType) {
    let n = name.to_uppercase();
    let n = n.trim_start_matches('~').trim_start_matches('/');
    let has = |s: &[&str]| {
        s.iter().any(|x| {
            n == *x
                || n.starts_with(&format!("{x}_"))
                || n.starts_with(x) && n[x.len()..].chars().all(|c| c.is_ascii_digit())
        })
    };
    if has(&[
        "GND", "VSS", "AGND", "DGND", "PGND", "EP", "PAD", "GNDA", "GNDD", "VEE",
    ]) {
        (Place::Bottom, PinType::PowerIn)
    } else if has(&[
        "VCC", "VDD", "VIN", "IN", "VBAT", "V+", "VS", "AVDD", "DVDD", "VDDA", "VDDIO", "VBUS", "VREG",
    ]) {
        (Place::Top, PinType::PowerIn)
    } else if has(&[
        "VOUT", "OUT", "SW", "TX", "TXD", "SDO", "MISO", "Q", "LX", "FB_OUT", "PG", "PGOOD",
    ]) {
        (
            Place::Right,
            if n.starts_with("OUT") || n.starts_with("VOUT") {
                PinType::PowerOut
            } else {
                PinType::Output
            },
        )
    } else if has(&["NC", "DNC"]) {
        (Place::Right, PinType::NoConnect)
    } else {
        (Place::Left, PinType::Input)
    }
}

fn text_w(s: &str) -> f64 {
    s.chars().count() as f64 * 0.8 + 1.0
}

/// A box symbol for an IC, in grid units (1.27 mm).
pub fn ic(name: &str, pins: &[PinRow]) -> Symbol {
    let mut sides: [Vec<&PinRow>; 4] = Default::default();
    for p in pins {
        let (place, _) = classify(&p.name);
        let i = match place {
            Place::Left => 0,
            Place::Right => 1,
            Place::Top => 2,
            Place::Bottom => 3,
        };
        sides[i].push(p);
    }
    // Balance a lopsided box: move left pins to the right until the sides differ by at most one.
    while sides[0].len() > sides[1].len() + 1 {
        let p = sides[0].pop().expect("non-empty");
        sides[1].insert(0, p);
    }
    let rows = sides[0].len().max(sides[1].len()).max(1) as f64;
    let cols = sides[2].len().max(sides[3].len()) as f64;
    let name_w = sides[0]
        .iter()
        .chain(&sides[1])
        .map(|p| text_w(&p.name))
        .fold(0.0, f64::max);
    let half_w = ((name_w * 2.0 + 2.0).max(cols * 2.0 + 2.0) / 2.0).ceil().max(4.0);
    let half_h = (rows + 1.0).max(3.0);
    let len = 2.0;
    let mut out = Vec::new();
    let push = |out: &mut Vec<Pin>, p: &PinRow, at: Pt, direction: Direction| {
        let (_, t) = classify(&p.name);
        let pin_type = if p.pin_type == PinType::Unspecified {
            t
        } else {
            p.pin_type
        };
        out.push(Pin {
            number: p.number.clone(),
            name: p.name.clone(),
            pin_type,
            at,
            direction,
            length: len,
            hidden: false,
            alternates: vec![],
        });
    };
    for (i, p) in sides[0].iter().enumerate() {
        push(
            &mut out,
            p,
            Pt::new(-half_w - len, half_h - 2.0 - 2.0 * i as f64),
            Direction::Right,
        );
    }
    for (i, p) in sides[1].iter().enumerate() {
        push(
            &mut out,
            p,
            Pt::new(half_w + len, half_h - 2.0 - 2.0 * i as f64),
            Direction::Left,
        );
    }
    let start = |n: usize| -((n as f64 - 1.0) * 2.0) / 2.0;
    for (i, p) in sides[2].iter().enumerate() {
        push(
            &mut out,
            p,
            Pt::new((start(sides[2].len()) + 2.0 * i as f64).round(), half_h + len),
            Direction::Down,
        );
    }
    for (i, p) in sides[3].iter().enumerate() {
        push(
            &mut out,
            p,
            Pt::new((start(sides[3].len()) + 2.0 * i as f64).round(), -half_h - len),
            Direction::Up,
        );
    }
    Symbol {
        ir: IR_VERSION,
        name: name.to_owned(),
        reference: "U".into(),
        value: name.to_owned(),
        description: String::new(),
        units: vec![SymbolUnit {
            name: "A".into(),
            body: vec![Graphic::Rect {
                a: Pt::new(-half_w, -half_h),
                b: Pt::new(half_w, half_h),
                width: 0.2,
                fill: true,
            }],
            pins: out,
            alternate_body: None,
        }],
    }
}

fn two_pin(name: &str, reference: &str, body: Vec<Graphic>, t: PinType, names: (&str, &str)) -> Symbol {
    let pin = |number: &str, n: &str, y: f64, d| Pin {
        number: number.into(),
        name: n.into(),
        pin_type: t,
        at: Pt::new(0.0, y),
        direction: d,
        length: 1.0,
        hidden: false,
        alternates: vec![],
    };
    Symbol {
        ir: IR_VERSION,
        name: name.into(),
        reference: reference.into(),
        value: name.into(),
        description: String::new(),
        units: vec![SymbolUnit {
            name: "A".into(),
            body,
            pins: vec![
                pin("1", names.0, 3.0, Direction::Down),
                pin("2", names.1, -3.0, Direction::Up),
            ],
            alternate_body: None,
        }],
    }
}

/// A crystal between the pins 1 and the last one that is no ground, with the lid as `gnd` on the pads `lid`.
pub fn crystal(name: &str, ends: [&str; 2], lid: &[&str]) -> Symbol {
    let line = |a: (f64, f64), b: (f64, f64)| Graphic::Line {
        a: Pt::new(a.0, a.1),
        b: Pt::new(b.0, b.1),
        width: 0.2,
    };
    let body = vec![
        Graphic::Rect {
            a: Pt::new(-1.4, -0.5),
            b: Pt::new(1.4, 0.5),
            width: 0.2,
            fill: false,
        },
        line((-1.4, 1.0), (1.4, 1.0)),
        line((-1.4, -1.0), (1.4, -1.0)),
        line((0.0, 2.0), (0.0, 1.0)),
        line((0.0, -1.0), (0.0, -2.0)),
    ];
    let mut symbol = two_pin(name, "Y", body, PinType::Passive, ("a", "b"));
    let Some(unit) = symbol.units.first_mut() else {
        return symbol;
    };
    for (pin, number) in unit.pins.iter_mut().zip(ends) {
        pin.number = number.into();
    }
    if !lid.is_empty() {
        unit.body.push(line((2.0, 1.6), (2.0, -1.6)));
    }
    // At one place, which is how a symbol says that the pads are one.
    unit.pins.extend(lid.iter().map(|number| Pin {
        number: (*number).into(),
        name: "gnd".into(),
        pin_type: PinType::Passive,
        at: Pt::new(4.0, 1.0),
        direction: Direction::Left,
        length: 2.0,
        hidden: false,
        alternates: vec![],
    }));
    symbol
}
/// Standard symbols for parts whose pins follow from the category alone.
pub fn standard(kind: &str, name: &str) -> Option<Symbol> {
    let l = |a: (f64, f64), b: (f64, f64)| Graphic::Line {
        a: Pt::new(a.0, a.1),
        b: Pt::new(b.0, b.1),
        width: 0.2,
    };
    Some(match kind {
        "resistor" => two_pin(
            name,
            "R",
            vec![Graphic::Rect {
                a: Pt::new(-0.8, -2.0),
                b: Pt::new(0.8, 2.0),
                width: 0.2,
                fill: false,
            }],
            PinType::Passive,
            ("~", "~"),
        ),
        "capacitor" => two_pin(
            name,
            "C",
            vec![
                l((-1.6, 0.4), (1.6, 0.4)),
                l((-1.6, -0.4), (1.6, -0.4)),
                l((0.0, 2.0), (0.0, 0.4)),
                l((0.0, -0.4), (0.0, -2.0)),
            ],
            PinType::Passive,
            ("~", "~"),
        ),
        "inductor" => two_pin(
            name,
            "L",
            (0..4)
                .map(|i| {
                    let y = 2.0 - i as f64;
                    Graphic::Arc {
                        start: Pt::new(0.0, y),
                        mid: Pt::new(0.5, y - 0.5),
                        end: Pt::new(0.0, y - 1.0),
                        width: 0.2,
                    }
                })
                .collect(),
            PinType::Passive,
            ("1", "2"),
        ),
        "diode" | "led" => {
            let mut body = vec![
                Graphic::Poly {
                    points: vec![
                        Pt::new(-1.0, -0.8),
                        Pt::new(1.0, -0.8),
                        Pt::new(0.0, 0.8),
                        Pt::new(-1.0, -0.8),
                    ],
                    width: 0.2,
                    fill: kind == "led",
                },
                l((-1.0, 0.8), (1.0, 0.8)),
                l((0.0, 2.0), (0.0, -2.0)),
            ];
            if kind == "led" {
                body.push(l((1.2, 0.0), (2.0, 0.8)));
                body.push(l((1.2, -0.6), (2.0, 0.2)));
            }
            // Cathode (K) on top: current flows up through the symbol, anode at the bottom.
            two_pin(name, "D", body, PinType::Passive, ("K", "A"))
        }
        "npn" | "pnp" => {
            let pin = |number: &str, n: &str, at: Pt, d| Pin {
                number: number.into(),
                name: n.into(),
                pin_type: PinType::Passive,
                at,
                direction: d,
                length: 1.0,
                hidden: false,
                alternates: vec![],
            };
            Symbol {
                ir: IR_VERSION,
                name: name.into(),
                reference: "Q".into(),
                value: name.into(),
                description: String::new(),
                units: vec![SymbolUnit {
                    name: "A".into(),
                    body: vec![
                        Graphic::Circle {
                            center: Pt::new(0.8, 0.0),
                            radius: 2.2,
                            width: 0.2,
                            fill: false,
                        },
                        l((0.0, -1.2), (0.0, 1.2)),
                        l((0.0, 0.5), (2.0, 2.0)),
                        l((0.0, -0.5), (2.0, -2.0)),
                    ],
                    // SOT-23 BJT pinout: 1 base, 2 emitter, 3 collector.
                    pins: vec![
                        pin("1", "B", Pt::new(-2.0, 0.0), Direction::Right),
                        pin("2", "E", Pt::new(2.0, -3.0), Direction::Up),
                        pin("3", "C", Pt::new(2.0, 3.0), Direction::Down),
                    ],
                    alternate_body: None,
                }],
            }
        }
        _ => return None,
    })
}

/// The kind of standard symbol a category text implies.
pub fn standard_kind(category: &str) -> Option<&'static str> {
    let c = category.to_lowercase();
    Some(if c.contains("resistor") {
        "resistor"
    } else if c.contains("capacitor") {
        "capacitor"
    } else if c.contains("inductor") || c.contains("ferrite") {
        "inductor"
    } else if c.contains("light emitting") || c.contains("led") {
        "led"
    } else if c.contains("diode") || c.contains("rectifier") {
        "diode"
    } else if c.contains("pnp") {
        "pnp"
    } else if c.contains("npn") || c.contains("bipolar") {
        "npn"
    } else {
        return None;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lid_of_a_crystal_is_one_pin() {
        let s = crystal("X", ["1", "3"], &["2", "4"]);
        let named = |n: &str| -> Vec<String> {
            let pins = s.pins().filter(|p| p.name == n);
            pins.map(|p| p.number.clone()).collect()
        };
        assert_eq!(
            (named("a"), named("b"), named("gnd")),
            (vec!["1".into()], vec!["3".into()], vec!["2".into(), "4".into()])
        );
        let at: Vec<Pt> = s.pins().filter(|p| p.name == "gnd").map(|p| p.at).collect();
        assert_eq!(at[0], at[1]);
    }

    #[test]
    fn ldo_pins_go_by_meaning() {
        let rows: Vec<PinRow> = [
            ("1", "VIN"),
            ("2", "GND"),
            ("3", "EN"),
            ("4", "NC"),
            ("5", "VOUT"),
        ]
        .into_iter()
        .map(|(n, s)| PinRow {
            number: n.into(),
            name: s.into(),
            pin_type: PinType::Unspecified,
        })
        .collect();
        let s = ic("AP2112K-3.3", &rows);
        let pin = |n: &str| s.pins().find(|p| p.number == n).unwrap().clone();
        assert_eq!(pin("1").direction, Direction::Down);
        assert_eq!(pin("2").direction, Direction::Up);
        assert_eq!(pin("5").direction, Direction::Left);
        assert_eq!(pin("5").pin_type, PinType::PowerOut);
        assert_eq!(pin("3").direction, Direction::Right);
        assert!(standard("resistor", "10k").is_some());
        assert_eq!(standard_kind("Chip Resistor - Surface Mount"), Some("resistor"));
    }
}
