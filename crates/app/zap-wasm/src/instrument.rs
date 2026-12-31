//! What a module becomes before it is compiled: checked, bounded, and with a count of how deep its calls nest.
//!
//! The native stack a function takes is a matter of the compiler and the processor, so a limit on it would strike at
//! another depth on another machine. Here the module itself counts slots: one per parameter, local and operand of
//! every function that is running, whatever the compiler makes of them. The native stack is so much larger that it does not
//! strike first; if it ever does, that is an error of the machine and no result.
//!
//! The same pass bounds the work of the compiler, whose time grows faster than the size of a function.

use wasm_encoder::reencode::{Reencode, RoundtripReencoder};
use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, ExportKind, ExportSection, GlobalSection, GlobalType, Instruction,
    Module, RawSection, SectionId, TypeSection, ValType,
};
use wasmparser::{
    FuncValidatorAllocations, FunctionBody, Operator, Parser, Payload, ValidPayload, Validator, WasmFeatures,
};
use zap_lang::code::CodeError;

/// Changes with everything this module does to a module: compiled code is kept under it.
pub(crate) const VERSION: u32 = 1;

/// The export with the slots in use. A module that exports the name itself is refused.
pub(crate) const DEPTH_EXPORT: &str = "zap_abi_depth";
/// The most slots in use at once.
pub(crate) const MAX_DEPTH: i32 = 1 << 16;
/// The slots a call takes besides its values: what it returns to and what it saves.
const FRAME: u32 = 8;

/// The most [`work`] of one function and of a module.
const MAX_FUNCTION_WORK: u64 = 20_000_000;
const MAX_MODULE_WORK: u64 = 100_000_000;

/// How much a function costs to compile, as measured (`time_to_compile_at_the_limit`): the time grows with the
/// instructions, with the locals that are followed through each block, and with the square of the blocks. A million is
/// at most some tenths of a second.
fn work(instructions: u64, blocks: u64, locals: u64) -> u64 {
    10 * instructions + blocks * (locals + blocks / 10)
}

/// The language of a module: WebAssembly 2.0, which is deterministic but for the bits of a NaN.
const FEATURES: WasmFeatures = WasmFeatures::WASM2.union(WasmFeatures::EXTENDED_CONST);

/// A function as the first pass finds it.
struct Function<'a> {
    body: FunctionBody<'a>,
    /// The slots it takes; `None` if it calls no function of the module, so it is the last on the stack.
    slots: Option<i32>,
    results: Vec<wasmparser::ValType>,
}

/// The parts of the module that change.
#[derive(Default)]
struct Counted<'a> {
    functions: Vec<Function<'a>>,
    types: u32,
    globals: u32,
}

fn invalid(error: impl std::fmt::Display) -> CodeError {
    CodeError::invalid(error.to_string())
}

/// The module with its calls counted. The same bytes give the same bytes and the same error on every machine.
pub(crate) fn instrument(module: &[u8]) -> Result<Vec<u8>, CodeError> {
    let counted = check(module)?;
    if counted.functions.iter().all(|f| f.slots.is_none()) {
        return Ok(module.to_vec());
    }
    rewrite(module, &counted)
}

fn check(module: &[u8]) -> Result<Counted<'_>, CodeError> {
    let mut validator = Validator::new_with_features(FEATURES);
    let mut allocations = FuncValidatorAllocations::default();
    let mut out = Counted::default();
    let mut imported = 0;
    let mut total = 0u64;
    for payload in Parser::new(0).parse_all(module) {
        let payload = payload.map_err(invalid)?;
        let checked = validator.payload(&payload).map_err(invalid)?;
        if let Payload::CodeSectionStart { count, .. } = &payload
            && let Some(types) = validator.types(0)
        {
            imported = types.function_count().saturating_sub(*count);
            out.types = types.core_type_count_in_module();
            out.globals = types.global_count();
        }
        let (function, body) = match checked {
            ValidPayload::Func(function, body) => (function, body),
            ValidPayload::Parser(_) => return Err(invalid("a component, not a module")),
            ValidPayload::Ok | ValidPayload::End(_) => continue,
        };
        let index = function.index;
        let mut running = function.into_validator(allocations);
        let mut locals = body.get_binary_reader();
        running.read_locals(&mut locals).map_err(invalid)?;
        let values = running.len_locals();
        let (mut height, mut calls, mut instructions, mut blocks) = (0, false, 0u64, 0u64);
        let mut operators = body.get_operators_reader().map_err(invalid)?;
        while !operators.eof() {
            let (operator, at) = operators.read_with_offset().map_err(invalid)?;
            running.op(at, &operator).map_err(invalid)?;
            height = height.max(running.operand_stack_height());
            blocks += match &operator {
                Operator::Call { function_index } => {
                    calls |= *function_index >= imported;
                    0
                }
                Operator::CallIndirect { .. } => {
                    calls = true;
                    0
                }
                Operator::Block { .. }
                | Operator::Loop { .. }
                | Operator::If { .. }
                | Operator::Else
                | Operator::BrIf { .. } => 1,
                Operator::BrTable { targets } => u64::from(targets.len()) + 1,
                _ => 0,
            };
            instructions += 1;
        }
        operators.finish().map_err(invalid)?;
        allocations = running.into_allocations();
        let work = work(instructions, blocks, u64::from(values));
        if work > MAX_FUNCTION_WORK {
            return Err(CodeError::size(
                "code of one function",
                MAX_FUNCTION_WORK as usize,
            ));
        }
        total += work;
        if total > MAX_MODULE_WORK {
            return Err(CodeError::size("code", MAX_MODULE_WORK as usize));
        }
        let results = validator.types(0).map_or_else(Vec::new, |types| {
            let id = types.core_function_at(index);
            types[id].unwrap_func().results().to_vec()
        });
        // A validated function has at most 50 000 locals, and an operand for every byte of its body.
        let slots = i32::try_from(values.saturating_add(height).saturating_add(FRAME)).unwrap_or(MAX_DEPTH);
        out.functions.push(Function {
            body,
            slots: calls.then_some(slots.min(MAX_DEPTH)),
            results,
        });
    }
    Ok(out)
}

/// The sections of `module` with one more global and its export, and the bodies that count.
fn rewrite(module: &[u8], counted: &Counted<'_>) -> Result<Vec<u8>, CodeError> {
    let mut same = RoundtripReencoder;
    // A block with several results needs a function type for them.
    let mut several: Vec<&[wasmparser::ValType]> = Vec::new();
    for function in counted.functions.iter().filter(|f| f.slots.is_some()) {
        if function.results.len() > 1 && !several.contains(&function.results.as_slice()) {
            several.push(&function.results);
        }
    }
    let mut value_types = Vec::with_capacity(several.len());
    for results in &several {
        let types: Result<Vec<ValType>, _> = results.iter().map(|t| same.val_type(*t)).collect();
        value_types.push(types.map_err(|e| invalid(format!("{e:?}")))?);
    }

    let mut out = Module::new();
    let mut globals = Some(GlobalSection::new());
    let mut exports = Some(ExportSection::new());
    for payload in Parser::new(0).parse_all(module) {
        let payload = payload.map_err(invalid)?;
        let Some((id, range)) = payload.as_section() else {
            continue;
        };
        // Names and other notes for people.
        if id == SectionId::Custom as u8 {
            continue;
        }
        let after = |section: SectionId| order(id) > order(section as u8);
        if after(SectionId::Global)
            && let Some(section) = globals.take()
        {
            out.section(&with_depth(section));
        }
        if after(SectionId::Export)
            && let Some(section) = exports.take()
        {
            out.section(&with_export(section, counted.globals));
        }
        let failed = |e: wasm_encoder::reencode::Error| invalid(format!("{e:?}"));
        match payload {
            Payload::TypeSection(section) => {
                let mut types = TypeSection::new();
                same.parse_type_section(&mut types, section).map_err(failed)?;
                for results in &value_types {
                    types.ty().function([], results.iter().copied());
                }
                out.section(&types);
            }
            Payload::GlobalSection(section) => {
                let mut kept = globals.take().unwrap_or_default();
                same.parse_global_section(&mut kept, section).map_err(failed)?;
                out.section(&with_depth(kept));
            }
            Payload::ExportSection(section) => {
                let mut kept = exports.take().unwrap_or_default();
                for export in section {
                    let export = export.map_err(invalid)?;
                    if export.name == DEPTH_EXPORT {
                        return Err(CodeError::export(DEPTH_EXPORT.to_owned(), "no such export"));
                    }
                    let kind = same.export_kind(export.kind).map_err(failed)?;
                    kept.export(export.name, kind, export.index);
                }
                out.section(&with_export(kept, counted.globals));
            }
            Payload::CodeSectionStart { .. } => {
                let mut code = CodeSection::new();
                for function in &counted.functions {
                    let Some(slots) = function.slots else {
                        code.raw(function.body.as_bytes());
                        continue;
                    };
                    let block = match function.results.as_slice() {
                        [] => BlockType::Empty,
                        [one] => BlockType::Result(same.val_type(*one).map_err(failed)?),
                        many => {
                            let at = several.iter().position(|r| *r == many).unwrap_or(0);
                            BlockType::FunctionType(counted.types + at as u32)
                        }
                    };
                    code.function(
                        &counting(&mut same, &function.body, slots, block, counted.globals)
                            .map_err(failed)?,
                    );
                }
                out.section(&code);
            }
            _ => {
                let data = usize::try_from(range.start)
                    .ok()
                    .zip(usize::try_from(range.end).ok())
                    .and_then(|(start, end)| module.get(start..end))
                    .ok_or_else(|| invalid("a section outside the file"))?;
                out.section(&RawSection { id, data });
            }
        }
    }
    Ok(out.finish())
}

/// The place of a section in a module: the number of data segments stands before the code.
fn order(id: u8) -> u8 {
    const DATA_COUNT: u8 = SectionId::DataCount as u8;
    const CODE: u8 = SectionId::Code as u8;
    const DATA: u8 = SectionId::Data as u8;
    match id {
        DATA_COUNT => CODE,
        CODE => CODE + 1,
        DATA => CODE + 2,
        id => id,
    }
}

fn with_depth(mut globals: GlobalSection) -> GlobalSection {
    let ty = GlobalType {
        val_type: ValType::I32,
        mutable: true,
        shared: false,
    };
    globals.global(ty, &ConstExpr::i32_const(0));
    globals
}

fn with_export(mut exports: ExportSection, global: u32) -> ExportSection {
    exports.export(DEPTH_EXPORT, ExportKind::Global, global);
    exports
}

/// The function with its slots taken at its start and given back wherever it returns. The body becomes a block in the
/// place of the function's own label, so its branches keep their targets. After a trap nothing runs any more.
fn counting(
    same: &mut RoundtripReencoder,
    body: &FunctionBody<'_>,
    slots: i32,
    block: BlockType,
    depth: u32,
) -> Result<wasm_encoder::Function, wasm_encoder::reencode::Error> {
    let give_back = [
        Instruction::GlobalGet(depth),
        Instruction::I32Const(slots),
        Instruction::I32Sub,
        Instruction::GlobalSet(depth),
    ];
    let mut out = same.new_function_with_parsed_locals(body)?;
    for instruction in [
        Instruction::GlobalGet(depth),
        Instruction::I32Const(slots),
        Instruction::I32Add,
        Instruction::GlobalSet(depth),
        Instruction::GlobalGet(depth),
        Instruction::I32Const(MAX_DEPTH),
        Instruction::I32GtS,
        Instruction::If(BlockType::Empty),
        Instruction::Unreachable,
        Instruction::End,
        Instruction::Block(block),
    ] {
        out.instruction(&instruction);
    }
    let mut operators = body.get_operators_reader()?;
    while !operators.eof() {
        let operator = operators.read()?;
        if matches!(operator, Operator::Return) {
            for instruction in &give_back {
                out.instruction(instruction);
            }
        }
        out.instruction(&same.instruction(operator)?);
    }
    for instruction in &give_back {
        out.instruction(instruction);
    }
    out.instruction(&Instruction::End);
    Ok(out)
}

#[cfg(test)]
mod tests;
