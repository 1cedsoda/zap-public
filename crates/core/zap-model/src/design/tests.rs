use crate::field::{Origin, OriginKind, ValueSet};
use zap_base::diag::{FileId, Span};
use zap_base::num::Interval;
use zap_base::units::Dim;

use crate::{
    Collection, ComponentDef, Design, FieldDecl, InterfaceDef, Key, Link, NodeKind, Path, PortType, Range,
    Value,
};

const VOLT: Dim = Dim::VOLTAGE;
const OHM: Dim = Dim::RESISTANCE;
const S: Span = Span::DETACHED;

fn p(text: &str) -> Path {
    Path::parse(text).expect("valid path")
}

fn library() -> Design {
    let mut d = Design::new();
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
            .param(
                "value",
                FieldDecl::new(ValueSet::quantity(OHM, Interval::at_least(0.0))),
            )
            .port("a", PortType::Net)
            .port("b", PortType::Net),
    )
    .expect("Resistor");
    d.define_component(
        ComponentDef::new("Led")
            .part()
            .port("anode", PortType::Net)
            .port("cathode", PortType::Net),
    )
    .expect("Led");
    d.define_component(
        ComponentDef::new("Ldo")
            .part()
            .port("vin", PortType::interface("Power"))
            .port("vout", PortType::interface("Power")),
    )
    .expect("Ldo");
    d.define_component(
        ComponentDef::new("Top")
            .port("rail", PortType::interface("Power"))
            .port("data", PortType::array(PortType::Net, 3))
            .port("gnd", PortType::Net),
    )
    .expect("Top");
    d.instantiate(Path::root(), "Top", S).expect("top");
    d
}

#[test]
fn definitions_are_checked() {
    let mut d = library();
    let err = d
        .define_component(ComponentDef::new("Led"))
        .expect_err("duplicate");
    assert_eq!(err.code(), "model.duplicate_definition");
    let err = d
        .define_component(ComponentDef::new("X").port("p", PortType::interface("Nope")))
        .expect_err("unknown");
    assert_eq!(err.code(), "model.unknown_interface");
    let err = d
        .define_component(
            ComponentDef::new("Y")
                .port("v", PortType::Net)
                .field("v", FieldDecl::new(ValueSet::Any)),
        )
        .expect_err("clash");
    assert_eq!(err.code(), "model.duplicate_member");
}

#[test]
fn instances_need_their_scope_and_a_free_path() {
    let mut d = library();
    assert_eq!(
        d.instantiate(p("a.r"), "Resistor", S).expect_err("scope").code(),
        "model.missing_scope"
    );
    d.instantiate(p("r"), "Resistor", S).expect("r");
    assert_eq!(
        d.instantiate(p("r"), "Led", S).expect_err("dup").code(),
        "model.duplicate_path"
    );
    assert_eq!(
        d.instantiate(p("q"), "Nope", S).expect_err("def").code(),
        "model.unknown_component"
    );
}

#[test]
fn interface_ports_expand_to_nets_and_fields() {
    let mut d = library();
    d.instantiate(p("u1"), "Ldo", S).expect("u1");
    let node = d.nodes().get(&p("u1.vin.vcc")).expect("pin");
    assert_eq!(node.kind, NodeKind::Pin);
    assert_eq!(node.scope, p("u1"));
    assert!(d.field(&p("u1.vout.voltage")).is_some());
    assert_eq!(
        d.nodes().get(&p("rail.gnd")).map(|n| n.kind),
        Some(NodeKind::Port)
    );
    assert_eq!(
        d.leaves(&p("u1.vin")).expect("leaves"),
        vec![p("u1.vin.gnd"), p("u1.vin.vcc")]
    );
}

#[test]
fn connecting_interfaces_joins_members_and_fields() {
    let mut d = library();
    d.instantiate(p("u1"), "Ldo", S).expect("u1");
    d.connect(p("u1.vout"), p("rail"), S).expect("connect");
    let links: Vec<(String, String)> = d
        .net_links()
        .iter()
        .map(|l| (l.a.to_string(), l.b.to_string()))
        .collect();
    assert_eq!(
        links,
        [
            ("rail.gnd".to_owned(), "u1.vout.gnd".to_owned()),
            ("rail.vcc".to_owned(), "u1.vout.vcc".to_owned())
        ]
    );
    assert_eq!(
        d.field_links().iter().next(),
        Some(&Link::new(p("rail.voltage"), p("u1.vout.voltage"), S))
    );
}

#[test]
fn shapes_must_match() {
    let mut d = library();
    d.instantiate(p("u1"), "Ldo", S).expect("u1");
    assert_eq!(
        d.connect(p("gnd"), p("u1.vin"), S)
            .expect_err("net vs power")
            .code(),
        "model.shape_mismatch"
    );
    d.instantiate_array(p("led"), "Led", 2, S).expect("leds");
    assert_eq!(
        d.connect(p("data"), p("led.anode"), S)
            .expect_err("3 vs 2")
            .code(),
        "model.shape_mismatch"
    );
    assert_eq!(
        d.connect(p("nope"), p("gnd"), S).expect_err("unknown").code(),
        "model.unknown_object"
    );
}

#[test]
fn collections_connect_element_wise_and_a_net_to_every_element() {
    let mut d = library();
    d.instantiate_array(p("led"), "Led", 3, S).expect("leds");
    d.connect(p("data"), p("led.anode"), S).expect("element-wise");
    d.connect(p("led.cathode"), p("gnd"), S).expect("broadcast");
    let links: Vec<String> = d.net_links().iter().map(|l| format!("{}~{}", l.a, l.b)).collect();
    assert_eq!(
        links,
        [
            "data[0]~led[0].anode",
            "data[1]~led[1].anode",
            "data[2]~led[2].anode",
            "gnd~led[0].cathode",
            "gnd~led[1].cathode",
            "gnd~led[2].cathode",
        ]
    );
}

#[test]
fn keyed_collections_use_keys_in_order() {
    let mut d = library();
    let keys = ["out", "in", "mid"].map(|k| Key::Name(k.into()));
    d.instantiate_keyed(p("tap"), "Led", keys, S).expect("taps");
    let instances: Vec<String> = d.instances().keys().map(ToString::to_string).collect();
    assert_eq!(instances, ["", "tap[\"in\"]", "tap[\"mid\"]", "tap[\"out\"]"]);
    d.connect(p("tap.anode"), p("gnd"), S).expect("broadcast");
    assert_eq!(d.net_links().len(), 3);
}

#[test]
fn params_narrow_their_field_and_keep_the_value() {
    let mut d = library();
    d.instantiate(p("r1"), "Resistor", S).expect("r1");
    let value = Value::range(Range::Span {
        min: Some(Value::quantity(OHM, Interval::point(9.9e3))),
        max: Some(Value::quantity(OHM, Interval::point(10.1e3))),
        nominal: Some(Value::quantity(OHM, Interval::point(10e3))),
    });
    d.set_param(&p("r1"), "value", value.clone(), Origin::stated(S))
        .expect("param");
    let field = d.field(&p("r1.value")).expect("field");
    assert_eq!(field.value().hull(), Some(Interval::new(9.9e3, 10.1e3).into()));
    assert_eq!(
        d.instance(&p("r1")).and_then(|i| i.params.get("value")),
        Some(&value)
    );
    let err = d
        .set_param(&p("r1"), "nope", Value::Int(1), Origin::stated(S))
        .expect_err("unknown");
    assert_eq!(err.code(), "model.unknown_field");
    let err = d
        .must(&p("r1.value"), ValueSet::boolean(true), Origin::stated(S))
        .expect_err("kind");
    assert_eq!(err.code(), "model.field_statement");
}

#[test]
fn local_declarations_and_their_fields() {
    let mut d = library();
    d.declare_net(p("vref"), PortType::Net, S).expect("net");
    d.declare_field(p("vref.voltage"), &FieldDecl::new(ValueSet::quantity_any(VOLT)))
        .expect("field");
    assert_eq!(d.nodes().get(&p("vref")).map(|n| n.kind), Some(NodeKind::Net));
    assert_eq!(
        d.declare_net(p("vref"), PortType::Net, S)
            .expect_err("dup")
            .code(),
        "model.duplicate_path"
    );
    let err = d
        .declare_field(p("nope.voltage"), &FieldDecl::new(ValueSet::Any))
        .expect_err("owner");
    assert_eq!(err.code(), "model.unknown_object");
}

#[test]
fn projection_through_a_port_collection_of_interfaces() {
    let mut d = library();
    d.define_component(
        ComponentDef::new("Quad")
            .part()
            .port("ch", PortType::array(PortType::interface("Power"), 2)),
    )
    .expect("Quad");
    d.instantiate(p("u"), "Quad", S).expect("u");
    assert_eq!(
        d.shape(&p("u.ch.vcc")).expect("projection"),
        PortType::array(PortType::Net, 2)
    );
    d.declare_net(p("sig"), PortType::array(PortType::Net, 2), S)
        .expect("sig");
    d.connect(p("u.ch.vcc"), p("sig"), S).expect("element-wise");
    assert!(
        d.net_links()
            .contains(&Link::new(p("sig[0]"), p("u.ch[0].vcc"), S))
    );
    assert!(
        d.net_links()
            .contains(&Link::new(p("sig[1]"), p("u.ch[1].vcc"), S))
    );
    assert!(d.disconnect(&p("sig"), &p("u.ch.vcc")).expect("disconnect"));
    assert!(d.net_links().is_empty());
    // A selector after a collection is not a projection.
    assert!(d.shape(&p("u.ch[0].vcc")).is_ok());
    assert!(d.shape(&p("u.ch.missing")).is_err());
}

fn at(start: u32) -> Span {
    Span::new(FileId(0), start, start + 1)
}

/// A part whose field default does not fit its kind: instantiating it fails after its ports.
fn with_bad_part(d: &mut Design) {
    d.define_component(ComponentDef::new("Bad").part().port("a", PortType::Net).field(
        "v",
        FieldDecl::new(ValueSet::quantity_any(VOLT)).with_default(ValueSet::boolean(true)),
    ))
    .expect("Bad");
}

/// Review finding 7: a failing builder call used to leave its ports behind.
#[test]
fn a_failed_instantiation_leaves_the_design_unchanged() {
    let mut d = library();
    with_bad_part(&mut d);
    let nodes = d.nodes().len();
    let fields = d.fields().len();
    assert_eq!(
        d.instantiate(p("b"), "Bad", S).expect_err("default").code(),
        "model.field_statement"
    );
    assert!(d.instance(&p("b")).is_none());
    assert_eq!((d.nodes().len(), d.fields().len()), (nodes, fields));
    assert!(d.objects().get(&p("b.a")).is_none());
    d.instantiate(p("b"), "Resistor", S)
        .expect("the path is still free");

    assert!(d.instantiate_array(p("bs"), "Bad", 2, S).is_err());
    assert!(d.instances().keys().all(|k| !k.starts_with(&p("bs"))));
    d.instantiate_array(p("bs"), "Led", 2, S)
        .expect("the collection path is still free");
}

/// Review finding 5: a projection used to take the shape of the first element only.
#[test]
fn a_projection_through_elements_of_different_shapes_is_a_mismatch() {
    let mut d = library();
    d.define_component(
        ComponentDef::new("Wide")
            .part()
            .port("a", PortType::array(PortType::Net, 2))
            .port("b", PortType::Net),
    )
    .expect("Wide");
    d.declare_collection(p("r"), "Resistor", Collection::Array(2), S)
        .expect("r");
    d.instantiate(p("r[0]"), "Resistor", S).expect("r[0]");
    d.instantiate(p("r[1]"), "Wide", S).expect("r[1]");
    let err = d.shape(&p("r.a")).expect_err("r[0].a is a net, r[1].a two");
    assert_eq!(err.code(), "model.shape_mismatch");
    assert!(d.connect(p("r.a"), p("gnd"), S).is_err());
    assert_eq!(
        d.shape(&p("r.b")).expect("same shape"),
        PortType::array(PortType::Net, 2)
    );
}

/// Review finding 8: the same connection written twice was two links.
#[test]
fn a_connection_written_twice_is_one_link_with_the_smaller_span() {
    for order in [[at(5), at(2)], [at(2), at(5)]] {
        let mut d = library();
        d.instantiate(p("r"), "Resistor", S).expect("r");
        d.connect(p("r.a"), p("gnd"), order[0]).expect("first");
        d.connect(p("gnd"), p("r.a"), order[1]).expect("second");
        let spans: Vec<Span> = d.connections().iter().map(|l| l.span).collect();
        assert_eq!(spans, [at(2)]);
        assert_eq!(d.net_links().len(), 1);
        assert_eq!(d.net_links().iter().next().map(|l| l.span), Some(at(2)));
        assert!(d.disconnect(&p("r.a"), &p("gnd")).expect("disconnect"));
        assert!(d.connections().is_empty() && d.net_links().is_empty());
    }
}

/// Review finding 9: the `nc` span was the one of the last call.
#[test]
fn nc_keeps_the_smallest_span() {
    for order in [[at(7), at(3)], [at(3), at(7)]] {
        let mut d = library();
        d.instantiate(p("r"), "Resistor", S).expect("r");
        d.nc(&p("r.a"), order[0]).expect("nc");
        d.nc(&p("r.a"), order[1]).expect("nc");
        assert_eq!(d.nodes().get(&p("r.a")).and_then(|n| n.nc), Some(at(3)));
    }
}

/// Review finding 6: defaults were recorded at a detached span.
#[test]
fn a_default_is_recorded_at_its_declaration() {
    let mut d = library();
    d.define_component(
        ComponentDef::new("Reg").part().field(
            "v",
            FieldDecl::new(ValueSet::quantity_any(VOLT))
                .with_default(ValueSet::quantity(VOLT, Interval::point(3.3)))
                .at(at(9)),
        ),
    )
    .expect("Reg");
    d.instantiate(p("u"), "Reg", S).expect("u");
    let field = d.field(&p("u.v")).expect("field");
    let origins: Vec<(OriginKind, Span)> = field
        .bounds()
        .iter()
        .map(|b| (b.origin.kind, b.origin.span))
        .collect();
    assert_eq!(origins, [(OriginKind::Default, at(9))]);
}

#[test]
fn leaf_pairs_expand_like_connect_and_report_mismatches() {
    let mut d = library();
    d.instantiate(p("u1"), "Ldo", S).expect("u1");
    d.instantiate_array(p("led"), "Led", 3, S).expect("leds");
    assert_eq!(
        d.leaf_pairs(&p("u1.vout"), &p("rail")).expect("pairs"),
        [
            (p("u1.vout.gnd"), p("rail.gnd")),
            (p("u1.vout.vcc"), p("rail.vcc"))
        ]
    );
    assert_eq!(
        d.leaf_pairs(&p("led.cathode"), &p("gnd"))
            .expect("broadcast")
            .len(),
        3
    );
    assert_eq!(
        d.leaf_pairs(&p("data"), &p("led[0].anode")).expect("broadcast"),
        [
            (p("data[0]"), p("led[0].anode")),
            (p("data[1]"), p("led[0].anode")),
            (p("data[2]"), p("led[0].anode"))
        ]
    );
    assert_eq!(
        d.leaf_pairs(&p("gnd"), &p("u1.vin"))
            .expect_err("net vs power")
            .code(),
        "model.shape_mismatch"
    );
    assert!(d.connections().is_empty(), "leaf_pairs does not connect");
}
