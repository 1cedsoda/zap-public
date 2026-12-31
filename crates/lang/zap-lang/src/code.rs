//! The port to compiled code: WebAssembly modules named by `extern .. from wasm(..)` (spec section 6.7).
//!
//! The compiler encodes the arguments ([`zap_base::abi`]), asks a [`CodeHost`] to run the function and decodes the
//! result. The one adapter is `zap-wasm`, linked by applications; the compiler knows no WebAssembly runtime.
//!
//! A call is a function of the module's checksum, the name, the input bytes and the [`CodeLimits`], on every machine.
//! What is not (a call that was cancelled, a machine without memory) says [`CodeError::is_result`]` == false` and may
//! neither be memoized nor reported as a finding of the design.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use zap_base::world::{Bytes, ContentHash};

#[cfg(test)]
mod tests;

/// The bytes of a WebAssembly module with their checksum.
#[derive(Clone, PartialEq, Eq)]
pub struct ModuleBytes {
    bytes: Arc<[u8]>,
    hash: ContentHash,
}

impl ModuleBytes {
    /// The bytes if they have the checksum the declaration states.
    pub fn verified(bytes: impl Into<Arc<[u8]>>, expected: ContentHash) -> Result<ModuleBytes, CodeError> {
        let bytes = bytes.into();
        let hash = ContentHash::of(&bytes);
        if hash == expected {
            Ok(ModuleBytes { bytes, hash })
        } else {
            Err(CodeError::checksum(expected, hash))
        }
    }

    /// Bytes of a file as they are, for tools that show or record the checksum. A build uses
    /// [`ModuleBytes::verified`].
    pub fn unverified(file: &Bytes) -> ModuleBytes {
        ModuleBytes {
            bytes: file.shared(),
            hash: file.hash(),
        }
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.bytes
    }

    pub fn hash(&self) -> ContentHash {
        self.hash
    }
}

impl fmt::Debug for ModuleBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ModuleBytes({} bytes, {})", self.bytes.len(), self.hash)
    }
}

/// What one call may use. A build input: the project states it in `[limits]`, never the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CodeLimits {
    fuel: u64,
    memory: u64,
}

impl CodeLimits {
    /// Some seconds of computation.
    pub const DEFAULT_FUEL: u64 = 1_000_000_000;
    pub const MAX_FUEL: u64 = 100_000_000_000;
    pub const DEFAULT_MEMORY: u64 = 256 << 20;
    pub const MAX_MEMORY: u64 = 1 << 30;

    /// What the project states, clamped by the constants of the toolchain; the defaults where it states nothing.
    pub fn new(fuel: Option<u64>, memory: Option<u64>) -> CodeLimits {
        CodeLimits {
            fuel: fuel.unwrap_or(CodeLimits::DEFAULT_FUEL).min(CodeLimits::MAX_FUEL),
            memory: memory
                .unwrap_or(CodeLimits::DEFAULT_MEMORY)
                .min(CodeLimits::MAX_MEMORY),
        }
    }

    /// Units of work: one per WebAssembly instruction and per byte copied.
    pub fn fuel(&self) -> u64 {
        self.fuel
    }

    /// Bytes of linear memory.
    pub fn memory(&self) -> u64 {
        self.memory
    }
}

impl Default for CodeLimits {
    fn default() -> CodeLimits {
        CodeLimits::new(None, None)
    }
}

/// The largest module, input and output, in bytes; fixed, so they need not be part of [`CodeLimits`].
pub const MAX_MODULE: usize = 32 << 20;
pub const MAX_INPUT: usize = 64 << 20;
pub const MAX_OUTPUT: usize = 64 << 20;

/// Runs functions of WebAssembly modules.
pub trait CodeHost: fmt::Debug + Send + Sync {
    /// The output bytes of `function` for `input`. The module sees nothing but the input.
    fn call(
        &self,
        module: &ModuleBytes,
        function: &str,
        input: &[u8],
        limits: &CodeLimits,
    ) -> Result<Vec<u8>, CodeError>;
}

/// The most results a [`Memo`] keeps, by the bytes of their output.
const MEMO_BYTES: usize = 64 << 20;

/// Module, function, input and limits: everything a result depends on.
type Asked = (ContentHash, String, ContentHash, CodeLimits);
type Answer = Result<Arc<[u8]>, CodeError>;

/// A host that remembers its results. What is no result ([`CodeError::is_result`]) is asked for again.
#[derive(Debug)]
pub struct Memo<H> {
    host: H,
    kept: Mutex<Kept>,
}

#[derive(Debug, Default)]
struct Kept {
    answers: BTreeMap<Asked, Answer>,
    /// The oldest first.
    order: VecDeque<Asked>,
    bytes: usize,
}

impl<H: CodeHost> Memo<H> {
    pub fn new(host: H) -> Memo<H> {
        Memo {
            host,
            kept: Mutex::default(),
        }
    }

    pub fn host(&self) -> &H {
        &self.host
    }

    /// Every change of the store leaves it usable, also after a panic in another thread.
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What an answer counts for: its output, and something for its place.
fn weight(answer: &Answer) -> usize {
    1024 + answer.as_ref().map_or(0, |output| output.len())
}

impl Kept {
    fn keep(&mut self, asked: Asked, answer: Answer) {
        self.bytes += weight(&answer);
        if self.answers.insert(asked.clone(), answer.clone()).is_some() {
            // Two threads asked at once; the results are equal.
            self.bytes -= weight(&answer);
        } else {
            self.order.push_back(asked);
        }
        while self.bytes > MEMO_BYTES
            && let Some(oldest) = self.order.pop_front()
        {
            let gone = self.answers.remove(&oldest);
            self.bytes -= gone.as_ref().map_or(0, weight);
        }
    }
}

impl<H: CodeHost> CodeHost for Memo<H> {
    fn call(
        &self,
        module: &ModuleBytes,
        function: &str,
        input: &[u8],
        limits: &CodeLimits,
    ) -> Result<Vec<u8>, CodeError> {
        let asked = (
            module.hash(),
            function.to_owned(),
            ContentHash::of(input),
            *limits,
        );
        let known = self.kept().answers.get(&asked).cloned();
        let answer = match known {
            Some(answer) => answer,
            None => {
                let answer = self.host.call(module, function, input, limits).map(Arc::from);
                if answer.as_ref().err().is_none_or(CodeError::is_result) {
                    self.kept().keep(asked, answer.clone());
                }
                answer
            }
        };
        answer.map(|output| output.to_vec())
    }
}
/// Why a module gives no output.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum CodeError {
    #[code("code.checksum")]
    #[description("The module does not have the checksum its declaration states.")]
    Checksum {
        expected: ContentHash,
        found: ContentHash,
    },
    #[code("code.invalid")]
    #[description("The file is not a WebAssembly module of the allowed kind.")]
    Invalid { message: String },
    #[code("code.import")]
    #[description("The module imports something other than the two functions of the ABI.")]
    Import { module: String, name: String },
    #[code("code.export")]
    #[description("The module does not export what the ABI asks for.")]
    Export { name: String, expected: &'static str },
    #[code("code.size")]
    #[description("The module, its input or its output is too large.")]
    Size { what: &'static str, limit: usize },
    #[code("code.fuel")]
    #[description("The call used up its fuel.")]
    Fuel { limit: u64 },
    #[code("code.memory")]
    #[description("The call needs more memory than its limit.")]
    Memory { limit: u64 },
    #[code("code.stack")]
    #[description("The call nests too deeply.")]
    Stack,
    #[code("code.trap")]
    #[description("The module stopped with a trap.")]
    Trap { message: String },
    #[code("code.protocol")]
    #[description("The module does not follow the protocol of the ABI.")]
    Protocol { message: &'static str },
    /// With the module's own message.
    #[code("code.failed")]
    #[description("The module reports an error.")]
    Failed { message: String },
    #[code("code.interrupted")]
    #[description("The call was cancelled.")]
    Interrupted,
    #[code("code.host")]
    #[description("This machine could not run the module.")]
    Host { message: String },
}

impl CodeError {
    /// Whether every machine gives this error for the same module, input and limits.
    pub fn is_result(&self) -> bool {
        !matches!(
            self.kind(),
            CodeErrorKind::Interrupted | CodeErrorKind::Host { .. }
        )
    }
}
