// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Operating points of designs (spec section 9.9) against calculation by hand, in exact numbers.

use zap_base::num::{Bound, Limits, Rational};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::operating::{
    Answer, Device, Kind, Limit, Modelled, OperatingPoint, Problem, Supply, Topic, Unknown, dynamic, solve,
};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::design::{self, Design};
use zap_lang::query::quantity::Quantity;
use zap_lang::query::world::World as Values;
use zap_lang::{Checked, check};

const USES: &str = "use std::units::*\nuse std::electrical::*\nuse std::passive::*\nuse std::model::*\n\
                    use std::parts::Ap2112k33\n";

fn program(text: &str) -> Checked {
    let text = format!("{USES}{text}");
    let world = MemoryWorld::builder().file("main.zap".to_owned(), text).build();
    let world = ProjectWorld::new(world.expect("a world"), embedded());
    let main = VPath::new("main.zap").expect("a path");
    let root = world.resolve(&Root::Project, &main).expect("the root file");
    let checked = check(&world, root, &ProjectLinks::default());
    let found: Vec<String> = checked.diagnostics.iter().map(|d| d.message.clone()).collect();
    assert_eq!(found, Vec::<String>::new());
    checked
}

struct Solved<'a> {
    w: Values<'a>,
    design: Design,
    point: OperatingPoint,
}

impl<'a> Solved<'a> {
    fn new(checked: &'a Checked, supplies: &[(&str, Quantity)]) -> Solved<'a> {
        let w = Values::new(checked);
        let design = design::build(&w).expect("a design");
        let supplies: Vec<Supply> = supplies
            .iter()
            .map(|(name, voltage)| Supply {
                net: net(&design, name),
                voltage: voltage.clone(),
            })
            .collect();
        let point = solve(&w, &design, &supplies);
        Solved { w, design, point }
    }

    fn net(&self, name: &str) -> usize {
        net(&self.design, name)
    }

    fn voltage(&self, name: &str) -> Result<Answer, Unknown> {
        self.point.nets[&self.net(name)].voltage.clone()
    }

    fn at(&self, path: &str) -> usize {
        let mut all = self.design.instances.iter();
        all.position(|i| i.path.to_string() == path).expect("an instance")
    }

    fn element(&self, path: &str) -> usize {
        let at = self.at(path);
        let mut all = self.point.elements.iter();
        all.position(|e| e.instance == Some(at)).expect("an element")
    }

    fn current(&self, path: &str) -> Answer {
        let current = self.point.elements[self.element(path)].current.clone();
        current.expect("a current")
    }

    fn heat(&self, path: &str) -> Answer {
        self.point.parts[&self.at(path)].clone().expect("a power")
    }

    fn pins(&self, answer: &Answer) -> Vec<String> {
        let name = |(at, i): &(usize, u32)| {
            let instance = &self.design.instances[*at];
            instance
                .path
                .join(&instance.fragment.points[*i as usize].path)
                .to_string()
        };
        answer.without.iter().map(name).collect()
    }
}

fn net(design: &Design, name: &str) -> usize {
    let mut nets = design.nets.iter();
    nets.position(|n| n.name.to_string() == name).expect("a net")
}

fn q(n: i128, d: i128) -> Bound {
    Bound::Exact(Rational::new(n, d).expect("a number"))
}

fn range(lo: Bound, hi: Bound) -> Limits {
    Limits::new(lo, hi)
}

const DIVIDER: &str = "
module Main() {
  net vin
  net out
  net gnd is Return
  holds(vin, gnd, 5V ± 5%)
  let r1 = Resistor(value: 20kΩ ± 1%) { a: vin, b: out }
  let r2 = Resistor(value: 10kΩ ± 1%) { a: out, b: gnd }
}
";

/// By hand: `out = vin * r2 / (r1 + r2)`, least with `vin` and `r2` low and `r1` high.
#[test]
fn a_divider_is_as_calculated_by_hand() {
    let checked = program(DIVIDER);
    let s = Solved::new(&checked, &[]);
    assert_eq!(s.point.problems, []);
    let out = s.voltage("out").expect("a voltage");
    assert_eq!(out.nominal, q(5, 3));
    let least = q(475 * 9900, 100 * (20200 + 9900));
    let greatest = q(525 * 10100, 100 * (19800 + 10100));
    assert_eq!(out.limits, range(least, greatest));
    assert!(out.limits.contains(out.nominal) && out.reached.is_some() && out.without.is_empty());

    // vin / (r1 + r2), from 4.75 V / 30.3 kΩ to 5.25 V / 29.7 kΩ.
    let current = s.current("r1");
    assert_eq!(current.nominal, q(5, 30_000));
    assert_eq!(current.limits, range(q(475, 3_030_000), q(525, 2_970_000)));
    assert_eq!(s.current("r2").limits, current.limits);

    // r2 * i^2: r2 is half of r1, so its power grows as it shrinks towards r1's side: r2 low is r2 / (r1 + r2)^2 low.
    let heat = s.heat("r2");
    assert_eq!(heat.nominal, q(25 * 10_000, 900_000_000));
    let power = |v: i128, r1: i128, r2: i128| q(v * v * r2, 10_000 * (r1 + r2) * (r1 + r2));
    assert_eq!(
        heat.limits,
        range(power(475, 20_200, 9_900), power(525, 19_800, 10_100))
    );
    assert!(heat.reached.is_some());
}

/// The explanation names each value with its place and its end; the balance of a net adds up to zero.
#[test]
fn a_result_is_explained_by_its_values() {
    let checked = program(DIVIDER);
    let s = Solved::new(&checked, &[]);
    let explained = s.point.explain(&s.w, &s.design, Topic::Voltage(s.net("out")));
    let explained = explained.expect("an explanation");
    let want = "voltage of out against gnd: 1.6666666666666667 V (1.5622923588039868 .. 1.7734113712374582)
  0.00016666666666666666 A from r1 resistance vin -> out
  -0.00016666666666666666 A from r2 resistance out -> gnd
  source vin -> gnd, voltage 5 V (4.75 .. 5.25), main.zap:11: least at 4.75, greatest at 5.25
  r1 resistance vin -> out, resistance 20000 Ω (19800 .. 20200), std/passive.zap:40: least at 20200, greatest at 19800
  r2 resistance out -> gnd, resistance 10000 Ω (9900 .. 10100), std/passive.zap:40: least at 9900, greatest at 10100
";
    assert_eq!(explained, want);
    for point in s.point.nets.values() {
        let sum = point.balance.iter().fold(Bound::ZERO, |a, (_, i)| a.add(i));
        assert_eq!(sum, Bound::ZERO);
    }
}

const LDO: &str = "
component Plug() {
  port vbus: Net
  port gnd: Net
  provide(vbus, voltage: 5V ± 5%)
}
module Main() {
  net vin
  net v3
  net gnd is Return
  let j = Plug() { vbus: vin, gnd: gnd }
  let u = Ap2112k33() { vin: vin, vout: v3, gnd: gnd, en: vin }
  let c = Capacitor(value: 1µF) { a: v3, b: gnd }
  let r = Resistor(value: 33Ω ± 1%) { a: v3, b: gnd }
}
";

/// By hand, with 3.3 V ± 1.5 % at the output and 55 µA of its own, at most 80 µA.
#[test]
fn an_ldo_is_as_calculated_by_hand() {
    let checked = program(LDO);
    let s = Solved::new(&checked, &[]);
    assert_eq!(s.point.problems, []);
    let (vo_lo, vo_hi) = (q(32505, 10_000), q(33495, 10_000));
    let v3 = s.voltage("v3").expect("a voltage");
    assert_eq!((v3.nominal, v3.limits), (q(33, 10), range(vo_lo, vo_hi)));
    assert!(v3.without.is_empty(), "nothing on the rail changes its voltage");

    // 3.2505 V / 33.33 Ω .. 3.3495 V / 32.67 Ω
    let (i_lo, i_hi) = (q(32505, 333_300), q(33495, 326_700));
    let out = s.current("u");
    assert_eq!((out.nominal, out.limits), (q(1, 10), range(i_lo, i_hi)));

    // The input takes the output current and up to 80 µA; what the enable pin takes nobody states.
    let input = s.current("j");
    let own = q(80, 1_000_000);
    assert_eq!(input.limits, range(i_lo, i_hi.add(&own)));
    assert_eq!(s.pins(&input), ["u.en"]);

    // (vin - vout) * i + vin * iq
    let heat = s.heat("u");
    let nominal = q(17, 100).add(&q(5 * 55, 1_000_000));
    assert_eq!(heat.nominal, nominal);
    assert_eq!(s.pins(&heat), ["u.en"]);
    for (vin, vo, r, iq) in (0..16).map(|i| {
        let pick = |bit: i128, a: Bound, b: Bound| if i >> bit & 1 == 0 { a } else { b };
        (
            pick(0, q(475, 100), q(525, 100)),
            pick(1, vo_lo, vo_hi),
            pick(2, q(3267, 100), q(3333, 100)),
            pick(3, Bound::ZERO, own),
        )
    }) {
        let by_hand = vin.sub(&vo).mul(&vo.div(&r)).add(&vin.mul(&iq));
        assert!(heat.limits.contains(by_hand));
    }

    // 4.75 V - 3.3495 V is the least headroom, 0.4 V are needed.
    let headroom = s
        .point
        .conditions
        .iter()
        .find(|c| c.limit == Limit::Headroom)
        .expect("it");
    let have = headroom.have.clone().expect("a voltage").limits;
    assert_eq!(have, range(q(14005, 10_000), q(19995, 10_000)));
    assert_eq!(headroom.need, Limits::at_least(q(2, 5)));
    assert!(s.point.is_valid());
}

/// A regulator whose input nothing holds: the output is what it is made for, and nothing proves that it can be.
#[test]
fn a_regulator_without_a_supply_is_not_proven() {
    let checked = program(
        "
module Main() {
  net vin
  net v3
  net gnd is Return
  let u = Ap2112k33() { vin: vin, vout: v3, gnd: gnd, en: vin }
  let r = Resistor(value: 33Ω) { a: v3, b: gnd }
}
",
    );
    let s = Solved::new(&checked, &[]);
    assert_eq!(s.voltage("vin"), Err(Unknown::Floating));
    assert_eq!(s.voltage("v3").expect("a voltage").nominal, q(33, 10));
    let headroom = s
        .point
        .conditions
        .iter()
        .find(|c| c.limit == Limit::Headroom)
        .expect("it");
    assert_eq!(
        (headroom.holds, headroom.have.clone()),
        (None, Err(Unknown::Floating))
    );
    assert_eq!(s.point.parts[&s.at("u")], Err(Unknown::Floating));
}
#[test]
fn a_supply_of_a_test_replaces_the_provision() {
    let checked = program(LDO);
    let low = Quantity::point(q(35, 10));
    let s = Solved::new(&checked, &[("vin", low)]);
    assert_eq!(s.voltage("vin").expect("a voltage").nominal, q(35, 10));
    // 3.5 V - 3.3495 V is less than the 0.4 V it may need.
    let headroom = s
        .point
        .conditions
        .iter()
        .find(|c| c.limit == Limit::Headroom)
        .expect("it");
    assert_eq!(headroom.holds, None);
    assert!(!s.point.is_valid());
    // 3 V is less than the output itself, so no part of this kind does it.
    let s2 = Solved::new(&checked, &[("vin", Quantity::point(q(3, 1)))]);
    let headroom = s2
        .point
        .conditions
        .iter()
        .find(|c| c.limit == Limit::Headroom)
        .expect("it");
    assert_eq!(headroom.holds, Some(false));
    let v3 = s.point.explain(&s.w, &s.design, Topic::Voltage(s.net("v3")));
    let v3 = v3.expect("an explanation");
    assert!(
        v3.contains("only true if u regulator v3 -> vin: input above output"),
        "{v3}"
    );
}

#[test]
fn what_no_model_covers_is_said() {
    let checked = program(
        "
module Main() {
  net vin
  net mid
  net led
  net far
  net other
  net gnd is Return
  holds(vin, gnd, 5V)
  let r1 = Resistor(value: 1kΩ) { a: vin, b: mid }
  let r2 = Resistor(value: 1kΩ) { a: mid, b: gnd }
  let r3 = Resistor(value: 330Ω) { a: vin, b: led }
  let d = Led(color: Red) { anode: led, cathode: gnd }
  let r4 = Resistor(value: 1kΩ) { a: far, b: other }
  let r5 = Resistor() { a: mid, b: gnd }
  let tp = TestPoint() { p: mid }
}
",
    );
    let s = Solved::new(&checked, &[]);
    // The open resistor hangs at `mid`: the voltage there is not known without it.
    assert_eq!(s.pins(&s.voltage("mid").expect("a voltage")), ["r5.a"]);
    let r5 = s.at("r5");
    assert!(matches!(s.point.problems.as_slice(), [Problem::Open(at, _, "resistance", None)] if *at == r5));
    // The diode changes its own net and what the source delivers, not the held net.
    assert_eq!(s.pins(&s.voltage("led").expect("a voltage")), ["d.anode"]);
    assert_eq!(s.voltage("vin").expect("a voltage").without.len(), 0);
    let source = s
        .point
        .elements
        .iter()
        .find(|e| e.kind == Kind::Source)
        .expect("the source");
    let source = source.current.clone().expect("a current");
    assert_eq!(s.pins(&source), ["d.anode", "r5.a"]);
    assert_eq!(s.voltage("far"), Err(Unknown::Floating));
}

#[test]
fn sources_that_contradict_are_reported() {
    let checked = program(
        "
component Out(v: Voltage) {
  port o: Net
  port gnd: Net
  provide(o, voltage: v)
}
module Main() {
  net a
  net b
  net gnd is Return
  let one = Out(v: 5V ± 5%) { o: a, gnd: gnd }
  let two = Out(v: 5.2V ± 1%) { o: a, gnd: gnd }
  let three = Out(v: 3V) { o: b, gnd: gnd }
  let four = Out(v: 5V) { o: b, gnd: gnd }
  holds(a, gnd, 5V)
}
",
    );
    let s = Solved::new(&checked, &[]);
    let b = s.net("b");
    assert!(
        s.point
            .problems
            .iter()
            .any(|p| matches!(p, Problem::Conflict(net, at) if *net == b && at.len() == 2))
    );
    assert!(s.point.problems.iter().any(|p| matches!(p, Problem::Loop(..))));
    assert_eq!(s.voltage("b"), Err(Unknown::NoModel));
    assert_eq!(s.voltage("a").expect("a voltage").nominal, q(5, 1));
}

/// Two loads on one rail, a conductor to a second net and a supply through a bead that may have no resistance.
#[test]
fn loads_beads_and_conductors_take_part() {
    let checked = program(
        "
use std::conductor::conducts
module Main() {
  net vin
  net rail
  net far
  net gnd is Return
  holds(vin, gnd, 5V)
  let fb = Ferrite(dcr: <= 0.5Ω) { a: vin, b: rail }
  conducts(rail, far)
  draws(rail, gnd, 100mA)
  draws(far, gnd, 0A .. 300mA)
}
",
    );
    let s = Solved::new(&checked, &[]);
    assert_eq!(s.current("fb").limits, range(q(1, 10), q(4, 10)));
    let far = s.voltage("far").expect("a voltage");
    assert_eq!(far.limits, range(q(48, 10), q(5, 1)));
    assert_eq!(s.voltage("rail"), Ok(far));
    // 0.5 Ω * (400 mA)^2
    assert_eq!(s.heat("fb").limits, range(Bound::ZERO, q(8, 100)));
}

#[test]
fn a_typical_value_is_simulated_and_proves_nothing() {
    let checked = program(
        "
component Reg() {
  port vin: Net
  port vout: Net
  port gnd: Net
  regulates(vin, vout, gnd, voltage: 3.3V ± 2%, quiescent: Range { nominal: 10µA }, dropout: Range { nominal: 320mV }, limit: 600mA)
}
module Main() {
  net vin
  net v3
  net gnd is Return
  holds(vin, gnd, 5V)
  let u = Reg() { vin: vin, vout: v3, gnd: gnd }
  let r = Resistor(value: 1kΩ) { a: v3, b: gnd }
}
",
    );
    let s = Solved::new(&checked, &[]);
    let u = s.at("u");
    let [Problem::Open(at, _, "dropout", Some(typical))] = s.point.problems.as_slice() else {
        panic!("{:?}", s.point.problems)
    };
    assert_eq!((*at, *typical), (u, q(8, 25)));
    let said = s.point.problems[0].said(&s.w, &s.design);
    assert!(
        said.contains("its dropout has no bounds (typically 0.32 V)"),
        "{said}"
    );
    assert!(s.point.conditions.is_empty());
    // Nothing is claimed of its output: the answer names the pin that it does not count.
    assert_eq!(s.pins(&s.voltage("v3").expect("a voltage")), ["u.vout"]);

    let models = dynamic(&s.w, &s.design, &[]);
    assert!(models.problems.is_empty(), "{:?}", models.problems);
    let typical: Vec<_> = models
        .typical
        .iter()
        .map(|t| (t.instance, t.name, t.unit(), t.nominal))
        .collect();
    assert_eq!(
        typical,
        [
            (u, "dropout", "V", q(8, 25)),
            (u, "quiescent", "A", q(1, 100_000))
        ]
    );
    let of = |m: &&Modelled| matches!(m.device, Device::Regulator { .. });
    assert_eq!(models.elements.iter().filter(of).count(), 1);
}
