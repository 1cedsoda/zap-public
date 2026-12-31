use crate::field::ValueSet;
use proptest::prelude::*;
use zap_base::diag::{FileId, Span};
use zap_base::units::Dim;

use crate::codes::NAMED_NETS_CONNECTED;
use crate::{ComponentDef, Design, FieldDecl, InterfaceDef, Link, Path, PortType, net_name, scope_level};

const VOLT: Dim = Dim::VOLTAGE;

fn p(text: &str) -> Path {
    Path::parse(text).expect("valid path")
}

fn at(start: u32) -> Span {
    Span::new(FileId(0), start, start + 1)
}

fn defs(d: &mut Design) {
    d.define_interface(
        InterfaceDef::new("Power")
            .net("vcc")
            .net("gnd")
            .field("voltage", FieldDecl::new(ValueSet::quantity_any(VOLT))),
    )
    .expect("Power");
    d.define_component(
        ComponentDef::new("Resistor")
            .part()
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("Resistor");
    d.define_component(
        ComponentDef::new("Divider")
            .port("vin", PortType::Net)
            .port("vout", PortType::Net)
            .port("gnd", PortType::Net),
    )
    .expect("Divider");
    d.define_component(ComponentDef::new("Board").port("pwr", PortType::interface("Power")))
        .expect("Board");
}

/// The body of `Divider` at `at`: two resistors between its three ports.
fn divider_body(d: &mut Design, at_path: &Path) {
    let q = |s: &str| at_path.join(&p(s));
    d.instantiate(q("r_hi"), "Resistor", at(1)).expect("r_hi");
    d.instantiate(q("r_lo"), "Resistor", at(2)).expect("r_lo");
    d.connect(q("vin"), q("r_hi.a"), at(3)).expect("c1");
    d.connect(q("r_hi.b"), q("vout"), at(4)).expect("c2");
    d.connect(q("vout"), q("r_lo.a"), at(5)).expect("c3");
    d.connect(q("r_lo.b"), q("gnd"), at(6)).expect("c4");
}

fn codes(d: &Design) -> Vec<&'static str> {
    d.netlist().diagnostics().iter().map(|x| x.code.0).collect()
}

#[test]
fn divider_netlist_text() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Divider", at(0)).expect("top");
    divider_body(&mut d, &Path::root());
    let netlist = d.netlist();
    assert_eq!(
        netlist.to_text(),
        "gnd: r_lo.b\nvin: r_hi.a\nvout: r_hi.b, r_lo.a\n"
    );
    assert!(netlist.diagnostics().is_empty(), "{:?}", netlist.diagnostics());
    assert_eq!(
        netlist.net_of(&p("r_lo.a")).map(|n| n.name.as_str()),
        Some("vout")
    );
}

#[test]
fn the_lowest_level_names_the_net() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    d.instantiate(p("div"), "Divider", at(1)).expect("div");
    divider_body(&mut d, &p("div"));
    d.declare_net(p("sense"), PortType::Net, at(7)).expect("sense");
    d.instantiate(p("load"), "Resistor", at(8)).expect("load");
    d.connect(p("sense"), p("div.vout"), at(9)).expect("c");
    d.connect(p("load.a"), p("div.vout"), at(10)).expect("c");
    d.connect(p("load.b"), p("div.gnd"), at(11)).expect("c");
    d.connect(p("pwr.vcc"), p("div.vin"), at(12)).expect("c");
    d.connect(p("pwr.gnd"), p("div.gnd"), at(13)).expect("c");
    let netlist = d.netlist();
    assert_eq!(
        netlist.to_text(),
        "pwr.gnd: div.r_lo.b, load.b\npwr.vcc: div.r_hi.a\nsense: div.r_hi.b, div.r_lo.a, load.a\n"
    );
    assert!(netlist.diagnostics().is_empty(), "{:?}", netlist.diagnostics());
}

#[test]
fn a_net_of_pins_only_is_named_after_its_first_pin() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    d.instantiate(p("r2"), "Resistor", at(1)).expect("r2");
    d.instantiate(p("r1"), "Resistor", at(2)).expect("r1");
    d.connect(p("r2.a"), p("r1.b"), at(3)).expect("c");
    let netlist = d.netlist();
    assert!(netlist.to_text().contains("r1.b: r1.b, r2.a\n"));
    let net = netlist.net("r1.b").expect("net");
    assert_eq!((&net.name_path, &net.named_by), (&p("r1.b"), &None));
}

#[test]
fn derived_nets_do_not_depend_on_statement_order() {
    let build = |reverse: bool| {
        let mut d = Design::new();
        defs(&mut d);
        d.instantiate(Path::root(), "Divider", at(0)).expect("top");
        d.instantiate(p("r_hi"), "Resistor", at(1)).expect("r_hi");
        d.instantiate(p("r_lo"), "Resistor", at(2)).expect("r_lo");
        let mut links = vec![
            ("vin", "r_hi.a"),
            ("r_hi.b", "vout"),
            ("vout", "r_lo.a"),
            ("r_lo.b", "gnd"),
        ];
        if reverse {
            links.reverse();
            links = links.into_iter().map(|(a, b)| (b, a)).collect();
        }
        for (a, b) in links {
            d.connect(p(a), p(b), at(3)).expect("c");
        }
        d.netlist()
    };
    assert_eq!(build(false), build(true));
}

#[test]
fn two_named_nets_of_one_scope_joined_indirectly_are_reported() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    d.declare_net(p("a"), PortType::Net, at(1)).expect("a");
    d.declare_net(p("b"), PortType::Net, at(2)).expect("b");
    d.instantiate(p("r"), "Resistor", at(3)).expect("r");
    d.instantiate(p("s"), "Resistor", at(4)).expect("s");
    d.connect(p("a"), p("r.a"), at(5)).expect("c");
    d.connect(p("b"), p("r.a"), at(6)).expect("c");
    d.connect(p("s.a"), p("r.a"), at(7)).expect("c");
    d.connect(p("r.b"), p("s.b"), at(8)).expect("c");
    let netlist = d.netlist();
    let finding = netlist
        .diagnostics()
        .iter()
        .find(|x| x.code.0 == "model.named_nets_connected")
        .expect("finding");
    assert_eq!(finding.labels.len(), 2);
    assert_eq!(netlist.net_of(&p("b")).map(|n| n.name.as_str()), Some("a"));

    let mut aliased = d.clone();
    aliased.alias(&p("b")).expect("alias");
    assert!(!codes(&aliased).contains(&"model.named_nets_connected"));

    let mut direct = d.clone();
    direct.connect(p("a"), p("b"), at(9)).expect("c");
    assert!(!codes(&direct).contains(&"model.named_nets_connected"));
}

#[test]
fn shorting_two_members_of_one_interface_is_reported() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    d.instantiate(p("r"), "Resistor", at(1)).expect("r");
    d.connect(p("pwr.vcc"), p("r.a"), at(2)).expect("c");
    d.connect(p("pwr.gnd"), p("r.a"), at(3)).expect("c");
    d.connect(p("r.b"), p("r.a"), at(4)).expect("c");
    assert!(codes(&d).contains(&"model.named_nets_connected"));
}

#[test]
fn nc_and_unconnected_pins() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    d.instantiate(p("r1"), "Resistor", at(1)).expect("r1");
    d.instantiate(p("r2"), "Resistor", at(2)).expect("r2");
    d.connect(p("r1.a"), p("r2.a"), at(3)).expect("c");
    d.nc(&p("r1.a"), at(4)).expect("nc");
    d.nc(&p("r1.b"), at(5)).expect("nc");
    let netlist = d.netlist();
    let found: Vec<(&str, Option<String>)> = netlist
        .diagnostics()
        .iter()
        .map(|x| (x.code.0, x.path.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("model.nc_connected", Some("r1.a".to_owned())),
            ("model.unconnected_pin", Some("r2.b".to_owned()))
        ]
    );
    assert_eq!(netlist.to_text(), "r1.a: r1.a, r2.a\nr2.b: r2.b\n");
}

#[test]
fn fields_unify_through_interfaces_and_merged_nets() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    d.declare_net(p("rail"), PortType::interface("Power"), at(1))
        .expect("rail");
    d.connect(p("rail"), p("pwr"), at(2)).expect("c");
    d.declare_net(p("x"), PortType::Net, at(3)).expect("x");
    d.declare_net(p("y"), PortType::Net, at(4)).expect("y");
    d.declare_field(p("x.voltage"), &FieldDecl::new(ValueSet::quantity_any(VOLT)))
        .expect("f");
    d.declare_field(p("y.voltage"), &FieldDecl::new(ValueSet::quantity_any(VOLT)))
        .expect("f");
    d.alias(&p("y")).expect("alias");
    d.connect(p("x"), p("y"), at(5)).expect("c");
    let equalities: Vec<(String, String)> = d
        .field_equalities()
        .iter()
        .map(|l: &Link| (l.a.to_string(), l.b.to_string()))
        .collect();
    assert_eq!(
        equalities,
        [
            ("pwr.voltage".to_owned(), "rail.voltage".to_owned()),
            ("x.voltage".to_owned(), "y.voltage".to_owned()),
        ]
    );
}

/// Review finding 1: the model named nets by the outermost non-pin, non-alias node, the language by spec
/// section 7.3 (every named net point is a candidate, lowest level first, then path order).
#[test]
fn a_pin_of_the_lowest_level_names_the_net_before_a_port_after_it() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    d.instantiate(p("blk"), "Divider", at(1)).expect("blk");
    d.instantiate(p("blk.r"), "Resistor", at(2)).expect("blk.r");
    d.instantiate(p("amp"), "Resistor", at(3)).expect("amp");
    d.connect(p("amp.a"), p("blk.vout"), at(4)).expect("c");
    d.connect(p("blk.vout"), p("blk.r.a"), at(5)).expect("c");
    let netlist = d.netlist();
    let net = netlist.net_of(&p("blk.r.a")).expect("net");
    // `amp.a` and `blk.vout` are both of level 1; `amp.a` comes first in path order.
    assert_eq!(net.name, "amp.a");
    assert_eq!(net.named_by, None);
    assert_eq!(net.members, [p("amp.a"), p("blk.r.a"), p("blk.vout")]);
}

#[test]
fn an_alias_is_a_candidate_like_any_named_net() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    d.declare_net(p("a"), PortType::Net, at(1)).expect("a");
    d.declare_net(p("b"), PortType::Net, at(2)).expect("b");
    d.instantiate(p("r"), "Resistor", at(3)).expect("r");
    d.alias(&p("a")).expect("alias");
    d.connect(p("a"), p("r.a"), at(4)).expect("c");
    d.connect(p("b"), p("r.a"), at(5)).expect("c");
    let netlist = d.netlist();
    let net = netlist.net_of(&p("r.a")).expect("net");
    assert_eq!((net.name.as_str(), net.named_by.clone()), ("a", Some(p("a"))));
    assert!(
        netlist
            .diagnostics()
            .iter()
            .all(|x| x.code != NAMED_NETS_CONNECTED)
    );
}

#[test]
fn net_name_takes_the_lowest_level_then_the_given_path_order() {
    let (deep, shallow_b, shallow_a) = (p("x.y.n"), p("x.b"), p("x.a"));
    let (scope_deep, scope_x) = (p("x.y"), p("x"));
    let candidates = [
        (&deep, &scope_deep),
        (&shallow_b, &scope_x),
        (&shallow_a, &scope_x),
    ];
    assert_eq!(scope_level(&scope_deep), 2);
    assert_eq!(
        net_name(candidates, |a: &Path, b: &Path| a.cmp(b)),
        Some(&shallow_a)
    );
    assert_eq!(
        net_name(candidates, |a: &Path, b: &Path| b.cmp(a)),
        Some(&shallow_b)
    );
    assert_eq!(net_name([], |a: &Path, b: &Path| a.cmp(b)), None);
    // An element of an instance collection is one level, like any instance.
    assert_eq!(scope_level(&p("led[3]")), 1);
}

#[test]
fn netlist_in_orders_names_members_and_pins_by_the_given_order() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    d.instantiate(p("r1"), "Resistor", at(1)).expect("r1");
    d.instantiate(p("r2"), "Resistor", at(2)).expect("r2");
    d.connect(p("r1.a"), p("r2.a"), at(3)).expect("c");
    d.connect(p("r1.b"), p("r2.b"), at(4)).expect("c");
    let reversed = d.netlist_in(&|a: &Path, b: &Path| b.cmp(a));
    assert_eq!(reversed.to_text(), "r2.b: r2.b, r1.b\nr2.a: r2.a, r1.a\n");
    let net = reversed.net("r2.a").expect("net");
    assert_eq!(
        d.net_name_of(&net.members, |a: &Path, b: &Path| b.cmp(a)),
        Some(&p("r2.a"))
    );
    assert_eq!(
        d.net_name_of(&net.members, |a: &Path, b: &Path| a.cmp(b)),
        Some(&p("r1.a"))
    );
}

/// One builder call of `order_independence`.
#[derive(Clone, Debug)]
enum Op {
    Inst(&'static str, &'static str, u32),
    Net(&'static str, u32),
    Field(&'static str),
    Connect(&'static str, &'static str, u32),
    Nc(&'static str, u32),
    Alias(&'static str),
}

impl Op {
    /// Calls of one phase may come in any order; a phase needs the ones before it.
    fn phase(&self) -> u8 {
        match self {
            Op::Inst(path, ..) if path.contains('.') => 1,
            Op::Inst(..) | Op::Net(..) => 0,
            Op::Field(_) => 1,
            Op::Connect(..) | Op::Nc(..) | Op::Alias(_) => 2,
        }
    }

    fn apply(&self, d: &mut Design) {
        match *self {
            Op::Inst(path, def, span) => d.instantiate(p(path), def, at(span)).expect("instance"),
            Op::Net(path, span) => d.declare_net(p(path), PortType::Net, at(span)).expect("net"),
            Op::Field(path) => d
                .declare_field(p(path), &FieldDecl::new(ValueSet::quantity_any(VOLT)))
                .expect("field"),
            Op::Connect(a, b, span) => d.connect(p(a), p(b), at(span)).expect("connect"),
            Op::Nc(path, span) => d.nc(&p(path), at(span)).expect("nc"),
            Op::Alias(path) => d.alias(&p(path)).expect("alias"),
        }
    }
}

fn ops() -> Vec<Op> {
    vec![
        Op::Inst("div", "Divider", 1),
        Op::Inst("load", "Resistor", 2),
        Op::Inst("r1", "Resistor", 3),
        Op::Inst("r2", "Resistor", 4),
        Op::Net("sense", 5),
        Op::Net("spare", 6),
        Op::Inst("div.r_hi", "Resistor", 7),
        Op::Inst("div.r_lo", "Resistor", 8),
        Op::Field("sense.voltage"),
        Op::Field("spare.voltage"),
        Op::Connect("div.vin", "div.r_hi.a", 10),
        Op::Connect("div.r_hi.b", "div.vout", 11),
        Op::Connect("div.vout", "div.r_lo.a", 12),
        Op::Connect("div.r_lo.b", "div.gnd", 13),
        Op::Connect("sense", "div.vout", 14),
        Op::Connect("div.vout", "sense", 15),
        Op::Connect("load.a", "sense", 16),
        Op::Connect("load.b", "pwr.gnd", 17),
        Op::Connect("pwr.gnd", "div.gnd", 18),
        Op::Connect("pwr.vcc", "div.vin", 19),
        Op::Connect("spare", "sense", 20),
        Op::Connect("r1.a", "r2.a", 21),
        Op::Nc("r1.a", 22),
        Op::Nc("r1.a", 23),
        Op::Nc("r2.b", 24),
        Op::Alias("spare"),
    ]
}

fn build(ops: &[Op]) -> Design {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    let mut ops = ops.to_vec();
    ops.sort_by_key(Op::phase);
    for op in &ops {
        op.apply(&mut d);
    }
    d
}

proptest! {
    /// Review finding 12: every builder call shuffled, within the order the scopes need.
    #[test]
    fn order_independence(shuffled in Just(ops()).prop_shuffle()) {
        let (reference, shuffled) = (build(&ops()), build(&shuffled));
        prop_assert_eq!(reference.netlist(), shuffled.netlist());
        prop_assert_eq!(reference.field_equalities(), shuffled.field_equalities());
        let spans = |d: &Design| d.net_links().iter().map(|l| l.span).collect::<Vec<_>>();
        prop_assert_eq!(spans(&reference), spans(&shuffled));
    }
}

#[test]
fn a_changed_design_derives_its_netlist_again() {
    let mut d = Design::new();
    defs(&mut d);
    d.instantiate(Path::root(), "Board", at(0)).expect("top");
    d.instantiate(p("r1"), "Resistor", at(1)).expect("r1");
    let alone = d.netlist();
    assert!(std::sync::Arc::ptr_eq(&alone, &d.netlist()));
    let before = d.clone();
    let mut seen = vec![alone.clone()];
    let mut changed = |d: &Design| {
        let fresh = d.netlist_in(&|a: &Path, b: &Path| a.cmp(b));
        assert_eq!(*d.netlist(), fresh);
        assert_ne!(seen.last(), Some(&d.netlist()));
        seen.push(d.netlist());
    };
    d.instantiate(p("r2"), "Resistor", at(2)).expect("r2");
    changed(&d);
    d.connect(p("r1.a"), p("r2.a"), at(3)).expect("a");
    changed(&d);
    d.nc(&p("r1.b"), at(4)).expect("nc");
    changed(&d);
    d.disconnect(&p("r1.a"), &p("r2.a")).expect("off");
    changed(&d);
    assert_eq!(before.netlist(), alone);
}
