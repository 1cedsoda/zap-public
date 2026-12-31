use super::*;
use std::collections::BTreeMap;
use zs_model::Unit;
use zs_schema::get;

const VOUT: &str = "output_voltage.nominal";
const IOUT: &str = "output_current.recommended";
const DROPOUT: &str = "dropout_voltage.typical";
const VIN: &str = "supply_voltage.recommended";

#[derive(Clone)]
struct Part {
    id: &'static str,
    function: Option<&'static str>,
    outline: Option<&'static str>,
    pins: Option<Vec<(&'static str, &'static str)>>,
    values: BTreeMap<&'static str, Value>,
    /// The load its values are stated at.
    load: Option<f64>,
}

fn at_load(amperes: f64) -> Condition {
    Condition {
        name: "load_current".into(),
        value: Value::qty(amperes, Unit::Ampere),
    }
}

impl PartFacts for Part {
    fn id(&self) -> &str {
        self.id
    }
    fn category(&self) -> Option<&str> {
        Some("regulator")
    }
    fn function(&self) -> Option<&str> {
        self.function
    }
    fn property(&self, id: &str) -> Option<Stated> {
        Some(Stated {
            value: self.values.get(id)?.clone(),
            conditions: self.load.iter().map(|a| at_load(*a)).collect(),
        })
    }
    fn outline(&self) -> Option<&str> {
        self.outline
    }
    fn dimensions(&self) -> Vec<(String, Value)> {
        let pitch = if self.outline == Some("sot23-5") {
            0.95e-3
        } else {
            1.5e-3
        };
        vec![
            ("pitch".into(), Value::qty(pitch, Unit::Metre)),
            ("terminals".into(), Value::Int { value: 5 }),
        ]
    }
    fn pins(&self) -> Option<Vec<(String, String)>> {
        let own = |(a, b): &(&str, &str)| ((*a).to_owned(), (*b).to_owned());
        self.pins.as_ref().map(|p| p.iter().map(own).collect())
    }
}

fn volts(min: f64, max: f64) -> Value {
    Value::Range {
        min: Some(min),
        max: Some(max),
        unit: Unit::Volt,
    }
}

fn ldo(id: &'static str) -> Part {
    Part {
        id,
        function: Some("ldo"),
        outline: Some("sot23-5"),
        pins: Some(vec![("1", "IN"), ("2", "GND"), ("5", "OUT")]),
        values: [
            (VOUT, Value::qty(3.3, Unit::Volt)),
            (IOUT, Value::qty(0.6, Unit::Ampere)),
            (DROPOUT, Value::qty(0.25, Unit::Volt)),
            (VIN, volts(2.5, 6.0)),
        ]
        .into(),
        load: Some(0.6),
    }
}

fn run(candidates: &[Part]) -> Alternates {
    let refs: Vec<&dyn PartFacts> = candidates.iter().map(|p| p as &dyn PartFacts).collect();
    alternates(&ldo("original"), &refs, &Rule::all())
}

fn with(id: &'static str, property: &'static str, v: Value) -> Part {
    let mut p = ldo(id);
    p.values.insert(property, v);
    p
}

#[test]
fn better_is_listed_and_worse_is_rejected() {
    let r = run(&[
        with("weaker", IOUT, Value::qty(0.3, Unit::Ampere)),
        with("lower-dropout", DROPOUT, Value::qty(0.1, Unit::Volt)),
        with("narrow", VIN, volts(2.5, 5.5)),
        with("wide", VIN, volts(2.0, 12.0)),
        with("other-voltage", VOUT, Value::qty(5.0, Unit::Volt)),
        with("rounded", VOUT, Value::qty(3.31, Unit::Volt)),
    ]);
    let ids = |l: &[Alternate]| l.iter().map(|a| a.part.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&r.alternates), ["lower-dropout", "wide", "rounded"]);
    assert_eq!(ids(&r.rejected), ["narrow", "other-voltage", "weaker"]);
    assert!(r.alternates.iter().all(|a| a.grade == Grade::DropIn));
    assert_eq!(r.alternates[0].differences[0].verdict, Verdict::Better);
    assert!(r.alternates[2].differences.is_empty());
}

#[test]
fn another_outline_names_its_dimensions_and_another_pinout_its_pins() {
    let mut outline = ldo("outline");
    outline.outline = Some("sot89-5");
    let mut pinout = ldo("pinout");
    pinout.pins = Some(vec![("1", "GND"), ("2", "IN"), ("5", "OUT")]);
    let r = run(&[outline, pinout]);
    assert!(r.alternates.iter().all(|a| a.grade == Grade::BoardChange));
    let subjects = |id: &str| -> Vec<String> {
        let a = r.alternates.iter().find(|a| a.part == id).unwrap();
        a.differences.iter().map(|d| d.subject.clone()).collect()
    };
    // The terminal count is equal and not listed.
    assert_eq!(subjects("outline"), ["outline", "outline.pitch"]);
    assert_eq!(subjects("pinout"), ["pin 1", "pin 2"]);
}

#[test]
fn unknown_is_not_equal() {
    let mut silent = ldo("silent");
    silent.values.remove(IOUT);
    let mut no_pins = ldo("no-pins");
    no_pins.pins = None;
    let other_unit = with("unit", IOUT, Value::qty(1.0, Unit::Watt));
    let r = run(&[silent, no_pins, other_unit]);
    assert_eq!(r.alternates.len(), 3);
    assert!(r.alternates.iter().all(|a| a.grade == Grade::Unproven));
}

#[test]
fn a_better_value_under_another_condition_proves_nothing() {
    let mut light = with("light-load", DROPOUT, Value::qty(0.05, Unit::Volt));
    light.load = Some(0.01);
    let mut silent = with("no-load-stated", DROPOUT, Value::qty(0.05, Unit::Volt));
    silent.load = None;
    let r = run(&[light, silent]);
    assert_eq!(r.alternates.len(), 2);
    for a in &r.alternates {
        assert_eq!(a.grade, Grade::Unproven);
        assert_eq!(a.differences[0].verdict, Verdict::Unknown);
    }
}

#[test]
fn every_electrical_property_has_a_direction() {
    for def in REGISTRY.iter().filter(|d| d.basis.is_some()) {
        assert!(Rule::of(def).is_some(), "{}", def.id);
    }
    let direction = |id: &str| Rule::of(get(id).unwrap()).map(|r| r.direction);
    assert_eq!(
        direction("on_resistance.guaranteed"),
        Some(Direction::LowerIsBetter)
    );
    assert_eq!(
        direction("collector_emitter_voltage.abs_max"),
        Some(Direction::HigherIsBetter)
    );
    assert_eq!(direction("tolerance.nominal"), Some(Direction::Within));
    assert_eq!(direction("resistance.nominal"), Some(Direction::Equal));
    assert_eq!(direction("manufacturer"), None);
}

#[test]
fn another_function_or_an_unknown_one_is_no_alternate() {
    let mut buck = ldo("buck");
    buck.function = Some("buck");
    let r = run(&[buck, ldo("original")]);
    assert!(r.alternates.is_empty() && r.rejected.is_empty());
    let mut unknown = ldo("original");
    unknown.function = None;
    let r = alternates(&unknown, &[&ldo("same")], &Rule::all());
    assert!(r.alternates.is_empty());
}
