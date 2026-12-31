//! One call: a new store and instance, the two host functions, the limits.

use wasmtime::{
    Caller, Engine, Error, ExternType, FuncType, Linker, Module, ResourceLimiter, Store, Trap,
    UpdateDeadline, ValType,
};
use zap_base::abi;
use zap_lang::code::{CodeError, CodeLimits, MAX_OUTPUT};

use crate::host_error;
use crate::instrument::{DEPTH_EXPORT, MAX_DEPTH};

/// The most entries of a table; they lie outside the linear memory.
const MAX_TABLE: usize = 100_000;

/// The state of a call.
pub(crate) struct Call {
    input: Vec<u8>,
    output: Option<Vec<u8>>,
    limits: CodeLimits,
    /// Why the host ended the call, where the trap does not say it.
    stopped: Option<CodeError>,
}

impl Call {
    pub(crate) fn new(input: &[u8], limits: &CodeLimits) -> Call {
        Call {
            input: input.to_vec(),
            output: None,
            limits: *limits,
            stopped: None,
        }
    }

    fn stop(&mut self, reason: CodeError) -> Error {
        self.stopped = Some(reason);
        Error::msg("stopped by the host")
    }
}

impl ResourceLimiter for Call {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if maximum.is_some_and(|maximum| desired > maximum) {
            // The module's own limit: `memory.grow` returns -1.
            return Ok(false);
        }
        let limit = self.limits.memory();
        if desired as u64 > limit {
            return Err(self.stop(CodeError::memory(limit)));
        }
        Ok(true)
    }

    fn memory_grow_failed(&mut self, error: Error) -> wasmtime::Result<()> {
        // Within the limit, so another machine would have had it.
        Err(self.stop(host_error(error)))
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > MAX_TABLE {
            return Err(self.stop(CodeError::memory(self.limits.memory())));
        }
        Ok(true)
    }

    fn table_grow_failed(&mut self, error: Error) -> wasmtime::Result<()> {
        Err(self.stop(host_error(error)))
    }
}

/// Takes one unit of fuel per byte the host copies, as for the copies of the module.
fn charge(caller: &mut Caller<'_, Call>, bytes: usize) -> wasmtime::Result<()> {
    match caller.get_fuel()?.checked_sub(bytes as u64) {
        Some(rest) => caller.set_fuel(rest),
        None => {
            caller.set_fuel(0)?;
            Err(Trap::OutOfFuel.into())
        }
    }
}

/// The bytes of the module's memory at `ptr`, and the state of the call.
fn memory<'a>(
    caller: &'a mut Caller<'_, Call>,
    ptr: i32,
    len: usize,
) -> wasmtime::Result<(&'a mut [u8], &'a mut Call)> {
    let memory = caller
        .get_export(abi::MEMORY_EXPORT)
        .and_then(|export| export.into_memory())
        .ok_or(Trap::MemoryOutOfBounds)?;
    let (bytes, call) = memory.data_and_store_mut(caller);
    // Addresses are unsigned.
    let start = ptr as u32 as usize;
    let range = start..start.saturating_add(len);
    Ok((bytes.get_mut(range).ok_or(Trap::MemoryOutOfBounds)?, call))
}

fn read_input(mut caller: Caller<'_, Call>, ptr: i32) -> wasmtime::Result<()> {
    let len = caller.data().input.len();
    charge(&mut caller, len)?;
    let (bytes, call) = memory(&mut caller, ptr, len)?;
    bytes.copy_from_slice(&call.input);
    Ok(())
}

fn write_output(mut caller: Caller<'_, Call>, ptr: i32, len: i32) -> wasmtime::Result<()> {
    if caller.data().output.is_some() {
        return Err(caller
            .data_mut()
            .stop(CodeError::protocol("the module writes its output twice")));
    }
    let len = len as u32 as usize;
    if len > MAX_OUTPUT {
        return Err(caller.data_mut().stop(CodeError::size("output", MAX_OUTPUT)));
    }
    charge(&mut caller, len)?;
    let (bytes, call) = memory(&mut caller, ptr, len)?;
    call.output = Some(bytes.to_vec());
    Ok(())
}

pub(crate) fn linker(engine: &Engine) -> wasmtime::Result<Linker<Call>> {
    let mut linker = Linker::new(engine);
    linker.func_wrap(abi::IMPORT_MODULE, abi::READ_INPUT, read_input)?;
    linker.func_wrap(abi::IMPORT_MODULE, abi::WRITE_OUTPUT, write_output)?;
    Ok(linker)
}

/// Whether `ty` takes `params` values and returns `results`, all `i32`.
fn takes(ty: &FuncType, params: usize, results: usize) -> bool {
    ty.params().len() == params
        && ty.results().len() == results
        && ty.params().chain(ty.results()).all(|t| matches!(t, ValType::I32))
}

/// Refuses every import but the two functions of the ABI.
pub(crate) fn check_imports(module: &Module) -> Result<(), CodeError> {
    for import in module.imports() {
        let params = match (import.module(), import.name()) {
            (abi::IMPORT_MODULE, abi::READ_INPUT) => 1,
            (abi::IMPORT_MODULE, abi::WRITE_OUTPUT) => 2,
            _ => 0,
        };
        let known = params > 0 && matches!(import.ty(), ExternType::Func(ty) if takes(&ty, params, 0));
        if !known {
            return Err(CodeError::import(
                import.module().to_owned(),
                import.name().to_owned(),
            ));
        }
    }
    Ok(())
}

fn check_exports(module: &Module, function: &str) -> Result<(), CodeError> {
    let func = |name: &str, params| matches!(module.get_export(name), Some(ExternType::Func(ty)) if takes(&ty, params, 1));
    if !matches!(module.get_export(abi::MEMORY_EXPORT), Some(ExternType::Memory(_))) {
        return Err(CodeError::export(abi::MEMORY_EXPORT.to_owned(), "a memory"));
    }
    if !func(abi::VERSION_EXPORT, 0) {
        return Err(CodeError::export(
            abi::VERSION_EXPORT.to_owned(),
            "a function () -> i32",
        ));
    }
    if !func(function, 1) {
        return Err(CodeError::export(function.to_owned(), "a function (i32) -> i32"));
    }
    Ok(())
}

/// Runs `function` on the input of `call`. `cancelled` is asked whenever the epoch of the engine advances.
pub(crate) fn run(
    engine: &Engine,
    linker: &Linker<Call>,
    module: &Module,
    function: &str,
    call: Call,
    cancelled: impl Fn() -> bool + Clone + Send + Sync + 'static,
) -> Result<Vec<u8>, CodeError> {
    check_exports(module, function)?;
    let limits = call.limits;
    let len = i32::try_from(call.input.len()).map_err(host_error)?;
    let mut store = Store::try_new(engine, call).map_err(host_error)?;
    store.limiter(|call| call);
    store.set_fuel(limits.fuel()).map_err(host_error)?;
    let ask = cancelled.clone();
    store.epoch_deadline_callback(move |_| {
        Ok(if ask() {
            UpdateDeadline::Interrupt
        } else {
            UpdateDeadline::Continue(1)
        })
    });
    store.set_epoch_deadline(1);
    // An epoch that advanced before the deadline was set would go unnoticed.
    if cancelled() {
        return Err(CodeError::interrupted());
    }

    let mut depth = None;
    let status = (|| {
        let instance = linker.instantiate(&mut store, module)?;
        depth = instance.get_global(&mut store, DEPTH_EXPORT);
        let version = instance
            .get_typed_func::<(), i32>(&mut store, abi::VERSION_EXPORT)?
            .call(&mut store, ())?;
        if version != abi::VERSION {
            let reason = CodeError::export(abi::VERSION_EXPORT.to_owned(), "version 1");
            return Err(store.data_mut().stop(reason));
        }
        instance
            .get_typed_func::<i32, i32>(&mut store, function)?
            .call(&mut store, len)
    })();
    // The code that counts the depth stops with `unreachable`, as a module may for reasons of its own.
    let depth = depth.and_then(|global| global.get(&mut store).i32());
    let nested = depth.is_some_and(|depth| depth > MAX_DEPTH);
    let call = store.data_mut();
    let status = match status {
        Ok(status) => status,
        Err(error) => {
            return Err(match (call.stopped.take(), error.downcast_ref::<Trap>()) {
                (Some(reason), _) => reason,
                (None, Some(Trap::OutOfFuel)) => CodeError::fuel(limits.fuel()),
                (None, Some(Trap::UnreachableCodeReached)) if nested => CodeError::stack(),
                // Below the limit that the module counts: the frames of this machine are too large.
                (None, Some(Trap::StackOverflow)) => {
                    CodeError::host("the native stack is too small".to_owned())
                }
                (None, Some(Trap::Interrupt)) => CodeError::interrupted(),
                (None, Some(trap)) => CodeError::trap(trap.to_string()),
                (None, None) => host_error(error),
            });
        }
    };
    let Some(output) = call.output.take() else {
        return Err(CodeError::protocol("the module writes no output"));
    };
    match status {
        abi::OK => Ok(output),
        abi::FAILED => Err(match String::from_utf8(output) {
            Ok(message) => CodeError::failed(message),
            Err(_) => CodeError::protocol("the message of the module is not UTF-8"),
        }),
        _ => Err(CodeError::protocol("the function returns neither 0 nor 1")),
    }
}
