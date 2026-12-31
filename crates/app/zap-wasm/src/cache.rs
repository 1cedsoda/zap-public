//! Compiled modules, in memory and on disk.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wasmtime::{Engine, Module};
use zap_base::world::ContentHash;
use zap_lang::code::{CodeError, MAX_MODULE, ModuleBytes};

use crate::{WASMTIME_VERSION, call, instrument};

/// How many modules stay in memory; more than a design uses, so a session that rebuilds a module does not grow.
const IN_MEMORY: usize = 64;

/// Locked while a thread compiles the module; the others that want it wait for that one.
type Slot = Arc<Mutex<Option<Module>>>;

#[derive(Debug)]
pub(crate) struct Cache {
    dir: Option<PathBuf>,
    config: u64,
    /// The most recently added last. Every module in it has passed [`call::check_imports`].
    modules: Mutex<Vec<(ContentHash, Slot)>>,
}

impl Cache {
    /// `config` is the hash of the engine's configuration.
    pub(crate) fn new(dir: Option<PathBuf>, config: u64) -> Cache {
        Cache {
            dir,
            config,
            modules: Mutex::default(),
        }
    }

    fn slot(&self, hash: ContentHash) -> Slot {
        let mut modules = locked(&self.modules);
        if let Some((_, slot)) = modules.iter().find(|(h, _)| *h == hash) {
            return Arc::clone(slot);
        }
        if modules.len() == IN_MEMORY {
            modules.remove(0);
        }
        let slot = Slot::default();
        modules.push((hash, Arc::clone(&slot)));
        slot
    }

    /// The compiled module; refused if it is not one, imports more than the ABI has or costs too much to compile.
    pub(crate) fn module(&self, engine: &Engine, bytes: &ModuleBytes) -> Result<Module, CodeError> {
        if bytes.as_slice().len() > MAX_MODULE {
            return Err(CodeError::size("module", MAX_MODULE));
        }
        let hash = bytes.hash();
        let slot = self.slot(hash);
        let mut slot = locked(&slot);
        if let Some(module) = &*slot {
            return Ok(module.clone());
        }
        let file = self.file(hash);
        let module = match file.as_deref().and_then(|file| load(engine, file)) {
            Some(module) => module,
            None => {
                let counted = instrument::instrument(bytes.as_slice())?;
                let module = Module::from_binary(engine, &counted)
                    .map_err(|e| CodeError::invalid(format!("{e:#}")))?;
                if let Some(file) = &file {
                    // A cache that cannot be written costs time, nothing else.
                    let _ = save(&module, file);
                }
                module
            }
        };
        call::check_imports(&module)?;
        *slot = Some(module.clone());
        Ok(module)
    }
    fn file(&self, module: ContentHash) -> Option<PathBuf> {
        let key = format!(
            "{module} zap {} wasmtime {WASMTIME_VERSION} config {:016x}",
            instrument::VERSION,
            self.config
        );
        Some(
            self.dir
                .as_ref()?
                .join(format!("{}.cwasm", ContentHash::of(key.as_bytes()))),
        )
    }
}

/// What a thread that panicked left behind is whole: every change of these values is a single assignment, push or
/// remove.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
/// A file is the checksum of the compiled code and the code.
fn load(engine: &Engine, file: &Path) -> Option<Module> {
    let bytes = fs::read(file).ok()?;
    let (checksum, code) = bytes.split_first_chunk::<32>()?;
    if ContentHash::from_bytes(*checksum) != ContentHash::of(code) {
        return None;
    }
    // SAFETY: the bytes are those `save` wrote, whole and unchanged; that nobody else writes to the directory is
    // the contract of `WasmOptions::cache_dir`. `wasmtime` itself refuses another version or configuration.
    #[allow(unsafe_code, reason = "wasmtime cannot check compiled code")]
    let module = unsafe { Module::deserialize(engine, code) };
    module.ok()
}

fn save(module: &Module, file: &Path) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let code = module.serialize().map_err(|e| io::Error::other(e.to_string()))?;
    let Some(dir) = file.parent() else {
        return Ok(());
    };
    fs::create_dir_all(dir)?;
    // Under a name of its own first, so another process never reads half a file.
    let part = dir.join(format!(
        "{}-{}.part",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let bytes = [ContentHash::of(&code).as_bytes().as_slice(), &code].concat();
    let saved = fs::write(&part, bytes).and_then(|()| fs::rename(&part, file));
    if saved.is_err() {
        let _ = fs::remove_file(&part);
    }
    saved
}
