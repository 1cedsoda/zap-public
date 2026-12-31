//! `extern .. from wasm(..)` (spec section 6.7): functions and modules that a WebAssembly module computes.
//!
//! The checksum in the source says which module is meant, the project says whether it may run ([`Trust`]), the
//! [`CodeHost`] runs it. Nothing here is skipped in silence: a call without a result is a [`Finding`] of error severity.

mod convert;

use std::collections::BTreeSet;
use std::hash::Hash;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use zap_base::abi::{Cbor, Decode as _, Fragment as Returned};
use zap_base::diag::Code;
use zap_base::world::{ContentHash, DependencyId, Root};
use zap_syntax::ast::{Expr, ExprKind, StmtKind};

use super::super::program::DefId;
use super::codes;
use super::eval::Eval;
use super::outside::FileRead;
use super::value::Value;
use super::world::World;
use crate::code::{CodeError, CodeErrorKind, CodeHost, CodeLimits, ModuleBytes};

pub(super) use convert::Converter;

/// Which modules may run, by checksum.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trust {
    /// Accepted for everybody who builds the project: `[trust]` in `zap.toml`.
    pub project: BTreeSet<ContentHash>,
    /// Accepted by one person on one machine, for a preview.
    pub personal: BTreeSet<ContentHash>,
}

impl Trust {
    pub fn allows(&self, module: ContentHash) -> bool {
        self.project.contains(&module) || self.personal.contains(&module)
    }
}

/// What runs WebAssembly modules, and what they may do. The limits and the trust are inputs of the build.
#[derive(Clone, Copy, Debug, Default)]
pub struct Modules<'a> {
    pub host: Option<&'a dyn CodeHost>,
    pub limits: CodeLimits,
    /// Without it no module runs.
    pub trust: Option<&'a Trust>,
}

impl Modules<'_> {
    /// Everything a result depends on besides the call itself.
    #[cfg(feature = "comemo")]
    pub(super) fn key(&self) -> impl Hash {
        let allowed: BTreeSet<ContentHash> = self
            .trust
            .into_iter()
            .flat_map(|t| t.project.union(&t.personal).copied())
            .collect();
        (self.host.is_some(), self.limits, allowed)
    }
}

/// Counts the calls that ended without a result because of the machine. Part of the key of every fragment, so what was
/// made from such a call is not used by the builds that begin after it.
static WITHOUT_RESULT: AtomicU64 = AtomicU64::new(0);

pub(super) fn attempt() -> u64 {
    WITHOUT_RESULT.load(Ordering::SeqCst)
}

/// A declaration bound to a WebAssembly module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    pub def: DefId,
    /// Relative to the file of the declaration.
    pub path: Arc<str>,
    /// As written.
    pub sha256: Arc<str>,
}

/// Why a call has no value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    /// Something it reads is not known yet.
    Later,
    /// Something it reads has an error that is already reported.
    Broken,
    Refused(Refused),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Refused {
    pub code: Code,
    pub message: String,
    pub hint: Option<String>,
}

impl Stop {
    pub(super) fn refused(code: Code, message: impl Into<String>) -> Stop {
        Stop::Refused(Refused {
            code,
            message: message.into(),
            hint: None,
        })
    }

    fn hint(self, hint: impl Into<String>) -> Stop {
        match self {
            Stop::Refused(refused) => Stop::Refused(Refused {
                hint: Some(hint.into()),
                ..refused
            }),
            stop => stop,
        }
    }
}

/// Where a module stands with the project, for tools that list and accept modules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Standing {
    /// `[trust]` has its checksum.
    Trusted,
    /// Only this person accepted it.
    Personal,
    Untrusted,
    /// There is no such file, or it has another checksum than the declaration states.
    Missing,
}

/// A WebAssembly module that the program names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The path from the project, as people read it.
    pub path: String,
    /// The project it comes with, when that is not this one.
    pub dependency: Option<DependencyId>,
    /// What the file has; `None` if there is none.
    pub hash: Option<ContentHash>,
    pub size: usize,
    pub standing: Standing,
    /// The declarations bound to it, in the order of the program.
    pub defs: Vec<DefId>,
}

fn wasm_args(from: Option<&Expr>) -> Option<&[zap_syntax::ast::Arg]> {
    match &from?.kind {
        ExprKind::Call { args, .. } => Some(args),
        _ => None,
    }
}

impl<'a> World<'a> {
    fn wasm_source(&self, def: DefId) -> Option<&'a [zap_syntax::ast::Arg]> {
        match &self.program.stmt(def).kind {
            StmtKind::Module(m) if m.external => wasm_args(m.from.as_ref()),
            StmtKind::Fn(f) if f.external => wasm_args(f.from.as_ref()),
            _ => None,
        }
    }

    /// Whether a WebAssembly module computes `def`.
    pub fn is_external(&self, def: DefId) -> bool {
        self.wasm_source(def).is_some()
    }

    /// The module behind `def`; `None` for any other declaration, and for one that the front end refuses.
    pub fn external(&self, def: DefId) -> Option<Declared> {
        let args = self.wasm_source(def)?;
        let mut eval = Eval::new(self, self.program.def(def).file, None);
        let mut text = |at: usize, name: &str| {
            let named = args
                .iter()
                .find(|a| a.name.as_ref().is_some_and(|n| n.name == name));
            let arg = named.or_else(|| args.get(at).filter(|a| a.name.is_none()))?;
            match eval.eval(&arg.value).plain() {
                Value::Str(text) => Some(Arc::clone(text)),
                _ => None,
            }
        };
        Some(Declared {
            def,
            path: text(0, "path")?,
            sha256: text(1, "sha256")?,
        })
    }

    /// The fact types of the project if a WebAssembly module computes `def`: its result names them, the source does not.
    #[cfg(feature = "comemo")]
    pub(in super::super) fn external_facts(&self, def: DefId) -> Vec<DefId> {
        let mut at = def;
        // Modules that derive from each other in a circle are not elaborated.
        while let Some(base) = self.signatures.modules.get(&at).and_then(|sig| sig.base) {
            at = base;
        }
        if !self.is_external(at) {
            return Vec::new();
        }
        let all = self.signatures.structs.iter();
        all.filter(|(d, s)| s.fact.is_some() && !self.program.is_std(self.program.def(**d).file))
            .map(|(d, _)| *d)
            .collect()
    }

    /// The modules that the declarations of the program name, by path; used or not.
    pub fn external_modules(&self) -> Vec<Named> {
        let mut out: Vec<Named> = Vec::new();
        for declared in self.program.def_ids().filter_map(|def| self.external(def)) {
            let file = self.program.def(declared.def).file;
            let (at, bytes) = match self.read_file(file, &declared.path) {
                FileRead::Found { path, bytes } => (Some(path), Some(bytes)),
                FileRead::Missing { path } => (Some(path), None),
                FileRead::Invalid { .. } | FileRead::Unknown => (None, None),
            };
            let path = at
                .as_ref()
                .map_or_else(|| declared.path.to_string(), ToString::to_string);
            let dependency = at.and_then(|p| match p.root {
                Root::Dependency(id) => Some(id),
                Root::Project | Root::Package(_) => None,
            });
            let hash = bytes.as_ref().map(|b| b.hash());
            let stated = ContentHash::parse_hex(&declared.sha256).ok();
            let trust = self.outside.modules.trust;
            let standing = match hash.filter(|h| stated == Some(*h)) {
                None => Standing::Missing,
                Some(h) if trust.is_some_and(|t| t.project.contains(&h)) => Standing::Trusted,
                Some(h) if trust.is_some_and(|t| t.personal.contains(&h)) => Standing::Personal,
                Some(_) => Standing::Untrusted,
            };
            match out.iter_mut().find(|m| m.path == path && m.standing == standing) {
                Some(module) => module.defs.push(declared.def),
                None => out.push(Named {
                    path,
                    dependency,
                    hash,
                    size: bytes.map_or(0, |b| b.len()),
                    standing,
                    defs: vec![declared.def],
                }),
            }
        }
        out.sort_by(|a, b| (&a.path, a.standing).cmp(&(&b.path, b.standing)));
        out
    }
}

/// The module that `read` holds, if it is the declared one and may run.
fn admitted(w: &World<'_>, declared: &Declared, read: FileRead) -> Result<ModuleBytes, Stop> {
    let missing = |message: String| Stop::refused(codes::WASM_MISSING, message);
    let (path, bytes) = match read {
        FileRead::Found { path, bytes } => (path, bytes),
        FileRead::Missing { path } => return Err(missing(format!("there is no file `{path}`"))),
        FileRead::Invalid { message } => return Err(missing(message)),
        FileRead::Unknown => return Err(Stop::Later),
    };
    let hash = bytes.hash();
    if ContentHash::parse_hex(&declared.sha256).ok() != Some(hash) {
        let message = format!("`{path}` is not the module that its declaration states");
        return Err(missing(message).hint(format!("the file has the checksum `{hash}`")));
    }
    if !w.outside.modules.trust.is_some_and(|t| t.allows(hash)) {
        let message = format!(
            "`{path}` ({} kB) is not trusted in this project, so it does not run",
            bytes.len().div_ceil(1000)
        );
        let hint = format!(
            "a person accepts it in the editor, or adds `\"{path}\" = \"{hash}\"` to `[trust]` in `zap.toml`"
        );
        return Err(Stop::refused(codes::WASM_UNTRUSTED, message).hint(hint));
    }
    Ok(ModuleBytes::unverified(&bytes))
}

fn refusal(error: &CodeError) -> Stop {
    if !error.is_result() {
        WITHOUT_RESULT.fetch_add(1, Ordering::SeqCst);
    }
    let because = |code, message: String| Stop::refused(code, message);
    let failed = |message: &str| because(codes::WASM_ERROR, message.to_owned());
    match error.kind() {
        CodeErrorKind::Import { module, name } => because(
            codes::WASM_IMPORT,
            format!("the module imports `{module}.{name}`; it may import only the two functions of the ABI"),
        ),
        CodeErrorKind::Export { name, expected } => because(
            codes::WASM_IMPORT,
            format!("the module does not follow the ABI: `{name}` must be {expected}"),
        ),
        CodeErrorKind::Failed { message } => failed(message),
        CodeErrorKind::Invalid { message } => {
            because(codes::WASM_ERROR, format!("this is no usable module: {message}"))
        }
        CodeErrorKind::Size { what, limit } => because(
            codes::WASM_ERROR,
            format!("the {what} is larger than the limit of {limit}"),
        ),
        CodeErrorKind::Fuel { limit } => failed(&format!("the module uses more than {limit} units of fuel"))
            .hint("`wasm_fuel` in `[limits]` of `zap.toml` sets the limit"),
        CodeErrorKind::Memory { limit } => {
            failed(&format!("the module needs more than {limit} bytes of memory"))
                .hint("`wasm_memory` in `[limits]` of `zap.toml` sets the limit")
        }
        CodeErrorKind::Stack => failed("the calls of the module nest too deeply"),
        CodeErrorKind::Trap { message } => failed(&format!("the module stopped: {message}")),
        CodeErrorKind::Protocol { message } => failed(message),
        CodeErrorKind::Checksum { .. } => because(codes::WASM_MISSING, error.description().to_owned()),
        CodeErrorKind::Interrupted => because(
            codes::WASM_HOST,
            "the module took too long for a preview and was stopped".to_owned(),
        ),
        CodeErrorKind::Host { message } => because(
            codes::WASM_HOST,
            format!("this machine could not run the module: {message}"),
        ),
    }
}

/// Runs the function of `declared`. `input` is asked for once the module may run.
fn run(
    w: &World<'_>,
    declared: &Declared,
    read: FileRead,
    input: impl FnOnce() -> Result<Cbor, Stop>,
) -> Result<Cbor, Stop> {
    let module = admitted(w, declared, read)?;
    let input = input()?;
    let modules = w.outside.modules;
    let Some(host) = modules.host else {
        return Err(refusal(&CodeError::host(
            "it has no WebAssembly runtime".to_owned(),
        )));
    };
    let output = host
        .call(&module, w.name(declared.def), &input.to_bytes(), &modules.limits)
        .map_err(|e| refusal(&e))?;
    Cbor::from_bytes(&output).map_err(|e| undecoded(&e))
}

fn undecoded(error: &zap_base::abi::AbiError) -> Stop {
    let message = format!(
        "the module returns something else than declared: {}",
        error.message()
    );
    Stop::refused(codes::WASM_ERROR, message)
}

/// The value of the function `def` for a value per parameter.
pub(super) fn call(
    w: &World<'_>,
    def: DefId,
    args: &[(Arc<str>, Value)],
    read: FileRead,
) -> Result<Value, Stop> {
    let (Some(declared), Some(sig)) = (w.external(def), w.signatures.functions.get(&def)) else {
        return Err(Stop::Broken);
    };
    let convert = Converter::new(w);
    let output = run(w, &declared, read, || convert.arguments(&sig.params, args))?;
    convert.decode(&sig.result, &output).map_err(|e| undecoded(&e))
}

/// What the module behind `def` returns for a value per parameter.
pub(super) fn fragment(
    w: &World<'_>,
    def: DefId,
    args: &[(Arc<str>, Value)],
    read: FileRead,
) -> Result<Returned, Stop> {
    let (Some(declared), Some(sig)) = (w.external(def), w.signatures.modules.get(&def)) else {
        return Err(Stop::Broken);
    };
    let output = run(w, &declared, read, || {
        Converter::new(w).arguments(&sig.params, args)
    })?;
    Returned::decode(&output).map_err(|e| undecoded(&e))
}

/// `error` as what is wrong with the result of a module.
pub(super) fn wrong(error: &zap_base::abi::AbiError) -> Stop {
    undecoded(error)
}
