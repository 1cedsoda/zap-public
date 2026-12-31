use crate::field::{Origin, ValueSet};
use crate::{ComponentDef, Design, FieldDecl, InterfaceDef, Path, PortType};
use zap_base::diag::{FileId, Span};
use zap_base::num::{Interval, Limits};
use zap_base::units::Dim;

use crate::resolve::{Cause, DEFAULT_BUDGET, FieldId, Network, Outcome, Relation};

const VOLT: Dim = Dim::VOLTAGE;
const OHM: Dim = Dim::RESISTANCE;
const AMPERE: Dim = Dim::CURRENT;
const WATT: Dim = Dim::POWER;

fn point(dim: Dim, x: f64) -> ValueSet {
    ValueSet::quantity(dim, Interval::point(x))
}

fn between(dim: Dim, lo: f64, hi: f64) -> ValueSet {
    ValueSet::quantity(dim, Interval::new(lo, hi))
}

fn at_least(dim: Dim, lo: f64) -> ValueSet {
    ValueSet::quantity(dim, Interval::at_least(lo))
}

fn at_most(dim: Dim, hi: f64) -> ValueSet {
    ValueSet::quantity(dim, Interval::at_most(hi))
}

fn at(start: u32) -> Span {
    Span::new(FileId(0), start, start + 1)
}

fn stated(start: u32) -> Origin {
    Origin::stated(at(start))
}

fn interval(network: &Network, id: FieldId) -> Interval {
    network
        .value(id)
        .and_then(ValueSet::hull)
        .expect("a quantity")
        .enclosure()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

fn assert_between(network: &Network, id: FieldId, lo: f64, hi: f64) {
    let iv = interval(network, id);
    assert!(
        near(iv.lo(), lo) && near(iv.hi(), hi),
        "{} is {} .. {}, expected {lo} .. {hi}",
        network.name(id).unwrap_or_default(),
        iv.lo(),
        iv.hi()
    );
}

struct Divider {
    network: Network,
    vin: FieldId,
    vout: FieldId,
    r_hi: FieldId,
    r_lo: FieldId,
}

/// A voltage divider in the form a library writes it: the ratio form narrows the output from the parts,
/// the current form narrows a part from the voltages. Both hold, so both are stated.
fn divider() -> Divider {
    let mut n = Network::new();
    let vin = n.add_field("vin", ValueSet::quantity_any(VOLT)).expect("field");
    let vout = n.add_field("vout", at_least(VOLT, 0.0)).expect("field");
    let r_hi = n.add_field("r_hi", at_least(OHM, 0.0)).expect("field");
    let r_lo = n.add_field("r_lo", at_least(OHM, 0.0)).expect("field");
    let total = n.add_field("total", at_least(OHM, 0.0)).expect("field");
    let ratio = n
        .add_field("ratio", ValueSet::quantity_any(Dim::NONE))
        .expect("field");
    let v_hi = n.add_field("v_hi", ValueSet::quantity_any(VOLT)).expect("field");
    let i = n.add_field("i", ValueSet::quantity_any(AMPERE)).expect("field");
    n.relate(Relation::sum(total, [r_hi, r_lo]), at(10))
        .expect("relation");
    n.relate(Relation::quotient(ratio, r_lo, total), at(11))
        .expect("relation");
    n.relate(Relation::product(vout, [vin, ratio]), at(12))
        .expect("relation");
    n.relate(Relation::difference(v_hi, vin, vout), at(13))
        .expect("relation");
    n.relate(Relation::quotient(i, v_hi, r_hi), at(14))
        .expect("relation");
    n.relate(Relation::quotient(i, vout, r_lo), at(15))
        .expect("relation");
    Divider {
        network: n,
        vin,
        vout,
        r_hi,
        r_lo,
    }
}

#[test]
fn divider_narrows_the_output_from_the_parts() {
    let mut d = divider();
    d.network.must(d.vin, point(VOLT, 5.0), stated(1)).expect("must");
    d.network.must(d.r_hi, point(OHM, 10e3), stated(2)).expect("must");
    d.network.must(d.r_lo, point(OHM, 10e3), stated(3)).expect("must");
    let resolution = d.network.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Fixpoint);
    assert_between(&d.network, d.vout, 2.5, 2.5);
}

#[test]
fn divider_narrows_a_part_from_the_voltages() {
    let mut d = divider();
    d.network.must(d.vin, point(VOLT, 5.0), stated(1)).expect("must");
    d.network.must(d.vout, point(VOLT, 2.5), stated(2)).expect("must");
    d.network.must(d.r_hi, point(OHM, 10e3), stated(3)).expect("must");
    let resolution = d.network.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Fixpoint);
    assert_between(&d.network, d.r_lo, 10e3, 10e3);
    let event = resolution
        .latest(d.r_lo)
        .and_then(|e| resolution.event(e))
        .expect("r_lo was narrowed");
    assert!(!event.inputs.is_empty());
}

#[test]
fn ldo_block() {
    let mut n = Network::new();
    let vin = n
        .add_field("ldo.vin", ValueSet::quantity_any(VOLT))
        .expect("field");
    let vout = n
        .add_field("ldo.vout", ValueSet::quantity_any(VOLT))
        .expect("field");
    let dropout = n.add_field("ldo.dropout", at_least(VOLT, 0.0)).expect("field");
    let headroom = n
        .add_field("ldo.headroom", ValueSet::quantity_any(VOLT))
        .expect("field");
    let i_out = n.add_field("ldo.i_out", at_least(AMPERE, 0.0)).expect("field");
    let i_q = n.add_field("ldo.i_q", at_least(AMPERE, 0.0)).expect("field");
    let i_in = n.add_field("ldo.i_in", at_least(AMPERE, 0.0)).expect("field");
    let p = n.add_field("ldo.p", at_least(WATT, 0.0)).expect("field");
    n.relate(Relation::difference(headroom, vin, vout), at(10))
        .expect("relation");
    n.relate(Relation::ge(headroom, dropout), at(11))
        .expect("relation");
    n.relate(Relation::sum(i_in, [i_out, i_q]), at(12))
        .expect("relation");
    n.relate(Relation::product(p, [headroom, i_out]), at(13))
        .expect("relation");
    n.must(vin, between(VOLT, 3.0, 5.5), stated(1)).expect("must");
    n.must(vout, between(VOLT, 3.234, 3.366), stated(2))
        .expect("must");
    n.must(dropout, point(VOLT, 0.3), stated(3)).expect("must");
    n.must(i_out, at_most(AMPERE, 0.5), stated(4)).expect("must");
    n.must(i_q, point(AMPERE, 50e-6), stated(5)).expect("must");

    let resolution = n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Fixpoint);
    // The input must exceed the lowest output by the dropout.
    assert_between(&n, vin, 3.534, 5.5);
    assert_between(&n, headroom, 0.3, 5.5 - 3.234);
    assert_between(&n, i_in, 50e-6, 0.5 + 50e-6);
    assert_between(&n, p, 0.0, (5.5 - 3.234) * 0.5);
}

/// `u3.io` sits on a 5 V rail but tolerates at most its supply plus 0.3 V.
#[test]
fn contradiction_comes_with_its_derivation() {
    let mut n = Network::new();
    let rail = n
        .add_field("rail.voltage", ValueSet::quantity_any(VOLT))
        .expect("field");
    let supply = n
        .add_field("u3.supply", ValueSet::quantity_any(VOLT))
        .expect("field");
    let io = n.add_field("u3.io", ValueSet::quantity_any(VOLT)).expect("field");
    let io_max = n
        .add_field("u3.io_max", ValueSet::quantity_any(VOLT))
        .expect("field");
    n.must(rail, between(VOLT, 4.75, 5.25), stated(1)).expect("must");
    n.must(supply, between(VOLT, 3.0, 3.6), stated(2)).expect("must");
    n.relate(Relation::equal(io, rail), at(3)).expect("relation");
    n.relate(Relation::le(io, io_max), at(4)).expect("relation");
    n.relate(
        Relation::linear(io_max, [(1, supply)], Interval::point(0.3)),
        at(5),
    )
    .expect("relation");

    let resolution = n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Contradiction(io_max));
    let [diagnostic] = resolution.diagnostics.as_slice() else {
        panic!("one diagnostic")
    };
    assert_eq!(diagnostic.code.0, "resolve.contradiction");
    assert_eq!(diagnostic.path.as_deref(), Some("u3.io_max"));
    assert_eq!(diagnostic.span, at(5));
    let trace: Vec<&str> = diagnostic.trace.iter().map(|l| l.message.as_str()).collect();
    assert_eq!(trace.len(), 5, "{trace:#?}");
    assert!(trace[0].starts_with("`rail.voltage` is 5V ± 5%"), "{trace:#?}");
    assert!(trace[1].starts_with("`u3.supply` is 3V .. 3.6V"), "{trace:#?}");
    assert!(trace[2].contains("by `u3.io` = `rail.voltage`"), "{trace:#?}");
    assert!(trace[3].contains("by `u3.io` <= `u3.io_max`"), "{trace:#?}");
    assert!(
        trace[4].starts_with("`u3.io_max` narrowed to empty"),
        "{trace:#?}"
    );
    assert_eq!(diagnostic.labels.len(), 2);
}

#[test]
fn a_stated_contradiction_is_found_before_propagation() {
    let mut n = Network::new();
    let x = n.add_field("x", ValueSet::quantity_any(VOLT)).expect("field");
    n.must(x, at_least(VOLT, 2.0), stated(1)).expect("must");
    n.must(x, at_most(VOLT, 1.0), stated(2)).expect("must");
    let resolution = n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Contradiction(x));
    assert_eq!(resolution.steps, 0);
    assert_eq!(resolution.diagnostics[0].labels.len(), 2);
}

#[test]
fn symbol_identity() {
    let mut n = Network::new();
    let x = n.add_field("x", ValueSet::quantity_any(VOLT)).expect("field");
    let zero = n.add_field("zero", ValueSet::quantity_any(VOLT)).expect("field");
    let one = n
        .add_field("one", ValueSet::quantity_any(Dim::NONE))
        .expect("field");
    n.must(x, between(VOLT, 1.0, 5.0), stated(1)).expect("must");
    n.relate(Relation::difference(zero, x, x), at(2))
        .expect("relation");
    n.relate(Relation::quotient(one, x, x), at(3)).expect("relation");
    n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_between(&n, zero, 0.0, 0.0);
    assert_between(&n, one, 1.0, 1.0);
}

#[test]
fn min_max_and_membership() {
    let mut n = Network::new();
    let a = n.add_field("a", ValueSet::quantity_any(VOLT)).expect("field");
    let b = n.add_field("b", ValueSet::quantity_any(VOLT)).expect("field");
    let low = n.add_field("low", ValueSet::quantity_any(VOLT)).expect("field");
    let high = n.add_field("high", ValueSet::quantity_any(VOLT)).expect("field");
    let mode = n
        .add_field("mode", ValueSet::atoms(["Fast", "Slow", "Off"]))
        .expect("field");
    let allowed = n
        .add_field("allowed", ValueSet::atoms(["Fast", "Slow", "Off"]))
        .expect("field");
    n.must(a, between(VOLT, 1.0, 4.0), stated(1)).expect("must");
    n.must(b, between(VOLT, 2.0, 3.0), stated(2)).expect("must");
    n.must(allowed, ValueSet::atoms(["Slow", "Off"]), stated(3))
        .expect("must");
    n.relate(Relation::min(low, [a, b]), at(4)).expect("relation");
    n.relate(Relation::max(high, [a, b]), at(5)).expect("relation");
    n.relate(Relation::member(mode, allowed), at(6))
        .expect("relation");
    n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_between(&n, low, 1.0, 3.0);
    assert_between(&n, high, 2.0, 4.0);
    assert_eq!(n.value(mode), Some(&ValueSet::atoms(["Off", "Slow"])));
    assert_eq!(n.value(allowed), Some(&ValueSet::atoms(["Off", "Slow"])));
}

#[test]
fn an_exhausted_budget_could_not_decide() {
    let mut d = divider();
    d.network.must(d.vin, point(VOLT, 5.0), stated(1)).expect("must");
    d.network.must(d.vout, point(VOLT, 2.5), stated(2)).expect("must");
    d.network.must(d.r_hi, point(OHM, 10e3), stated(3)).expect("must");
    let resolution = d.network.propagate(3).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Undecided);
    assert_eq!(resolution.steps, 3);
    assert_eq!(resolution.diagnostics[0].code.0, "resolve.undecided");
    assert!(!resolution.diagnostics[0].labels.is_empty());
}

/// The divider of [`divider`], built from a fixed description in any order of fields, relations and
/// statements: the result may depend on names and structure only.
mod order {
    use proptest::prelude::*;

    use super::*;

    const FIELDS: [(&str, Dim); 8] = [
        ("vin", VOLT),
        ("vout", VOLT),
        ("r_hi", OHM),
        ("r_lo", OHM),
        ("total", OHM),
        ("ratio", Dim::NONE),
        ("v_hi", VOLT),
        ("i", AMPERE),
    ];

    fn relation(index: usize, id: &dyn Fn(&str) -> FieldId) -> Relation {
        match index {
            0 => Relation::sum(id("total"), [id("r_hi"), id("r_lo")]),
            1 => Relation::quotient(id("ratio"), id("r_lo"), id("total")),
            2 => Relation::product(id("vout"), [id("vin"), id("ratio")]),
            3 => Relation::difference(id("v_hi"), id("vin"), id("vout")),
            4 => Relation::quotient(id("i"), id("v_hi"), id("r_hi")),
            _ => Relation::quotient(id("i"), id("vout"), id("r_lo")),
        }
    }

    fn statement(index: usize) -> (&'static str, ValueSet) {
        match index {
            0 => ("vin", between(VOLT, 4.75, 5.25)),
            1 => ("r_hi", between(OHM, 9.9e3, 10.1e3)),
            2 => ("r_lo", between(OHM, 4.95e3, 5.05e3)),
            _ => ("i", at_most(AMPERE, 0.3e-3)),
        }
    }

    type Summary = (Option<String>, u64, Vec<(String, ValueSet)>);

    fn run(fields: &[usize], relations: &[usize], statements: &[usize]) -> Summary {
        let mut n = Network::new();
        for &f in fields {
            let (name, dim) = FIELDS[f];
            n.add_field(name, ValueSet::quantity_any(dim)).expect("field");
        }
        for &s in statements {
            let (name, set) = statement(s);
            let id = n.id(name).expect("field");
            n.must(id, set, stated(u32::try_from(s).expect("small")))
                .expect("must");
        }
        for &r in relations {
            let relation = relation(r, &|name| n.id(name).expect("field"));
            n.relate(relation, at(10 + u32::try_from(r).expect("small")))
                .expect("relation");
        }
        let resolution = n.propagate(DEFAULT_BUDGET).expect("propagate");
        let contradiction = match resolution.outcome {
            Outcome::Contradiction(f) => n.name(f).map(str::to_owned),
            _ => None,
        };
        let mut values: Vec<(String, ValueSet)> = FIELDS
            .iter()
            .map(|(name, _)| {
                let set = n.value(n.id(name).expect("field")).expect("value");
                ((*name).to_owned(), set.clone())
            })
            .collect();
        values.sort_by(|a, b| a.0.cmp(&b.0));
        (contradiction, resolution.steps, values)
    }

    fn shuffled(n: usize) -> impl Strategy<Value = Vec<usize>> {
        Just((0..n).collect::<Vec<usize>>()).prop_shuffle()
    }

    proptest! {
        /// The old test built the same network twice in one order and could not fail; the cut-off for tiny
        /// narrowings made the last bits depend on the order relations were added in.
        #[test]
        fn propagation_is_independent_of_insertion_order(
            fields in shuffled(8), relations in shuffled(6), statements in shuffled(4),
        ) {
            let canonical = run(&[0, 1, 2, 3, 4, 5, 6, 7], &[0, 1, 2, 3, 4, 5], &[0, 1, 2, 3]);
            prop_assert_eq!(run(&fields, &relations, &statements), canonical);
        }
    }
}

#[test]
fn relate_checks_dimensions_and_kinds() {
    let mut n = Network::new();
    let v = n.add_field("v", ValueSet::quantity_any(VOLT)).expect("field");
    let w = n.add_field("w", ValueSet::quantity_any(VOLT)).expect("field");
    let a = n.add_field("a", ValueSet::quantity_any(AMPERE)).expect("field");
    let r = n.add_field("r", ValueSet::quantity_any(OHM)).expect("field");
    let p = n.add_field("p", ValueSet::quantity_any(WATT)).expect("field");
    let mode = n.add_field("mode", ValueSet::atoms(["A", "B"])).expect("field");
    let code = |result: Result<crate::resolve::RelationId, crate::resolve::ResolveError>| {
        result.map(|_| ()).map_err(|e| e.code())
    };

    assert_eq!(
        code(n.relate(Relation::sum(v, [w, a]), at(1))),
        Err("resolve.dimension_mismatch")
    );
    assert_eq!(
        code(n.relate(Relation::le(v, a), at(2))),
        Err("resolve.dimension_mismatch")
    );
    assert_eq!(
        code(n.relate(Relation::product(v, [w, a]), at(3))),
        Err("resolve.dimension_mismatch")
    );
    assert_eq!(
        code(n.relate(Relation::equal(v, a), at(4))),
        Err("resolve.dimension_mismatch")
    );
    assert_eq!(
        code(n.relate(Relation::equal(v, mode), at(5))),
        Err("resolve.kind_mismatch")
    );
    assert_eq!(
        code(n.relate(Relation::sum(v, [mode]), at(6))),
        Err("resolve.not_numeric")
    );
    assert_eq!(
        code(n.relate(
            Relation::linear(v, [(i32::MAX, w), (i32::MAX, w)], Interval::point(0.0)),
            at(7)
        )),
        Err("resolve.coefficient_overflow")
    );

    assert_eq!(code(n.relate(Relation::product(p, [v, a]), at(8))), Ok(()));
    assert_eq!(code(n.relate(Relation::quotient(a, v, r), at(9))), Ok(()));
    assert_eq!(
        code(n.relate(
            Relation::scale_by(a, Interval::point(1e-3), Dim::CONDUCTANCE, v),
            at(10)
        )),
        Ok(())
    );
    assert_eq!(
        code(n.relate(Relation::scale(a, Interval::point(2.0), v), at(11))),
        Err("resolve.dimension_mismatch")
    );
}

#[test]
fn every_empty_field_is_reported_before_propagation() {
    let mut n = Network::new();
    for name in ["x", "y"] {
        let id = n.add_field(name, ValueSet::quantity_any(VOLT)).expect("field");
        n.must(id, at_least(VOLT, 2.0), stated(1)).expect("must");
        n.must(id, at_most(VOLT, 1.0), stated(2)).expect("must");
    }
    let resolution = n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Contradiction(FieldId(0)));
    let paths: Vec<Option<&str>> = resolution.diagnostics.iter().map(|d| d.path.as_deref()).collect();
    assert_eq!(paths, [Some("x"), Some("y")]);
    assert_eq!(
        resolution.diagnostics[0].arg("field"),
        Some(&zap_base::diag::Value::path("x"))
    );
}

#[test]
fn a_second_propagation_does_not_call_derived_bounds_stated() {
    let mut d = divider();
    d.network.must(d.vin, point(VOLT, 5.0), stated(1)).expect("must");
    d.network.must(d.r_hi, point(OHM, 10e3), stated(2)).expect("must");
    d.network.must(d.r_lo, point(OHM, 10e3), stated(3)).expect("must");
    d.network.propagate(DEFAULT_BUDGET).expect("first");
    let second = d.network.propagate(DEFAULT_BUDGET).expect("second");
    for event in &second.events {
        if let Cause::Stated(origins) = &event.cause {
            assert!(
                origins
                    .iter()
                    .all(|o| o.kind != crate::field::OriginKind::Derived),
                "a derived bound reported as stated: {origins:?}"
            );
        }
    }
    let vout_events: Vec<&crate::resolve::Event> =
        second.events.iter().filter(|e| e.field == d.vout).collect();
    assert!(vout_events.iter().any(|e| matches!(e.cause, Cause::Earlier(_))));
}

#[test]
fn fields_of_connected_interfaces_are_equal() {
    let mut design = Design::new();
    design
        .define_interface(
            InterfaceDef::new("Power")
                .net("vcc")
                .net("gnd")
                .field("voltage", FieldDecl::new(ValueSet::quantity_any(VOLT))),
        )
        .expect("Power");
    design
        .define_component(
            ComponentDef::new("Ldo")
                .part()
                .port("vin", PortType::interface("Power")),
        )
        .expect("Ldo");
    design
        .define_component(ComponentDef::new("Top").port("usb", PortType::interface("Power")))
        .expect("Top");
    design.instantiate(Path::root(), "Top", at(0)).expect("top");
    design
        .instantiate(Path::root().child("u1"), "Ldo", at(1))
        .expect("u1");
    let usb_voltage = Path::root().child("usb").child("voltage");
    design
        .must(&usb_voltage, between(VOLT, 4.5, 5.5), stated(2))
        .expect("must");
    design
        .connect(
            Path::root().child("usb"),
            Path::root().child("u1").child("vin"),
            at(3),
        )
        .expect("connect");

    let mut n = Network::from_design(&design).expect("network");
    let resolution = n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Fixpoint);
    let vin = n.id("u1.vin.voltage").expect("field");
    assert_between(&n, vin, 4.5, 5.5);
}

mod soundness {
    use proptest::prelude::*;

    use super::*;

    fn bounds() -> impl Strategy<Value = (f64, f64)> {
        (-20i32..20, 0i32..20).prop_map(|(lo, width)| (f64::from(lo), f64::from(lo + width)))
    }

    proptest! {
        /// Propagation never removes a solution: every point that satisfies all statements and relations
        /// is still inside every narrowed set.
        #[test]
        fn narrowing_keeps_every_solution(
            x in bounds(), y in bounds(), z in bounds(), a in 0.0f64..1.0, b in 0.0f64..1.0,
        ) {
            let mut n = Network::new();
            let fx = n.add_field("x", ValueSet::quantity_any(VOLT)).expect("field");
            let fy = n.add_field("y", ValueSet::quantity_any(VOLT)).expect("field");
            let fz = n.add_field("z", ValueSet::quantity_any(VOLT)).expect("field");
            let fp = n.add_field("p", ValueSet::quantity_any(VOLT.mul(VOLT))).expect("field");
            n.must(fx, between(VOLT, x.0, x.1), stated(1)).expect("must");
            n.must(fy, between(VOLT, y.0, y.1), stated(2)).expect("must");
            n.must(fz, between(VOLT, z.0, z.1), stated(3)).expect("must");
            n.relate(Relation::sum(fz, [fx, fy]), at(4)).expect("relation");
            n.relate(Relation::product(fp, [fx, fy]), at(5)).expect("relation");
            n.relate(Relation::le(fx, fy), at(6)).expect("relation");
            n.propagate(DEFAULT_BUDGET).expect("propagate");

            let px = x.0 + a * (x.1 - x.0);
            let py = y.0 + b * (y.1 - y.0);
            let pz = px + py;
            let solution = pz >= z.0 && pz <= z.1 && px <= py;
            if solution {
                for (field, value) in [(fx, px), (fy, py), (fz, pz), (fp, px * py)] {
                    let set = n.value(field).expect("value");
                    prop_assert!(set.hull().is_some_and(|iv| iv.contains(value)), "{} lost {value}: {set}", n.name(field).unwrap_or_default());
                }
            }
        }
    }
}

/// Soundness beyond integer sums and products: coefficients other than ±1, an offset, a quotient whose
/// divisor may contain zero, `min` and `max`, and bounds that are not integers.
mod soundness_wide {
    use proptest::prelude::*;

    use super::*;

    fn bounds() -> impl Strategy<Value = (f64, f64)> {
        (-2000i32..2000, 1i32..2000)
            .prop_map(|(lo, width)| (f64::from(lo) / 100.0, f64::from(lo + width) / 100.0))
    }

    proptest! {
        #[test]
        fn narrowing_keeps_every_solution(
            a in bounds(), b in bounds(), z in bounds(), s in 0.01f64..0.99, t in 0.01f64..0.99,
        ) {
            let mut n = Network::new();
            let fa = n.add_field("a", ValueSet::quantity_any(VOLT)).expect("field");
            let fb = n.add_field("b", ValueSet::quantity_any(VOLT)).expect("field");
            let fz = n.add_field("z", ValueSet::quantity_any(VOLT)).expect("field");
            let fq = n.add_field("q", ValueSet::quantity_any(Dim::NONE)).expect("field");
            let flo = n.add_field("lo", ValueSet::quantity_any(VOLT)).expect("field");
            let fhi = n.add_field("hi", ValueSet::quantity_any(VOLT)).expect("field");
            n.must(fa, between(VOLT, a.0, a.1), stated(1)).expect("must");
            n.must(fb, between(VOLT, b.0, b.1), stated(2)).expect("must");
            n.must(fz, between(VOLT, z.0, z.1), stated(3)).expect("must");
            n.relate(Relation::linear(fz, [(3, fa), (-2, fb)], Interval::point(0.1)), at(4)).expect("relation");
            n.relate(Relation::quotient(fq, fa, fb), at(5)).expect("relation");
            n.relate(Relation::min(flo, [fa, fb]), at(6)).expect("relation");
            n.relate(Relation::max(fhi, [fa, fb]), at(7)).expect("relation");
            n.propagate(DEFAULT_BUDGET).expect("propagate");

            let pa = a.0 + s * (a.1 - a.0);
            let pb = b.0 + t * (b.1 - b.0);
            let pz = 3.0 * pa - 2.0 * pb + 0.1;
            let margin = 1e-9 * (1.0 + pz.abs());
            if pz > z.0 + margin && pz < z.1 - margin {
                let mut points = vec![(fa, pa), (fb, pb), (fz, pz), (flo, pa.min(pb)), (fhi, pa.max(pb))];
                if pb.abs() > 1e-6 {
                    points.push((fq, pa / pb));
                }
                for (field, value) in points {
                    let set = n.value(field).expect("value");
                    let iv = set.hull().expect("quantity").enclosure();
                    let slack = 1e-9 * (1.0 + value.abs());
                    prop_assert!(
                        iv.lo() <= value + slack && value - slack <= iv.hi(),
                        "{} lost {value}: {set}",
                        n.name(field).unwrap_or_default()
                    );
                }
            }
        }
    }
}

#[test]
fn a_square_narrows_forward_and_its_linear_partner_backward() {
    let build = || {
        let mut n = Network::new();
        let p = n.add_field("p", ValueSet::quantity_any(WATT)).expect("field");
        let i = n.add_field("i", ValueSet::quantity_any(AMPERE)).expect("field");
        let r = n.add_field("r", ValueSet::quantity_any(OHM)).expect("field");
        n.relate(
            Relation::monomial(p, [(2, i), (1, r)], Interval::point(1.0)),
            at(1),
        )
        .expect("relation");
        (n, p, i, r)
    };
    let (mut n, p, i, r) = build();
    n.must(i, point(AMPERE, 2.0), stated(2)).expect("must");
    n.must(r, point(OHM, 3.0), stated(3)).expect("must");
    n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_between(&n, p, 12.0, 12.0);

    let (mut n, p, i, r) = build();
    n.must(p, point(WATT, 12.0), stated(2)).expect("must");
    n.must(i, point(AMPERE, 2.0), stated(3)).expect("must");
    n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_between(&n, r, 3.0, 3.0);
}

#[test]
fn a_relation_evaluated_early_runs_again_when_its_input_narrows() {
    let mut n = Network::new();
    let a = n.add_field("a", ValueSet::quantity_any(VOLT)).expect("field");
    let b = n.add_field("b", ValueSet::quantity_any(VOLT)).expect("field");
    let c = n.add_field("c", ValueSet::quantity_any(VOLT)).expect("field");
    let d = n.add_field("d", ValueSet::quantity_any(VOLT)).expect("field");
    n.must(c, point(VOLT, 1.0), stated(1)).expect("must");
    n.must(d, point(VOLT, 2.0), stated(2)).expect("must");
    // `=` sorts before `sum`, so it runs first while `b` is still open.
    n.relate(Relation::equal(a, b), at(3)).expect("relation");
    n.relate(Relation::sum(b, [c, d]), at(4)).expect("relation");
    let resolution = n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Fixpoint);
    assert_between(&n, a, 3.0, 3.0);
}

#[test]
fn a_small_narrowing_counts_when_it_is_exact() {
    let narrowed = |below: Limits| {
        let mut n = Network::new();
        let x = n.add_field("x", ValueSet::quantity_any(VOLT)).expect("field");
        let y = n.add_field("y", ValueSet::quantity_any(VOLT)).expect("field");
        n.must(x, between(VOLT, 0.0, 1e6), stated(1)).expect("must");
        n.must(y, ValueSet::quantity(VOLT, below), stated(2))
            .expect("must");
        n.relate(Relation::le(x, y), at(3)).expect("relation");
        n.propagate(DEFAULT_BUDGET).expect("propagate");
        interval(&n, x).hi()
    };
    let exact = decimal("999999.999999");
    assert!(narrowed(Limits::at_most(exact)) < 1e6);
    // Between approximate bounds a step this small may be nothing but rounding.
    let noise = zap_base::num::Bound::Approx(Interval::new(999_999.999_998, 999_999.999_999));
    assert_eq!(narrowed(Limits::at_most(noise)).to_bits(), 1e6f64.to_bits());
    let approximate = zap_base::num::Bound::Approx(Interval::new(998_999.0, 999_000.0));
    assert_eq!(
        narrowed(Limits::at_most(approximate)).to_bits(),
        999_000.0f64.to_bits()
    );
}

#[test]
fn relations_with_one_key_but_other_operands_are_ordered_by_operand_names() {
    let labels = |first: [&str; 2], second: [&str; 2]| {
        let mut n = Network::new();
        let s = n.add_field("s", ValueSet::quantity_any(VOLT)).expect("field");
        for name in ["a", "b", "x", "y"] {
            n.add_field(name, ValueSet::quantity_any(VOLT)).expect("field");
        }
        for pair in [first, second] {
            let terms = pair.map(|name| n.id(name).expect("field"));
            n.relate(Relation::sum(s, terms), at(10)).expect("relation");
        }
        let resolution = n.propagate(0).expect("propagate");
        assert_eq!(resolution.outcome, Outcome::Undecided);
        resolution.diagnostics[0]
            .labels
            .iter()
            .map(|l| l.message.clone())
            .collect::<Vec<_>>()
    };
    let expected = ["`s` = `a` + `b`", "`s` = `x` + `y`"];
    assert_eq!(labels(["x", "y"], ["a", "b"]), expected);
    assert_eq!(labels(["a", "b"], ["x", "y"]), expected);
}

#[test]
fn an_undetermined_kind_relates_to_any_kind() {
    let mut n = Network::new();
    let open = n.add_field("open", ValueSet::Any).expect("field");
    let v = n.add_field("v", ValueSet::quantity_any(VOLT)).expect("field");
    assert!(n.relate(Relation::equal(open, v), at(1)).is_ok());
    assert!(n.relate(Relation::equal(v, open), at(2)).is_ok());
    assert_eq!(n.field_count(), 2);
    assert!(n.findings().is_empty());
    let finding = n.incompatible(open, v, at(3));
    n.findings.push(finding);
    assert_eq!(n.findings().len(), 1);
}

fn decimal(text: &str) -> zap_base::num::Bound {
    zap_base::num::Decimal::parse(text).expect("a decimal").into()
}

/// Propagation rounds nothing: a chain through a third and back ends at the bounds it started from, and a
/// supply of `5V ± 5%` keeps within a limit of 5.25 V that it touches.
#[test]
fn narrowing_is_exact() {
    let mut n = Network::new();
    let field = |n: &mut Network, name: &str| n.add_field(name, ValueSet::quantity_any(VOLT)).expect("field");
    let (supply, third, back) = (
        field(&mut n, "supply"),
        field(&mut n, "third"),
        field(&mut n, "back"),
    );
    let band = Limits::new(decimal("4.75"), decimal("5.25"));
    n.must(supply, ValueSet::quantity(VOLT, band), stated(1))
        .expect("must");
    let one_third = Limits::point(1i64).div(&Limits::point(3i64));
    n.relate(Relation::scale(third, one_third, supply), at(2))
        .expect("relation");
    n.relate(Relation::scale(back, Limits::point(3i64), third), at(3))
        .expect("relation");
    n.must(
        back,
        ValueSet::quantity(VOLT, Limits::at_most(decimal("5.25"))),
        stated(4),
    )
    .expect("must");
    let resolution = n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Fixpoint);
    assert_eq!(n.value(back).and_then(ValueSet::hull), Some(band));
    assert_eq!(n.value(supply).and_then(ValueSet::hull), Some(band));
    let expected = Limits::new(decimal("19").div(&12i64.into()), decimal("1.75"));
    assert_eq!(n.value(third).and_then(ValueSet::hull), Some(expected));
}

/// `a = b / 2 + 1`, `b = a` halves its distance to 2 in every pass, for ever: it ends within the budget, with
/// sound bounds that no step has rounded.
#[test]
fn a_creeping_loop_ends_soundly() {
    let mut n = Network::new();
    let a = n.add_field("a", ValueSet::quantity_any(VOLT)).expect("field");
    let b = n.add_field("b", ValueSet::quantity_any(VOLT)).expect("field");
    let half = n.add_field("half", ValueSet::quantity_any(VOLT)).expect("field");
    n.must(a, between(VOLT, 0.0, 10.0), stated(1)).expect("must");
    n.relate(Relation::scale(half, Interval::point(0.5), b), at(2))
        .expect("relation");
    n.relate(Relation::linear(a, [(1, half)], Limits::point(1i64)), at(3))
        .expect("relation");
    n.relate(Relation::equal(a, b), at(4)).expect("relation");
    let resolution = n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Fixpoint);
    assert!(resolution.steps < 1000, "{} steps", resolution.steps);
    let limits = n.value(a).and_then(ValueSet::hull).expect("quantity");
    assert!(limits.is_exact() && limits.contains(2i64));
    assert!((limits.hi_f64() - 2.0).abs() < 1e-8 && (limits.lo_f64() - 2.0).abs() < 1e-8);
}

/// A result that does not fit 128 bits is enclosed instead, and the derivation says so.
#[test]
fn an_overflow_shows_in_the_derivation() {
    let mut n = Network::new();
    let x = n
        .add_field("x", ValueSet::quantity_any(Dim::NONE))
        .expect("field");
    let y = n
        .add_field("y", ValueSet::quantity_any(Dim::NONE))
        .expect("field");
    let tiny = decimal("0.0000000000000000000000000003");
    n.must(x, ValueSet::quantity(Dim::NONE, Limits::point(tiny)), stated(1))
        .expect("must");
    n.relate(Relation::monomial(y, [(2, x)], Limits::point(1i64)), at(2))
        .expect("relation");
    n.must(
        y,
        ValueSet::quantity(Dim::NONE, Limits::at_least(1i64)),
        stated(3),
    )
    .expect("must");
    let resolution = n.propagate(DEFAULT_BUDGET).expect("propagate");
    assert_eq!(resolution.outcome, Outcome::Contradiction(y));
    assert!(resolution.events.iter().any(|e| e.rounded));
    let trace: Vec<&str> = resolution.diagnostics[0]
        .trace
        .iter()
        .map(|l| l.message.as_str())
        .collect();
    assert!(
        trace.iter().any(|m| m.contains("does not fit 128 bits")),
        "{trace:#?}"
    );
}
