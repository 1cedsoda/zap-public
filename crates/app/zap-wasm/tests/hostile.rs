//! Modules that misbehave, written as WebAssembly text: each gives a stated error, and the host goes on.
#![allow(clippy::unwrap_used)]

use std::thread;
use std::time::{Duration, Instant};

use zap_base::world::ContentHash;
use zap_lang::code::{CodeError, CodeErrorKind, CodeHost, CodeLimits, MAX_OUTPUT, ModuleBytes};
use zap_wasm::{WasmHost, WasmOptions};

fn host() -> WasmHost {
    WasmHost::new(WasmOptions::default()).unwrap()
}

fn module(text: &str) -> ModuleBytes {
    let bytes = wat::parse_str(text).unwrap();
    let hash = ContentHash::of(&bytes);
    ModuleBytes::verified(bytes, hash).unwrap()
}

/// A module that follows the ABI, with `f` as the body of its function and `extra` definitions.
fn with(extra: &str, f: &str) -> ModuleBytes {
    module(&format!(
        r#"(module
            (import "zap_abi" "read_input" (func $read (param i32)))
            (import "zap_abi" "write_output" (func $write (param i32 i32)))
            (memory (export "memory") 1)
            {extra}
            (func (export "zap_abi_version") (result i32) i32.const 1)
            (func (export "f") (param $len i32) (result i32) {f}))"#
    ))
}

fn run(module: &ModuleBytes) -> Result<Vec<u8>, CodeError> {
    let limits = CodeLimits::new(Some(10_000_000), Some(16 << 20));
    host().call(module, "f", b"input", &limits)
}

const ECHO: &str = "(call $read (i32.const 8)) (call $write (i32.const 8) (local.get $len)) (i32.const 0)";

macro_rules! assert_error {
    ($result:expr, $pattern:pat $(if $guard:expr)?) => {
        let error = $result.unwrap_err();
        assert!(matches!(error.kind(), $pattern $(if $guard)?), "{error:?}");
    };
}

#[test]
fn a_well_behaved_module_runs() {
    assert_eq!(run(&with("", ECHO)).unwrap(), b"input");
}

#[test]
fn a_loop_runs_out_of_fuel() {
    let endless = with("", "(loop $l (br $l)) (i32.const 0)");
    assert_error!(run(&endless), CodeErrorKind::Fuel { limit: 10_000_000 });
    // Also at instantiation, and in the function that names the version.
    let start = with("(func $s (loop $l (br $l))) (start $s)", ECHO);
    assert_error!(run(&start), CodeErrorKind::Fuel { .. });
}

/// The least fuel a call needs is one number, whatever the compiler does; that is what "exact" means.
#[test]
fn fuel_is_exact() {
    let work = with(
        "",
        &format!(
            "(local $i i32) (loop $l
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br_if $l (i32.lt_u (local.get $i) (i32.const 1000)))) {ECHO}"
        ),
    );
    let least = |options: WasmOptions| {
        let host = WasmHost::new(options).unwrap();
        let enough = |fuel| {
            host.call(&work, "f", b"input", &CodeLimits::new(Some(fuel), None))
                .is_ok()
        };
        let (mut lo, mut hi) = (0, 1_000_000);
        assert!(enough(hi));
        while hi - lo > 1 {
            let mid = u64::midpoint(lo, hi);
            if enough(mid) { hi = mid } else { lo = mid }
        }
        hi
    };
    let fast = least(WasmOptions::default());
    let plain = least(WasmOptions {
        optimize: false,
        parallel: false,
        ..WasmOptions::default()
    });
    assert_eq!(fast, plain);
    // Eight instructions per turn of the loop, ten bytes copied, eight instructions around them.
    assert_eq!(fast, 8018, "a new count is a change of the toolchain");
}

#[test]
fn bulk_copies_cost_fuel_by_the_byte() {
    // 1000 fills of 64 KiB are few instructions and much work.
    let fills = with(
        "",
        "(local $i i32) (loop $l
            (memory.fill (i32.const 0) (i32.const 1) (i32.const 65536))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br_if $l (i32.lt_u (local.get $i) (i32.const 1000)))) (i32.const 0)",
    );
    assert_error!(run(&fills), CodeErrorKind::Fuel { .. });
    let reads = with("", "(loop $l (call $read (i32.const 8)) (br $l)) (i32.const 0)");
    let limits = CodeLimits::new(Some(10_000_000), None);
    let start = Instant::now();
    assert_error!(
        host().call(&reads, "f", &[0; 60_000], &limits),
        CodeErrorKind::Fuel { .. }
    );
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_memory_bomb_hits_the_limit() {
    let grow = with(
        "",
        "(loop $l (drop (memory.grow (i32.const 16))) (br $l)) (i32.const 0)",
    );
    assert_error!(run(&grow), CodeErrorKind::Memory { limit } if *limit == 16 << 20);
    let born_large = module(
        r#"(module (memory (export "memory") 1024)
            (func (export "zap_abi_version") (result i32) i32.const 1)
            (func (export "f") (param i32) (result i32) i32.const 0))"#,
    );
    assert_error!(run(&born_large), CodeErrorKind::Memory { .. });
    let table = with("(table 1000000 funcref)", ECHO);
    assert_error!(run(&table), CodeErrorKind::Memory { .. });
}

#[test]
fn a_huge_output_is_refused() {
    let claim = |len: i64| {
        with(
            "",
            &format!("(call $write (i32.const 0) (i32.const {len})) (i32.const 0)"),
        )
    };
    assert_error!(
        run(&claim(-1)),
        CodeErrorKind::Size {
            what: "output",
            limit: MAX_OUTPUT
        }
    );
    // More than the memory has, less than the limit.
    assert_error!(run(&claim(1 << 20)), CodeErrorKind::Trap { .. });
    let outside = with("", "(call $write (i32.const -4) (i32.const 8)) (i32.const 0)");
    assert_error!(run(&outside), CodeErrorKind::Trap { .. });
    let read_outside = with("", "(call $read (i32.const -2)) (i32.const 0)");
    assert_error!(run(&read_outside), CodeErrorKind::Trap { .. });
}

#[test]
fn deep_recursion_ends_the_call_not_the_process() {
    let deep = with(
        "(func $r (param i64) (result i64) (i64.add (i64.const 1) (call $r (i64.add (local.get 0) (i64.const 1)))))",
        "(drop (call $r (i64.const 0))) (i32.const 0)",
    );
    // From a thread with a small stack, too.
    let call = move || host().call(&deep, "f", b"", &CodeLimits::default());
    let small = thread::Builder::new().stack_size(256 << 10).spawn(call).unwrap();
    assert_error!(small.join().unwrap(), CodeErrorKind::Stack);
}

#[test]
fn other_imports_are_refused() {
    for (import, name) in [
        (
            r#"(import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))"#,
            "fd_write",
        ),
        (r#"(import "zap_abi" "clock" (func (result i64)))"#, "clock"),
        (r#"(import "env" "memory" (memory 1))"#, "memory"),
        // The right name with another signature or kind.
        (
            r#"(import "zap_abi" "read_input" (func (param i64)))"#,
            "read_input",
        ),
        (
            r#"(import "zap_abi" "write_output" (func (param i32 i32) (result i32)))"#,
            "write_output",
        ),
        (r#"(import "zap_abi" "read_input" (global i32))"#, "read_input"),
    ] {
        let module = module(&format!(
            r#"(module {import}
                (func (export "zap_abi_version") (result i32) i32.const 1)
                (func (export "f") (param i32) (result i32) i32.const 0))"#
        ));
        assert_error!(run(&module), CodeErrorKind::Import { name: n, .. } if n == name);
    }
}

#[test]
fn exports_have_their_signature() {
    let version = |version: &str, f: &str| {
        module(&format!(
            r#"(module (memory (export "memory") 1)
                (func (export "zap_abi_version") {version}) (func (export "f") {f}))"#
        ))
    };
    let (one, f) = ("(result i32) i32.const 1", "(param i32) (result i32) i32.const 0");
    for (module, missing) in [
        (version("(result i32) i32.const 2", f), "zap_abi_version"),
        (version("(result i64) i64.const 1", f), "zap_abi_version"),
        (version(one, "(result i32) i32.const 0"), "f"),
        (module("(module)"), "memory"),
    ] {
        assert_error!(run(&module), CodeErrorKind::Export { name, .. } if name == missing);
    }
    let missing = host().call(&with("", ECHO), "g", b"", &CodeLimits::default());
    assert_error!(missing, CodeErrorKind::Export { name, .. } if name == "g");
}

#[test]
fn the_protocol_is_checked() {
    for (f, reason) in [
        ("(i32.const 0)", "the module writes no output"),
        (
            "(call $write (i32.const 0) (i32.const 1)) (call $write (i32.const 0) (i32.const 1)) (i32.const 0)",
            "the module writes its output twice",
        ),
        (
            "(call $write (i32.const 0) (i32.const 1)) (i32.const 7)",
            "the function returns neither 0 nor 1",
        ),
        (
            "(i32.store8 (i32.const 0) (i32.const 255)) (call $write (i32.const 0) (i32.const 1)) (i32.const 1)",
            "the message of the module is not UTF-8",
        ),
    ] {
        assert_error!(run(&with("", f)), CodeErrorKind::Protocol { message } if *message == reason);
    }
    let message = with(
        r#"(data (i32.const 0) "too long")"#,
        "(call $write (i32.const 0) (i32.const 8)) (i32.const 1)",
    );
    assert_error!(run(&message), CodeErrorKind::Failed { message } if message == "too long");
    let trap = with("", "unreachable");
    assert_error!(run(&trap), CodeErrorKind::Trap { .. });
}

#[test]
fn threads_and_nondeterministic_instructions_do_not_exist() {
    let refused = [
        "(module (memory (export \"memory\") 1 1 shared))",
        "(module (memory 1) (func (drop (i32.atomic.load (i32.const 0)))))",
        "(module (func (param v128 v128 v128) (result v128)
            (f32x4.relaxed_madd (local.get 0) (local.get 1) (local.get 2))))",
        "(module (memory i64 1))",
        "(module (memory 1) (memory 1))",
    ];
    for text in refused {
        assert_error!(run(&module(text)), CodeErrorKind::Invalid { .. });
    }
    let garbage = b"(module)".to_vec();
    let hash = ContentHash::of(&garbage);
    assert_error!(
        run(&ModuleBytes::verified(garbage, hash).unwrap()),
        CodeErrorKind::Invalid { .. }
    );
}

#[test]
fn nans_are_canonical() {
    // The payload of 0/0 differs between processors, and one that comes in is not passed on.
    let nan = with(
        "",
        "(f64.store (i32.const 0) (f64.div (f64.const 0) (f64.const 0)))
         (f32.store (i32.const 8) (f32.add (f32.const nan:0x200001) (f32.const 1)))
         (call $write (i32.const 0) (i32.const 12)) (i32.const 0)",
    );
    let bytes = [
        f64::from_bits(0x7ff8 << 48).to_le_bytes().as_slice(),
        &0x7fc0_0000u32.to_le_bytes(),
    ]
    .concat();
    assert_eq!(run(&nan).unwrap(), bytes);
}

/// Every call has a new instance: nothing is left of the call before.
#[test]
fn calls_share_nothing() {
    let counter = with(
        "(global $n (mut i32) (i32.const 0))",
        "(global.set $n (i32.add (global.get $n) (i32.const 1)))
         (i32.store8 (i32.const 0) (i32.add (global.get $n) (i32.load8_u (i32.const 0))))
         (call $write (i32.const 0) (i32.const 1)) (i32.const 0)",
    );
    let host = host();
    for _ in 0..3 {
        let limits = CodeLimits::default();
        assert_eq!(host.call(&counter, "f", b"", &limits).unwrap(), [1]);
    }
}

#[test]
fn time_cancels_and_is_no_result() {
    let endless = with("", "(loop $l (br $l)) (i32.const 0)");
    let limits = CodeLimits::new(Some(CodeLimits::MAX_FUEL), None);
    let impatient = WasmHost::new(WasmOptions {
        deadline: Some(Duration::from_millis(200)),
        ..WasmOptions::default()
    })
    .unwrap();
    let error = impatient.call(&endless, "f", b"", &limits).unwrap_err();
    assert!(matches!(error.kind(), CodeErrorKind::Interrupted));
    assert!(!error.is_result());
    // The host serves the next call.
    assert_eq!(impatient.call(&with("", ECHO), "f", b"x", &limits).unwrap(), b"x");

    let host = host();
    thread::scope(|scope| {
        let call = scope.spawn(|| host.call(&endless, "f", b"", &limits));
        // One interrupt ends the calls that run by then, so ask until it runs.
        while !call.is_finished() {
            host.interrupt();
            thread::sleep(Duration::from_millis(10));
        }
        assert_error!(call.join().unwrap(), CodeErrorKind::Interrupted);
    });
}
