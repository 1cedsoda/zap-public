#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `extern .. from wasm(..)` through the query core: what the module gets, what becomes of its result, who may run.
//! The host here is a table of functions; `zap-wasm` has the tests of the real one.
#![cfg(feature = "comemo")]

use std::collections::BTreeSet;
use std::sync::Mutex;

use zap_base::abi::{Cbor, Curve, Encode, Fact, Fragment, Quantity, Region};
use zap_base::diag::Diagnostic;
use zap_base::num::{Nm, Point2};
use zap_base::world::{ContentHash, MemoryWorld, Root, VPath, World};
use zap_lang::code::{CodeError, CodeHost, CodeLimits, Memo, ModuleBytes};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::context;
use zap_lang::query::design::{self, Design};
use zap_lang::query::external::{Modules, Standing, Trust};
use zap_lang::query::outside::Outside;
use zap_lang::query::path::Path;
use zap_lang::query::value::{Geometry, Value};
use zap_lang::query::world::World as Values;
use zap_lang::{check, incr};

type Answer = Box<dyn Fn(&Cbor) -> Result<Cbor, CodeError> + Send + Sync>;

/// Answers every call with one function and writes down the inputs.
struct Table {
    answer: Answer,
    inputs: Mutex<Vec<(String, Cbor)>>,
}

impl std::fmt::Debug for Table {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Table")
    }
}

impl CodeHost for Table {
    fn call(
        &self,
        _: &ModuleBytes,
        function: &str,
        input: &[u8],
        _: &CodeLimits,
    ) -> Result<Vec<u8>, CodeError> {
        let input = Cbor::from_bytes(input).unwrap();
        self.inputs
            .lock()
            .unwrap()
            .push((function.to_owned(), input.clone()));
        (self.answer)(&input).map(|c| c.to_bytes())
    }
}

fn table(answer: impl Fn(&Cbor) -> Result<Cbor, CodeError> + Send + Sync + 'static) -> Table {
    Table {
        answer: Box::new(answer),
        inputs: Mutex::default(),
    }
}

const MODULE: &str = "the bytes of a module";

fn hash(text: &str) -> ContentHash {
    ContentHash::of(text.as_bytes())
}

fn trusted() -> Trust {
    Trust {
        project: BTreeSet::from([hash(MODULE)]),
        personal: BTreeSet::new(),
    }
}

fn world(source: &str, module: Option<&str>) -> ProjectWorld<MemoryWorld> {
    let source = source.replace("HASH", &hash(MODULE).to_string());
    let mut world = MemoryWorld::builder().file("src/main.zap", source);
    if let Some(module) = module {
        world = world.file("src/lib/m.wasm", module);
    }
    ProjectWorld::new(world.build().unwrap(), embedded())
}

/// Builds from the caches and from scratch, which must agree.
fn build(world: &dyn World, modules: Modules<'_>) -> (Option<Design>, Vec<Diagnostic>) {
    let id = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let links = ProjectLinks::default();
    let outside = Outside {
        world: Some(world),
        modules,
        ..Outside::default()
    };
    let checked = check(world, id, &links);
    assert_eq!(checked.diagnostics, [], "the front end");
    let cold = design::check_with(&checked, outside);
    let program = incr::check(world, id, &links);
    let context = context::default(&program.checked.program);
    let warm = incr::build(&program, context, outside, &[], &[], None);
    assert_eq!(cold, warm);
    warm
}

fn codes(found: &[Diagnostic]) -> Vec<&str> {
    found.iter().map(|d| d.code.as_str()).collect()
}

const COIL: &str = r#"
use std::units::*
use std::electrical::Net
use std::layers::*
use std::geometry::Point
extern module Coil(l: Inductance, layer: Layer = inner(2), turns: Option<Int> = None, at: Point = (1mm, 2mm)) -> [layout] from wasm("lib/m.wasm", sha256: "HASH") {
  port a: Net
  port b: Net
  out width: Length
  out label: String
}
"#;

fn main_of(call: &str) -> String {
    format!(
        "{COIL}\nmodule Main() {{\n  net x\n  net y\n  let c = {call} {{ a: x, b: y }}\n  assert c.width >= 2mm\n}}\n"
    )
}

fn millimetres(n: i64) -> Quantity {
    let bound = zap_base::num::Rational::new(i128::from(n), 1000).unwrap();
    Quantity::point(zap_base::num::Bound::Exact(bound))
}

fn square() -> Region {
    let corner = |x, y| Point2::new(Nm(x), Nm(y));
    let points = [corner(0, 0), corner(1000, 0), corner(1000, 1000), corner(0, 1000)];
    Region(vec![Curve::polyline(&points, true).unwrap()])
}

fn copper(port: &str) -> Fact {
    Fact::new("Copper")
        .named("winding")
        .field("net", port)
        .field("layer", "top")
        .field("shape", &square())
}

fn coil() -> Fragment {
    Fragment::default()
        .out("width", &millimetres(3))
        .out("label", "L 1")
        .fact(copper("a"))
}

fn answers(fragment: Fragment) -> Table {
    table(move |_| Ok(fragment.encode()))
}

fn with<'a>(host: &'a dyn CodeHost, trust: &'a Trust) -> Modules<'a> {
    Modules {
        host: Some(host),
        limits: CodeLimits::default(),
        trust: Some(trust),
    }
}

#[test]
fn a_module_gives_outs_and_facts() {
    let host = answers(coil());
    let trust = trusted();
    let world = world(&main_of("Coil(l: 1µH ± 10%)"), Some(MODULE));
    let (design, found) = build(&world, with(&host, &trust));
    assert_eq!(found, []);
    let design = design.unwrap();
    let c = design.instance(&Path::name("c")).unwrap();
    let fragment = &design.instances[c].fragment;
    assert_eq!(fragment.member("label"), Some(&Value::text("L 1")));
    let fact = fragment.facts.iter().next().unwrap();
    assert_eq!(
        (fact.identity.to_string().as_str(), &*fact.facet),
        ("#winding", "layout")
    );
    assert_eq!(fact.value.field("net"), fragment.member("a"));
    let Some(Value::Geometry(shape)) = fact.value.field("shape") else {
        panic!()
    };
    assert!(matches!(&**shape, Geometry::Region(r) if r.outlines().len() == 1));

    // Every parameter by name, as spec 6.7 writes it.
    let inputs = host.inputs.lock().unwrap();
    let (function, Cbor::Map(input)) = &inputs[0] else {
        panic!()
    };
    assert_eq!(function, "Coil");
    let field = |name: &str| &input.iter().find(|(k, _)| *k == Cbor::text(name)).unwrap().1;
    assert_eq!(
        field("layer"),
        &Cbor::map([("inner", Cbor::Array(vec![2i64.encode()]))])
    );
    assert_eq!(field("turns"), &Cbor::Null);
    assert_eq!(field("at"), &Point2::new(Nm(1_000_000), Nm(2_000_000)).encode());
    assert!(
        matches!(field("l"), Cbor::Map(entries) if entries.len() == 2),
        "a set and a nominal"
    );
}

/// `[code]` and a part of the message, at the line of the instance.
fn refused(world: &dyn World, modules: Modules<'_>, code: &str, part: &str) {
    let (_, found) = build(world, modules);
    assert_eq!(codes(&found), [code], "{found:#?}");
    assert!(
        found[0].is_error() && found[0].message.contains(part),
        "{found:#?}"
    );
    let id = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let source = world.source(id).unwrap();
    let before = &source.text()[..found[0].span.start as usize];
    let line = source.text().lines().nth(before.matches('\n').count()).unwrap();
    assert!(line.contains("let c = "), "{line}");
}

#[test]
fn only_the_stated_and_trusted_module_runs() {
    let host = answers(coil());
    let source = main_of("Coil(l: 1µH)");
    let trust = trusted();
    let nobody = Trust::default();
    refused(
        &world(&source, None),
        with(&host, &trust),
        "wasm.missing",
        "src/lib/m.wasm",
    );
    refused(
        &world(&source, Some("other")),
        with(&host, &trust),
        "wasm.missing",
        "not the module",
    );
    refused(
        &world(&source, Some(MODULE)),
        with(&host, &nobody),
        "wasm.untrusted",
        "not trusted",
    );
    refused(
        &world(&source, Some(MODULE)),
        Modules::default(),
        "wasm.untrusted",
        "not trusted",
    );
    assert!(host.inputs.lock().unwrap().is_empty(), "nothing ran");
    let deaf = Modules {
        host: None,
        ..with(&host, &trust)
    };
    refused(
        &world(&source, Some(MODULE)),
        deaf,
        "wasm.host",
        "no WebAssembly runtime",
    );

    // Personal trust runs it too; the standing tells the two apart.
    let personal = Trust {
        personal: BTreeSet::from([hash(MODULE)]),
        ..Trust::default()
    };
    let world = world(&source, Some(MODULE));
    assert_eq!(build(&world, with(&host, &personal)).1, []);
    let id = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let checked = check(&world, id, &ProjectLinks::default());
    for (trust, standing) in [
        (&trust, Standing::Trusted),
        (&personal, Standing::Personal),
        (&nobody, Standing::Untrusted),
    ] {
        let outside = Outside {
            world: Some(&world),
            modules: with(&host, trust),
            ..Outside::default()
        };
        let named = Values::new(&checked).with_outside(outside).external_modules();
        assert_eq!(named.len(), 1);
        assert_eq!((named[0].standing, named[0].size), (standing, MODULE.len()));
        assert_eq!(named[0].hash, Some(hash(MODULE)));
    }
}

#[test]
fn a_wrong_result_is_an_error_of_the_module() {
    // Equal calls of one module give equal results, so every case asks for something else.
    let mut asked = 10;
    let mut next = || {
        asked += 1;
        world(&main_of(&format!("Coil(l: {asked}µH)")), Some(MODULE))
    };
    let trust = trusted();
    let mut twice = coil();
    twice.facts.push(copper("b"));
    for (fragment, code, part) in [
        (coil().out("more", &1i64), "wasm.error", "outs.more"),
        (
            Fragment::default().out("width", &millimetres(1)),
            "wasm.error",
            "outs.label",
        ),
        (coil().out("width", "wide"), "wasm.error", "outs.width"),
        (
            Fragment {
                facts: vec![copper("z")],
                ..coil()
            },
            "wasm.error",
            "facts.0.fields.net",
        ),
        (
            Fragment {
                facts: vec![Fact::new("Copper")],
                ..coil()
            },
            "wasm.error",
            "facts.0.fields.net",
        ),
        (coil().fact(Fact::new("Nothing")), "wasm.error", "facts.1.fact"),
        (
            coil().fact(copper("a").named("o").field("odd", &1i64)),
            "wasm.error",
            "facts.1.fields.odd",
        ),
        (coil().fact(Fact::new("Body")), "kind.facet", "the facet `body`"),
        (twice, "wasm.error", "two facts"),
    ] {
        refused(&next(), with(&answers(fragment), &trust), code, part);
    }
    let failing = table(|_| Err(CodeError::failed("too many turns".to_owned())));
    refused(&next(), with(&failing, &trust), "wasm.error", "too many turns");
    let looping = table(|_| Err(CodeError::fuel(7)));
    refused(&next(), with(&looping, &trust), "wasm.error", "7 units of fuel");
    let importing = table(|_| Err(CodeError::import("env".to_owned(), "clock".to_owned())));
    refused(&next(), with(&importing, &trust), "wasm.import", "env.clock");
    let garbage = table(|_| Ok(Cbor::Null));
    refused(
        &next(),
        with(&garbage, &trust),
        "wasm.error",
        "expected a map by name",
    );
}

/// A value that only the fields give comes too late for structure.
#[test]
fn an_argument_must_be_known() {
    let source = format!(
        "{COIL}\nmodule Main(l: Inductance) {{\n  net x\n  net y\n  let c = Coil(l: l) {{ a: x, b: y }}\n}}\n"
    );
    let host = answers(coil());
    refused(
        &world(&source, Some(MODULE)),
        with(&host, &trusted()),
        "phase.too_late",
        "before the fields settle",
    );
}

#[test]
fn functions_run_where_their_arguments_are_known() {
    let source = r#"
use std::units::*
extern fn double(value: Resistance) -> Resistance from wasm("lib/m.wasm", sha256: "HASH")
let kept = double(100Ω)
module Main() {
  let a = double(200Ω)
  assert a == 400Ω
  assert kept == 200Ω
}
"#;
    let host = table(|input| {
        let Cbor::Map(entries) = input else { panic!() };
        let value = <Quantity as zap_base::abi::Decode>::decode(&entries[0].1).unwrap();
        let double = value.value().unwrap().add(&value.value().unwrap());
        Ok(Quantity::point(double).encode())
    });
    let trust = trusted();
    let world = world(source, Some(MODULE));
    assert_eq!(build(&world, with(&host, &trust)).1, []);
    let nobody = Trust::default();
    let found = build(&world, with(&host, &nobody)).1;
    assert_eq!(codes(&found), ["wasm.untrusted", "wasm.untrusted"]);
}

/// The shape of a STEP file stays in the file, so a module cannot be given its coordinates.
#[test]
fn a_module_takes_no_imported_solid() {
    let source = r#"
use std::units::*
use std::geometry::*
extern fn height(body: Solid) -> Length from wasm("lib/m.wasm", sha256: "HASH")
module Main() {
  let c = height(step("x.step"))
}
"#;
    let source = source.replace("HASH", &hash(MODULE).to_string());
    let files = MemoryWorld::builder()
        .file("src/main.zap", source)
        .file("src/lib/m.wasm", MODULE)
        .file("src/x.step", "a model");
    let world = ProjectWorld::new(files.build().unwrap(), embedded());
    let host = table(|_| panic!("the module does not run"));
    refused(
        &world,
        with(&host, &trusted()),
        "wasm.error",
        "`body`: a precompiled module cannot take an imported solid",
    );
}

/// Trust, limits and the file are inputs: a build after a change of one of them does not use what was made before. A
/// call that the machine ended is made again.
#[test]
fn results_are_kept_by_everything_they_depend_on() {
    let source = main_of("Coil(l: 2µH)");
    let trust = trusted();
    let nobody = Trust::default();
    let here = world(&source, Some(MODULE));
    let host = Memo::new(answers(coil()));
    let calls = || host.host().inputs.lock().unwrap().len();
    assert_eq!(build(&here, with(&host, &trust)).1, []);
    assert_eq!(calls(), 1, "from scratch and from the caches: one call");
    assert_eq!(codes(&build(&here, with(&host, &nobody)).1), ["wasm.untrusted"]);
    assert_eq!(
        codes(&build(&world(&source, None), with(&host, &trust)).1),
        ["wasm.missing"]
    );
    assert_eq!(build(&here, with(&host, &trust)).1, []);
    assert_eq!(calls(), 1);
    let less = Modules {
        limits: CodeLimits::new(Some(5), None),
        ..with(&host, &trust)
    };
    assert_eq!(build(&here, less).1, []);
    assert_eq!(calls(), 2);

    let source = main_of("Coil(l: 3µH)");
    let here = world(&source, Some(MODULE));
    let first = Mutex::new(2);
    let tired = Memo::new(table(move |_| {
        let mut left = first.lock().unwrap();
        if *left == 0 {
            return Ok(coil().encode());
        }
        *left -= 1;
        Err(CodeError::interrupted())
    }));
    assert_eq!(codes(&build(&here, with(&tired, &trust)).1), ["wasm.host"]);
    assert_eq!(build(&here, with(&tired, &trust)).1, []);
}
