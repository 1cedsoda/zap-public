use std::time::Duration;

use serde_json::json;

use crate::sim::conformance::{cases, check, check_refusals};
use crate::sim::{
    Analysis, Axis, EngineId, Options, Probe, Quantity, Recorded, Recording, Request, Response, SCHEMA,
    Trace, key,
};

/// Written from the real engine by `ZAP_BLESS=1` and the test `sim` of `zap`.
const RECORDINGS: &str = include_str!("../../tests/fixtures/sim-conformance.json");
type Spoil<'a> = &'a dyn Fn(&mut Request);

fn engine(version: &str) -> EngineId {
    EngineId {
        name: "e".to_owned(),
        version: version.to_owned(),
        adapter: 1,
    }
}

#[test]
fn the_recorded_adapter_conforms() {
    let recordings: Vec<Recording> = serde_json::from_str(RECORDINGS).unwrap();
    let recorded = Recorded::new(recordings[0].response.engine.clone(), recordings).unwrap();
    let failures: Vec<String> = cases()
        .iter()
        .filter_map(|case| check(&recorded, case, Duration::ZERO).err())
        .chain(check_refusals(&recorded, Duration::ZERO).err())
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn the_key_depends_on_the_engine_and_every_part_of_the_request() {
    let request = cases().remove(0).request;
    let base = key(&engine("1"), &request).unwrap();
    assert_eq!(base, key(&engine("1"), &request.clone()).unwrap());
    assert_ne!(base, key(&engine("2"), &request).unwrap());
    let adapter = EngineId {
        adapter: 2,
        ..engine("1")
    };
    assert_ne!(base, key(&adapter, &request).unwrap());
    let mut seed = request.clone();
    seed.options.seed = 2;
    let mut models = request.clone();
    models.circuit.models.push(".model d d".to_owned());
    let mut probes = request;
    probes.probes.pop();
    for other in [seed, models, probes] {
        assert_ne!(base, key(&engine("1"), &other).unwrap());
    }
}

#[test]
fn the_contract_survives_json_exactly_and_refuses_other_versions() {
    for case in cases() {
        let text = serde_json::to_string(&case.request).unwrap();
        assert_eq!(
            Request::from_json(serde_json::from_str(&text).unwrap()).unwrap(),
            case.request
        );
    }
    let other = json!({"schema": SCHEMA + 1, "something": "new"});
    assert_eq!(
        Request::from_json(other.clone()).unwrap_err().code(),
        "sim.schema"
    );
    assert_eq!(Response::from_json(other).unwrap_err().code(), "sim.schema");
    assert_eq!(Request::from_json(json!({})).unwrap_err().code(), "sim.invalid");
    let mut unknown = serde_json::to_value(&cases()[0].request).unwrap();
    unknown["circuit"]["shell"] = json!("ls");
    assert_eq!(Request::from_json(unknown).unwrap_err().code(), "sim.invalid");
}

#[test]
fn requests_outside_the_contract_are_refused() {
    let valid = cases().remove(0).request;
    let changed = |change: &dyn Fn(&mut Request)| {
        let mut request = valid.clone();
        change(&mut request);
        request.validate().unwrap_err().detail()
    };
    let cases: [(Spoil, &str); 9] = [
        (&|r| r.circuit.ground = "earth".to_owned(), "ground node `earth`"),
        (&|r| r.probes.clear(), "no probes"),
        (&|r| r.probes = vec![Probe::voltage("GND")], "is ground"),
        (&|r| r.probes = vec![Probe::voltage("mid"); 2], "twice"),
        (
            &|r| r.circuit.elements[2].name = "v".to_owned(),
            "two elements are named `v`",
        ),
        (
            &|r| {
                r.circuit.elements[1].nodes.pop();
            },
            "1 nodes instead of 2",
        ),
        (
            &|r| {
                r.analysis = Analysis::DcSweep {
                    source: "r_top".to_owned(),
                    from: 0.0,
                    to: 1.0,
                    step: 0.1,
                };
            },
            "no independent source: `r_top`",
        ),
        (
            &|r| {
                r.analysis = Analysis::DcSweep {
                    source: "v".to_owned(),
                    from: 0.0,
                    to: 1.0,
                    step: -0.1,
                };
            },
            "does not lead",
        ),
        (
            &|r| {
                r.options = Options {
                    seed: 0,
                    ..Options::default()
                };
            },
            "seed",
        ),
    ];
    for (change, text) in cases {
        let detail = changed(change);
        assert!(detail.contains(text), "{detail} does not say {text}");
    }
}

#[test]
fn values_between_points_lie_on_a_line() {
    let probe = Probe::voltage("n");
    let response = |values: Vec<f64>| Response {
        schema: SCHEMA,
        engine: engine("1"),
        axis: Some(Axis {
            quantity: Quantity::Sweep,
            values,
        }),
        traces: vec![Trace {
            probe: Probe::voltage("n"),
            real: vec![10.0, 20.0, 40.0],
            imaginary: Vec::new(),
        }],
        notes: Vec::new(),
    };
    let up = response(vec![0.0, 1.0, 2.0]);
    assert_eq!(up.value_at(&probe, 1.5), Some((30.0, 0.0)));
    assert_eq!(up.value_at(&probe, 2.0), Some((40.0, 0.0)));
    assert_eq!(up.value_at(&probe, 2.1), None);
    assert_eq!(up.value_at(&Probe::voltage("m"), 1.0), None);
    let down = response(vec![2.0, 1.0, 0.0]);
    assert_eq!(down.value_at(&probe, 1.5), Some((15.0, 0.0)));
}
