//! WebAssembly modules on `wasmtime`: the adapter of [`CodeHost`] (spec section 6.7, docs 19 "Security of imported
//! code").
//!
//! A module computes output bytes from input bytes and reaches nothing else: it imports the two functions of the ABI
//! or is refused, every call has a new instance, and fuel, memory, stack and output are limited. Fuel is counted per
//! WebAssembly instruction, NaNs are canonical, threads and relaxed SIMD do not exist, and the module itself counts how
//! deep its calls nest (`instrument`), so output, fuel and errors are those of every other machine. How much code a
//! module may have is limited too, by what it costs to compile.
//!
//! Time is no limit of a build. [`WasmOptions::deadline`] and [`WasmHost::interrupt`] keep an editor responsive; a call
//! they end is [`CodeErrorKind::Interrupted`], which is no result. The compiler cannot be stopped: a call that ends
//! while its module is compiled leaves that to a thread, and a later call finds the module ready.
//!
//! [`CodeErrorKind::Interrupted`]: zap_lang::code::CodeErrorKind::Interrupted

mod cache;
mod call;
mod instrument;

use std::fmt;
use std::hash::Hash as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use wasmtime::{Config, Engine, Linker, OptLevel, Strategy};
use zap_base::num::hash::Fnv1a64;
use zap_lang::code::{CodeError, CodeHost, CodeLimits, MAX_INPUT, ModuleBytes};

use cache::Cache;
use call::Call;

/// The version of the pinned `wasmtime`, part of the cache key.
pub const WASMTIME_VERSION: &str = "52.0.1";

/// The native stack of a module, in bytes: 512 for each slot that a module may use (`instrument::MAX_DEPTH`), of which
/// a value takes at most 16. The system gives a thread only the pages it touches.
const WASM_STACK: usize = 32 << 20;
/// The stack of the thread a call runs on: that of the module, and room for the compiler and the host functions.
const THREAD_STACK: usize = WASM_STACK + (16 << 20);
/// How often a call that waits looks whether it was interrupted.
const WATCH: Duration = Duration::from_millis(20);

/// How calls run. Nothing here changes a result.
#[derive(Clone, Debug)]
pub struct WasmOptions {
    /// Where compiled modules are kept. They are native code that runs unchecked, so this must be a directory only
    /// the user writes to (`~/.cache/zap/wasm`), never one inside a project.
    pub cache_dir: Option<PathBuf>,
    /// Ends a call that runs longer, for previews. `None` for builds.
    pub deadline: Option<Duration>,
    /// Slower to compile, faster to run.
    pub optimize: bool,
    /// Compiles the functions of a module on several threads.
    pub parallel: bool,
}

impl Default for WasmOptions {
    fn default() -> WasmOptions {
        WasmOptions {
            cache_dir: None,
            deadline: None,
            optimize: true,
            parallel: true,
        }
    }
}

/// Runs WebAssembly modules. One host serves any number of threads.
pub struct WasmHost {
    runtime: Arc<Runtime>,
    deadline: Option<Duration>,
    /// Counts [`WasmHost::interrupt`]; a call ends when it is no longer what it was at its start.
    interrupts: Arc<AtomicU64>,
}

/// What the threads of the calls share.
struct Runtime {
    engine: Engine,
    linker: Linker<Call>,
    cache: Cache,
}

impl fmt::Debug for WasmHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WasmHost")
            .field("cache", &self.runtime.cache)
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

/// An error of the runtime that says something about this machine, not about the module.
fn host_error(error: impl fmt::Display) -> CodeError {
    CodeError::host(error.to_string())
}

impl WasmHost {
    pub fn new(options: WasmOptions) -> Result<WasmHost, CodeError> {
        let mut config = Config::new();
        config
            .strategy(Strategy::Cranelift)
            .cranelift_opt_level(if options.optimize {
                OptLevel::Speed
            } else {
                OptLevel::None
            })
            .parallel_compilation(options.parallel)
            .consume_fuel(true)
            .epoch_interruption(true)
            .max_wasm_stack(WASM_STACK)
            // No call is asynchronous, but the runtime wants this one to be no smaller.
            .async_stack_size(WASM_STACK)
            .cranelift_nan_canonicalization(true)
            .wasm_relaxed_simd(false)
            .wasm_multi_memory(false)
            .wasm_memory64(false)
            .wasm_tail_call(false)
            .wasm_custom_page_sizes(false)
            .wasm_wide_arithmetic(false)
            .wasm_backtrace_max_frames(None);
        let engine = Engine::new(&config).map_err(host_error)?;
        let linker = call::linker(&engine).map_err(host_error)?;
        // The hash of everything compiled code depends on: settings, target, features of the processor.
        let mut hash = Fnv1a64::new();
        engine.precompile_compatibility_hash().hash(&mut hash);
        Ok(WasmHost {
            runtime: Arc::new(Runtime {
                cache: Cache::new(options.cache_dir, hash.finish()),
                engine,
                linker,
            }),
            deadline: options.deadline,
            interrupts: Arc::default(),
        })
    }

    /// Ends every running call with [`CodeError::interrupted`].
    pub fn interrupt(&self) {
        self.interrupts.fetch_add(1, Ordering::SeqCst);
        self.runtime.engine.increment_epoch();
    }
}

impl CodeHost for WasmHost {
    fn call(
        &self,
        module: &ModuleBytes,
        function: &str,
        input: &[u8],
        limits: &CodeLimits,
    ) -> Result<Vec<u8>, CodeError> {
        if input.len() > MAX_INPUT {
            return Err(CodeError::size("input", MAX_INPUT));
        }
        let expired = Arc::new(AtomicBool::new(false));
        let cancelled = {
            let (expired, interrupts) = (Arc::clone(&expired), Arc::clone(&self.interrupts));
            let start = interrupts.load(Ordering::SeqCst);
            move || expired.load(Ordering::SeqCst) || interrupts.load(Ordering::SeqCst) != start
        };
        let (done, result) = channel();
        let start = Instant::now();
        let stopped = cancelled.clone();
        let (runtime, module) = (Arc::clone(&self.runtime), module.clone());
        let (function, call) = (function.to_owned(), Call::new(input, limits));
        // A thread of its own: how much stack is left must not depend on the caller, overrunning the stack of the
        // thread would end the process, and the caller must not wait for the compiler once it wants no result.
        thread::Builder::new()
            .name("zap-wasm".to_owned())
            .stack_size(THREAD_STACK)
            .spawn(move || {
                let module = runtime.cache.module(&runtime.engine, &module);
                let output = module.and_then(|module| {
                    call::run(
                        &runtime.engine,
                        &runtime.linker,
                        &module,
                        &function,
                        call,
                        cancelled,
                    )
                });
                // Nobody waits any more after an interrupt.
                let _ = done.send(output);
            })
            .map_err(host_error)?;
        loop {
            match result.recv_timeout(WATCH) {
                Ok(output) => return output,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(CodeError::host("the runtime panicked".to_owned()));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.deadline.is_some_and(|deadline| start.elapsed() >= deadline) {
                expired.store(true, Ordering::SeqCst);
                self.runtime.engine.increment_epoch();
            }
            if stopped() {
                return Err(CodeError::interrupted());
            }
        }
    }
}
