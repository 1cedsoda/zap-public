use std::time::Instant;

use super::*;
use wasmtime::{Config, Engine, Instance, Store, Trap, Val};

/// Runs the export `f` of the counted module; the result, and the depth afterwards.
fn run(text: &str, args: &[Val]) -> (Result<Vec<i64>, Trap>, i32) {
    let counted = instrument(&wat::parse_str(text).unwrap()).unwrap();
    let mut config = Config::new();
    config.max_wasm_stack(8 << 20).async_stack_size(8 << 20);
    std::thread::scope(|scope| {
        let builder = std::thread::Builder::new().stack_size(16 << 20);
        let thread = builder.spawn_scoped(scope, || {
            let engine = Engine::new(&config).unwrap();
            let mut store = Store::new(&engine, ());
            let module = wasmtime::Module::from_binary(&engine, &counted).unwrap();
            let instance = Instance::new(&mut store, &module, &[]).unwrap();
            let f = instance.get_func(&mut store, "f").unwrap();
            let mut results = vec![Val::I64(0); f.ty(&store).results().len()];
            let done = f.call(&mut store, args, &mut results);
            let depth = instance.get_global(&mut store, DEPTH_EXPORT).unwrap();
            let depth = depth.get(&mut store).unwrap_i32();
            let numbers = results.iter().map(|v| match v {
                Val::I32(n) => i64::from(*n),
                v => v.unwrap_i64(),
            });
            let numbers = numbers.collect();
            (
                done.map(|()| numbers).map_err(|e| *e.downcast_ref().unwrap()),
                depth,
            )
        });
        thread.unwrap().join().unwrap()
    })
}

/// Every way out of a function gives its slots back, and the results stay what they were.
#[test]
fn every_return_gives_back() {
    let text = r#"(module
        (func $leaf (param i32) (result i32) (i32.add (local.get 0) (i32.const 1)))
        (func $ways (param $n i32) (result i32 i64)
            (drop (call $leaf (i32.const 1)))
            (block $b (result i32 i64)
                (if (i32.eq (local.get $n) (i32.const 0)) (then (return (i32.const 10) (i64.const 11))))
                (if (i32.eq (local.get $n) (i32.const 1)) (then (br 2 (i32.const 20) (i64.const 21))))
                (br_if $b (i32.const 30) (i64.const 31) (i32.eq (local.get $n) (i32.const 2)))
                (drop) (drop)
                (br_table 1 1 1 (i32.const 50) (i64.const 51) (i32.const 2))                unreachable))
        (func $odd (param i32) (result i32)
            (if (result i32) (local.get 0)
                (then (call $even (i32.sub (local.get 0) (i32.const 1)))) (else (i32.const 0))))
        (func $even (param i32) (result i32)
            (if (result i32) (local.get 0)
                (then (call $odd (i32.sub (local.get 0) (i32.const 1)))) (else (i32.const 1))))
        (func (export "f") (param i32) (result i32 i64)
            (drop (call $even (i32.const 1000)))
            (call $ways (local.get 0))))"#;
    // The table of the fourth leaves the function through its label.
    for (n, results) in [(0, [10, 11]), (1, [20, 21]), (2, [30, 31]), (3, [50, 51])] {
        assert_eq!(run(text, &[Val::I32(n)]), (Ok(results.to_vec()), 0), "{n}");
    }
}

/// The depth is a number of the module, not of the machine: the first depth that fails is written here.
#[test]
fn the_depth_is_exact() {
    let recursion = |locals: &str| {
        format!(
            r#"(module (func $r (export "f") (param i32) (result i32) {locals}
                (if (result i32) (local.get 0)
                    (then (i32.add (i32.const 1) (call $r (i32.sub (local.get 0) (i32.const 1)))))
                    (else (i32.const 0)))))"#
        )
    };
    // One parameter, three operands at most and the frame are 12 slots; eight locals more are 20.
    for (locals, slots) in [("", 12), ("(local i64 i64 i64 i64 v128 v128 v128 v128)", 20)] {
        let deepest = MAX_DEPTH / slots - 1;
        let (ok, depth) = run(&recursion(locals), &[Val::I32(deepest)]);
        assert_eq!((ok, depth), (Ok(vec![i64::from(deepest)]), 0));
        let (failed, depth) = run(&recursion(locals), &[Val::I32(deepest + 1)]);
        assert_eq!(failed, Err(Trap::UnreachableCodeReached));
        assert!(depth > MAX_DEPTH);
    }
}

#[test]
fn calls_through_a_table_count() {
    let text = r#"(module (type $t (func (result i32))) (table 1 funcref) (elem (i32.const 0) $r)
        (func $r (export "f") (type $t) (i32.add (i32.const 1) (call_indirect (type $t) (i32.const 0)))))"#;
    let (failed, depth) = run(text, &[]);
    assert_eq!(failed, Err(Trap::UnreachableCodeReached));
    assert!(depth > MAX_DEPTH);
}

/// Sections in every combination keep their order.
#[test]
fn modules_with_few_sections() {
    let calls = "(func $g) (func (export \"f\") (call $g))";
    for more in [
        "",
        "(memory 1) (data (i32.const 0) \"x\")",
        "(memory 1) (data $d \"x\") (func (memory.init $d (i32.const 0) (i32.const 0) (i32.const 1)))",
        "(global i32 (i32.const 1)) (start $g)",
    ] {
        let text = format!("(module {calls} {more})");
        assert_eq!(run(&text, &[]), (Ok(Vec::new()), 0), "{more}");
    }
    let leaf = wat::parse_str("(module (func))").unwrap();
    assert_eq!(instrument(&leaf).unwrap(), leaf);
}

#[test]
fn the_export_is_reserved() {
    let text = format!(
        "(module (func $g) (func (call $g)) (global i32 (i32.const 0)) (export {DEPTH_EXPORT:?} (global 0)))"
    );
    assert!(instrument(&wat::parse_str(text).unwrap()).is_err());
}
#[test]
fn code_that_takes_long_to_compile_is_refused() {
    let blocks = "(if (local.get 0) (then (local.set 0 (i32.const 1))))".repeat(20_000);
    let one = format!("(module (func (param i32) {blocks}))");
    let start = Instant::now();
    let error = instrument(&wat::parse_str(one).unwrap()).unwrap_err();
    assert!(matches!(
        error.kind(),
        zap_lang::code::CodeErrorKind::Size {
            what: "code of one function",
            ..
        }
    ));
    // Refused by reading it, not by compiling it.
    assert!(start.elapsed().as_secs() < 5);
}

/// Modules built to keep a compiler busy: each is refused, or compiled within a time that a person can wait.
#[test]
#[ignore = "a measurement; run it with --release after a new wasmtime"]
#[allow(clippy::print_stdout, reason = "its result is what it prints")]
fn time_to_compile_at_the_limit() {
    let blocks = |locals: usize, n: usize| {
        let sets: String = (0..n)
            .map(|i| {
                let (a, b) = (i % locals, (i * 7 + 1) % locals);
                format!(
                    "(if (local.get {a}) (then (local.set {b} (i32.add (local.get {a}) (local.get {b})))))\n"
                )
            })
            .collect();
        format!(
            "(module (func (param {}) {sets}))",
            "i32 ".repeat(locals.min(1000))
        )
    };
    let straight = |n: usize| {
        let ops = "(local.set 0 (i32.mul (i32.add (local.get 0) (local.get 1)) (i32.const 7)))\n".repeat(n);
        format!("(module (func (param i32 i32) (result i32) {ops} (local.get 0)))")
    };
    let live = |n: usize| {
        let push = "(i32.load (local.get 0))\n".repeat(n);
        let add = "i32.add\n".repeat(n - 1);
        format!("(module (memory 1) (func (param i32) (result i32) {push} {add}))")
    };
    for (name, text) in [
        ("blocks 1000x9000", blocks(1000, 9_000)),
        ("blocks 100x13000", blocks(100, 13_000)),
        ("blocks 10x13000", blocks(10, 13_000)),
        ("straight 300000", straight(300_000)),
        ("live 600000", live(600_000)),
    ] {
        let bytes = wat::parse_str(text).unwrap();
        let start = Instant::now();
        let counted = instrument(&bytes);
        let checked = start.elapsed();
        let Ok(counted) = counted else {
            println!("{name}: refused after {checked:?}");
            continue;
        };
        let start = Instant::now();
        let engine = Engine::default();
        let ok = wasmtime::Module::from_binary(&engine, &counted).is_ok();
        println!(
            "{name}: {} bytes, checked {checked:?}, compiled {:?} {ok}",
            bytes.len(),
            start.elapsed()
        );
    }
}
