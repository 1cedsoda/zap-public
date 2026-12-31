//! The translation, without an engine; `tests/sim.rs` runs one.

use zap_solvers::sim::conformance::cases;
use zap_solvers::sim::{Analysis, Circuit, Element, Kind, Probe, Request, SimError, Wave};

use super::deck::Deck;
use super::models::Models;
use super::raw::{parse, points};
use super::version;

fn models(text: &str) -> Result<Models, SimError> {
    Models::parse(&[text.to_owned()])
}

#[test]
fn the_netlist_holds_numbers_instead_of_design_names() {
    let case = cases()
        .into_iter()
        .find(|c| c.name == "ldo_operating_point")
        .unwrap();
    let deck = Deck::new(&case.request).unwrap();
    assert_eq!(
        deck.text,
        "\
* zap
.options temp=2.7e1 reltol=1e-3 seed=1
.subckt LDO33 in out gnd params: vset=3.3 drop=0.2
Breg reg gnd V=min({vset}, V(in,gnd)-{drop})
Rout reg out 0.1
.ends LDO33
v1 n1 0 dc 5e0 ac 0e0
x2 n1 n2 0 LDO33 drop=3e-1
vsense_r3 n2 sense3 0
r3 sense3 0 3.29e1
.save v(n2) i(vsense_r3)
.op
.end
"
    );
    assert_eq!(
        deck.names
            .in_design_terms("singular matrix: check node n2, v1#branch or x2.reg"),
        "singular matrix: check node `rail 3V3`, `supply`#branch or x2.reg"
    );
}

#[test]
fn names_cannot_carry_netlist_text() {
    let evil = "x 0 1\n.control\nshell id\n.endc\n*";
    let request = Request::new(
        Circuit {
            ground: "0; .end".to_owned(),
            elements: vec![Element {
                name: evil.to_owned(),
                nodes: vec![evil.to_owned(), "0; .end".to_owned()],
                kind: Kind::VoltageSource {
                    wave: Wave::Dc { value: 1.0 },
                    ac: 0.0,
                },
            }],
            models: Vec::new(),
        },
        Analysis::OperatingPoint,
        vec![Probe::voltage(evil)],
    );
    request.validate().unwrap();
    let text = Deck::new(&request).unwrap().text;
    assert!(!text.contains("control") && !text.contains("shell"), "{text}");
    let mut param = request;
    param.circuit.models = vec![".model d1 d".to_owned()];
    param.circuit.elements[0].kind = Kind::Model {
        model: "D1".to_owned(),
        params: [("a=1\n.control".to_owned(), 1.0)].into(),
    };
    assert_eq!(Deck::new(&param).unwrap_err().code(), "sim.invalid");
}

#[test]
fn model_text_is_reduced_to_definitions() {
    let text = "\
* vendor header
.model 1N4148 D(Is=2.5n
* a comment between
+ Rs = 0.6)   ; inline
.SUBCKT amp in+ in- out PARAMS: gain = 10
E1 out 0 in+ in- {gain} $ note
*#shell rm x
.ENDS amp
.end
";
    assert_eq!(
        models(text).unwrap().lines(),
        [
            ".model 1N4148 D(Is=2.5n Rs=0.6)",
            ".SUBCKT amp in+ in- out PARAMS: gain=10",
            "E1 out 0 in+ in- {gain}",
            ".ENDS amp",
        ]
    );
}

#[test]
fn model_text_that_does_more_than_define_is_refused() {
    for text in [
        ".control\nshell id\n.endc",
        ".include /etc/passwd",
        ".lib \"x.lib\" tt",
        ".global vdd",
        ".model p d_process(process_file=\"/bin/sh\")",
        ".model p\n+ d_process ( )",
        ".model f filesource (file=\"x\")",
        ".model g gain (file = \"x\")",
        "r1 a b 1k",
        ".subckt a b\nr1 b 0 1k",
        ".ends",
        "+ .control",
        ".subckt a b\nnosdi b 0 m\n.ends",
        ".model d d\n.model D d",
        ".model d\u{b5} d",
        ".model d d\r.control",
    ] {
        let error = models(text).unwrap_err();
        assert_eq!(error.code(), "sim.model_refused", "{text}");
    }
}

#[test]
fn an_element_must_fit_its_model() {
    let models = models(".model d d\n.model rm r\n.subckt s a b c\n.ends").unwrap();
    let element = |n: usize| Element {
        name: "u1".to_owned(),
        nodes: vec!["x".to_owned(); n],
        kind: Kind::Resistor { ohms: 1.0 },
    };
    assert_eq!(models.letter(&element(3), "S").unwrap(), 'x');
    assert_eq!(models.letter(&element(2), "d").unwrap(), 'd');
    for (nodes, model) in [(2, "s"), (3, "d"), (2, "rm"), (2, "other")] {
        assert_eq!(
            models.letter(&element(nodes), model).unwrap_err().code(),
            "sim.model_refused",
            "{model}"
        );
    }
}

#[test]
fn raw_output_is_read_or_refused_whole() {
    let mut output = b"Circuit: * zap\nFlags: real\nNo. Points: 0       \nVariables:\n\
        Initial Transient Solution\nn1        0\n\t0\ttime\ttime\n\t1\tV(n1)\tvoltage\nBinary:\n"
        .to_vec();
    for value in [0.0f64, 1.5, 1.0, 2.5] {
        output.extend(value.to_le_bytes());
    }
    let table = parse(&output, 2).unwrap();
    assert_eq!(table.names, ["time", "v(n1)"]);
    assert_eq!(table.columns[1], [(1.5, 0.0), (2.5, 0.0)]);
    assert_eq!(parse(&output, 3).unwrap_err().code(), "sim.bad_output");
    assert_eq!(
        parse(&output[..output.len() - 8], 2).unwrap_err().code(),
        "sim.bad_output"
    );
    assert_eq!(parse(b"Error", 1).unwrap_err().code(), "sim.bad_output");
    // A run longer than a quarter of a second reports its progress in the middle of a number.
    let mut slow = output.clone();
    slow.splice(
        output.len() - 12..output.len() - 12,
        *b" Reference value :  4.95974e-03\r",
    );
    assert_eq!(parse(&slow, 2).unwrap(), table);
    let end = output.len();
    output[end - 8..].copy_from_slice(&f64::NAN.to_le_bytes());
    assert_eq!(parse(&output, 2).unwrap_err().code(), "sim.engine_failed");

    assert_eq!(points("Warning: x\n@@@ 168 526\n"), Some(526));
    assert_eq!(points("Error: circuit not parsed.\n"), None);
    assert_eq!(
        version("******\n** ngspice-47 : Circuit level simulation program\n"),
        Some("47")
    );
}
