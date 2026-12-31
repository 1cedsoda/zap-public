//! What every [`Simulator`] must answer (docs 11, "Ports"): circuits with a solution in closed form, compared
//! with tolerances, and requests it must refuse.

use std::time::Duration;

use zap_base::num::math;

use crate::sim::{
    Analysis, Circuit, Element, Kind, Probe, Quantity, Request, Response, SCHEMA, Simulator, Wave,
};

/// A request with its solution.
#[derive(Clone, Debug)]
pub struct Case {
    pub name: &'static str,
    pub request: Request,
    pub expect: Vec<Expect>,
}

/// One value of the solution.
#[derive(Clone, Debug)]
pub struct Expect {
    pub probe: Probe,
    /// Where on the axis; any value for an operating point.
    pub x: f64,
    pub real: f64,
    pub imaginary: f64,
    /// The largest absolute error.
    pub tolerance: f64,
}

fn expect(probe: Probe, x: f64, real: f64, tolerance: f64) -> Expect {
    Expect {
        probe,
        x,
        real,
        imaginary: 0.0,
        tolerance,
    }
}

fn element(name: &str, nodes: &[&str], kind: Kind) -> Element {
    Element {
        name: name.to_owned(),
        nodes: nodes.iter().map(|n| (*n).to_owned()).collect(),
        kind,
    }
}

fn volts(wave: Wave) -> Kind {
    Kind::VoltageSource { wave, ac: 0.0 }
}

fn circuit(elements: Vec<Element>) -> Circuit {
    Circuit {
        ground: "GND".to_owned(),
        elements,
        models: Vec::new(),
    }
}

/// 1 kΩ and 1 µF behind `source`.
fn rc(source: Kind) -> Circuit {
    circuit(vec![
        element("src", &["in", "GND"], source),
        element("filter.r", &["in", "filter.out"], Kind::Resistor { ohms: 1e3 }),
        element(
            "filter.c",
            &["filter.out", "GND"],
            Kind::Capacitor { farads: 1e-6 },
        ),
    ])
}

/// A regulator as datasheets describe one: 3.3 V, or the input less 0.2 V of dropout, behind 100 mΩ.
const LDO: &str = "\
* behavioral regulator
.subckt LDO33 in out gnd params: vset=3.3 drop=0.2
Breg reg gnd V=min({vset}, V(in,gnd)-{drop})
Rout reg out 0.1
.ends LDO33
";

fn ldo(wave: Wave) -> Circuit {
    Circuit {
        models: vec![LDO.to_owned()],
        ..circuit(vec![
            element("supply", &["vin", "GND"], volts(wave)),
            element(
                "ldo",
                &["vin", "rail 3V3", "GND"],
                Kind::Model {
                    model: "LDO33".to_owned(),
                    params: [("drop".to_owned(), 0.3)].into(),
                },
            ),
            element("load", &["rail 3V3", "GND"], Kind::Resistor { ohms: 32.9 }),
        ])
    }
}

/// The circuits with their solutions.
pub fn cases() -> Vec<Case> {
    let out = || Probe::voltage("filter.out");
    let rail = || Probe::voltage("rail 3V3");
    // 1 kΩ · 1 µF.
    let tau = 1e-3;
    let step = Wave::Linear {
        points: vec![(0.0, 0.0), (1e-9, 1.0)],
    };
    let corner = 1.0 / (2.0 * core::f64::consts::PI * tau);
    vec![
        Case {
            name: "divider_operating_point",
            request: Request::new(
                circuit(vec![
                    element("v", &["in", "GND"], volts(Wave::Dc { value: 12.0 })),
                    element("r_top", &["in", "mid"], Kind::Resistor { ohms: 20e3 }),
                    element("r_bottom", &["mid", "GND"], Kind::Resistor { ohms: 10e3 }),
                ]),
                Analysis::OperatingPoint,
                vec![
                    Probe::voltage("mid"),
                    Probe::current("r_top"),
                    Probe::current("v"),
                ],
            ),
            expect: vec![
                expect(Probe::voltage("mid"), 0.0, 4.0, 1e-6),
                expect(Probe::current("r_top"), 0.0, 4e-4, 1e-9),
                expect(Probe::current("v"), 0.0, -4e-4, 1e-9),
            ],
        },
        Case {
            name: "controlled_sources",
            request: Request::new(
                circuit(vec![
                    element("v", &["in", "GND"], volts(Wave::Dc { value: 0.5 })),
                    element(
                        "e",
                        &["amp", "GND", "in", "GND"],
                        Kind::VoltageGain { gain: -4.0 },
                    ),
                    element("r_amp", &["amp", "GND"], Kind::Resistor { ohms: 1e3 }),
                    // Pulls its current out of `sunk`, so the voltage there is negative.
                    element(
                        "g",
                        &["sunk", "GND", "in", "GND"],
                        Kind::Transconductance { siemens: 2e-3 },
                    ),
                    element("r_sunk", &["sunk", "GND"], Kind::Resistor { ohms: 1e3 }),
                    element(
                        "i",
                        &["GND", "fed"],
                        Kind::CurrentSource {
                            wave: Wave::Dc { value: 1e-3 },
                            ac: 0.0,
                        },
                    ),
                    element("r_fed", &["fed", "GND"], Kind::Resistor { ohms: 1e3 }),
                ]),
                Analysis::OperatingPoint,
                vec![
                    Probe::voltage("amp"),
                    Probe::voltage("sunk"),
                    Probe::voltage("fed"),
                ],
            ),
            expect: vec![
                expect(Probe::voltage("amp"), 0.0, -2.0, 1e-6),
                expect(Probe::voltage("sunk"), 0.0, -1.0, 1e-6),
                expect(Probe::voltage("fed"), 0.0, 1.0, 1e-6),
            ],
        },
        Case {
            name: "rc_step",
            request: Request::new(
                rc(volts(step)),
                Analysis::Transient {
                    stop: 5.0 * tau,
                    max_step: tau / 50.0,
                },
                vec![out(), Probe::current("filter.c")],
            ),
            expect: [0.5, 1.0, 2.0, 4.5]
                .into_iter()
                .flat_map(|t| {
                    let left = math::exp(-t);
                    [
                        expect(out(), t * tau, 1.0 - left, 2e-3),
                        expect(Probe::current("filter.c"), t * tau, left * 1e-3, 2e-6),
                    ]
                })
                .collect(),
        },
        Case {
            name: "rl_pulse",
            request: Request::new(
                circuit(vec![
                    element(
                        "v",
                        &["in", "GND"],
                        volts(Wave::Pulse {
                            from: 1.0,
                            to: 2.0,
                            delay: 1e-4,
                            rise: 1e-9,
                            fall: 1e-9,
                            width: 1.0,
                            period: 2.0,
                        }),
                    ),
                    element("l", &["in", "out"], Kind::Inductor { henries: 1e-3 }),
                    element("r", &["out", "GND"], Kind::Resistor { ohms: 10.0 }),
                ]),
                Analysis::Transient {
                    stop: 5e-4,
                    max_step: 1e-6,
                },
                vec![Probe::current("l")],
            ),
            // It starts from the operating point, so a current flows from time 0 on; the time constant is 100 us.
            expect: vec![
                expect(Probe::current("l"), 0.0, 0.1, 1e-5),
                expect(Probe::current("l"), 1e-4, 0.1, 1e-5),
                expect(Probe::current("l"), 2e-4, 0.2 - 0.1 * math::exp(-1.0), 2e-4),
                expect(Probe::current("l"), 4e-4, 0.2 - 0.1 * math::exp(-3.0), 2e-4),
            ],
        },
        Case {
            name: "sine_source",
            request: Request::new(
                circuit(vec![
                    element(
                        "v",
                        &["in", "GND"],
                        volts(Wave::Sine {
                            offset: 1.0,
                            amplitude: 2.0,
                            hertz: 1e3,
                        }),
                    ),
                    element("r", &["in", "GND"], Kind::Resistor { ohms: 1e3 }),
                ]),
                Analysis::Transient {
                    stop: 1e-3,
                    max_step: 5e-6,
                },
                vec![Probe::voltage("in")],
            ),
            expect: vec![
                expect(Probe::voltage("in"), 0.0, 1.0, 1e-3),
                expect(Probe::voltage("in"), 2.5e-4, 3.0, 1e-3),
                expect(Probe::voltage("in"), 7.5e-4, -1.0, 1e-3),
            ],
        },
        Case {
            name: "rc_low_pass",
            request: Request::new(
                rc(Kind::VoltageSource {
                    wave: Wave::Dc { value: 0.0 },
                    ac: 1.0,
                }),
                Analysis::Ac {
                    from_hertz: corner / 100.0,
                    to_hertz: corner * 100.0,
                    points_per_decade: 20,
                },
                vec![out()],
            ),
            // 1 / (1 + j f/fc) at the first point, a decade below, at and a decade above the corner.
            expect: [0.01, 0.1, 1.0, 10.0]
                .into_iter()
                .map(|f: f64| Expect {
                    imaginary: -f / (1.0 + f * f),
                    ..expect(out(), corner * f, 1.0 / (1.0 + f * f), 1e-3)
                })
                .collect(),
        },
        Case {
            name: "ldo_operating_point",
            request: Request::new(
                ldo(Wave::Dc { value: 5.0 }),
                Analysis::OperatingPoint,
                vec![rail(), Probe::current("load")],
            ),
            // 3.3 V over 100 mΩ and 32.9 Ω.
            expect: vec![
                expect(rail(), 0.0, 3.29, 1e-5),
                expect(Probe::current("load"), 0.0, 0.1, 1e-6),
            ],
        },
        Case {
            name: "ldo_dropout_sweep",
            request: Request::new(
                ldo(Wave::Dc { value: 0.0 }),
                Analysis::DcSweep {
                    source: "supply".to_owned(),
                    from: 2.0,
                    to: 5.0,
                    step: 0.1,
                },
                vec![rail()],
            ),
            expect: [2.5, 3.0, 3.5, 4.0, 5.0]
                .into_iter()
                .map(|vin: f64| expect(rail(), vin, (vin - 0.3).min(3.3) * 32.9 / 33.0, 1e-4))
                .collect(),
        },
    ]
}

/// Runs `case` and says what is wrong with the answer.
pub fn check(simulator: &dyn Simulator, case: &Case, timeout: Duration) -> Result<Response, String> {
    let fail = |what: String| Err(format!("{}: {what}", case.name));
    let response = simulator
        .simulate(&case.request, timeout)
        .map_err(|e| format!("{}: {e} {}", case.name, e.detail()))?;
    if response.schema != SCHEMA {
        return fail(format!("schema {}", response.schema));
    }
    if simulator.engine().ok().as_ref() != Some(&response.engine) {
        return fail(format!("the answer is from {:?}", response.engine));
    }
    let quantity = match case.request.analysis {
        Analysis::OperatingPoint => None,
        Analysis::DcSweep { .. } => Some(Quantity::Sweep),
        Analysis::Ac { .. } => Some(Quantity::Frequency),
        Analysis::Transient { .. } => Some(Quantity::Time),
    };
    if response.axis.as_ref().map(|a| a.quantity) != quantity {
        return fail(format!("the axis is not {quantity:?}"));
    }
    let points = response.axis.as_ref().map_or(1, |a| a.values.len());
    if let Some(axis) = &response.axis
        && axis.values.windows(2).any(|w| w[0] > w[1])
    {
        return fail("the axis falls".to_owned());
    }
    if !response.traces.iter().map(|t| &t.probe).eq(&case.request.probes) {
        return fail("the traces are not those of the probes, in their order".to_owned());
    }
    let complex = matches!(case.request.analysis, Analysis::Ac { .. });
    for trace in &response.traces {
        let imaginary = if complex { points } else { 0 };
        if trace.real.len() != points || trace.imaginary.len() != imaginary {
            return fail(format!("{:?} does not have {points} values", trace.probe));
        }
    }
    for e in &case.expect {
        // The ends of an axis carry the engine's rounding.
        let x = match &response.axis {
            Some(axis) => match (axis.values.first(), axis.values.last()) {
                (Some(first), Some(last)) if (e.x - first).abs() <= 1e-9 * e.x.abs() => first.min(*last),
                (Some(first), Some(last)) if (e.x - last).abs() <= 1e-9 * e.x.abs() => last.max(*first),
                _ => e.x,
            },
            None => e.x,
        };
        let Some((real, imaginary)) = response.value_at(&e.probe, x) else {
            return fail(format!("{:?} has no value at {}", e.probe, e.x));
        };
        let error = math::hypot(real - e.real, imaginary - e.imaginary);
        if error.is_nan() || error > e.tolerance {
            return fail(format!(
                "{:?} at {} is {real} + {imaginary}i, expected {} + {}i within {}",
                e.probe, e.x, e.real, e.imaginary, e.tolerance
            ));
        }
    }
    Ok(response)
}

/// Checks that the simulator refuses requests outside the contract with `sim.invalid` or `sim.schema`
/// instead of guessing.
pub fn check_refusals(simulator: &dyn Simulator, timeout: Duration) -> Result<(), String> {
    let valid = Request::new(
        rc(volts(Wave::Dc { value: 1.0 })),
        Analysis::OperatingPoint,
        vec![Probe::voltage("in")],
    );
    let mut other_version = valid.clone();
    other_version.schema = SCHEMA + 1;
    let mut unknown_probe = valid.clone();
    unknown_probe.probes = vec![Probe::voltage("nowhere")];
    let mut not_finite = valid.clone();
    not_finite.circuit.elements[1].kind = Kind::Resistor { ohms: f64::NAN };
    let mut endless = valid;
    endless.analysis = Analysis::Transient {
        stop: 1.0,
        max_step: 1e-12,
    };
    for (name, request, code) in [
        ("another schema", other_version, "sim.schema"),
        ("an unknown probe", unknown_probe, "sim.invalid"),
        ("a value that is no number", not_finite, "sim.invalid"),
        ("too many points", endless, "sim.invalid"),
    ] {
        match simulator.simulate(&request, timeout) {
            Err(e) if e.code() == code => {}
            Err(e) => return Err(format!("{name}: {} instead of {code}", e.code())),
            Ok(_) => return Err(format!("{name}: answered instead of {code}")),
        }
    }
    Ok(())
}
