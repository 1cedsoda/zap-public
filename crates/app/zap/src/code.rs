//! WebAssembly modules for the front ends: the one `CodeHost` of the process, where it keeps compiled modules, and the
//! trust of one person (docs 19 "Security of imported code"), kept in the project's state: in `.zap/` of the project whoever
//! wrote the repository could trust their own modules.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use zap_base::world::ContentHash;
use zap_build::modules::{self, Runtime};
use zap_lang::code::{CodeError, CodeHost, CodeLimits, Memo, ModuleBytes};
use zap_wasm::{WasmHost, WasmOptions};

use crate::server::state;

/// How long an editor waits for one call of a module. A build waits until the fuel is used up.
const PREVIEW: Duration = Duration::from_secs(5);

/// A host made with the first call: most projects have no module, and the runtime takes a while to start.
#[derive(Debug)]
struct Lazy {
    deadline: Option<Duration>,
    host: OnceLock<Result<Memo<WasmHost>, CodeError>>,
}

impl CodeHost for Lazy {
    fn call(
        &self,
        module: &ModuleBytes,
        function: &str,
        input: &[u8],
        limits: &CodeLimits,
    ) -> Result<Vec<u8>, CodeError> {
        let host = self.host.get_or_init(|| {
            let options = WasmOptions {
                cache_dir: cache_dir(),
                deadline: self.deadline,
                ..WasmOptions::default()
            };
            WasmHost::new(options).map(Memo::new)
        });
        match host {
            Ok(host) => host.call(module, function, input, limits),
            Err(error) => Err(error.clone()),
        }
    }
}

fn shared(cell: &'static OnceLock<Arc<Lazy>>, deadline: Option<Duration>) -> Arc<dyn CodeHost> {
    let host = cell.get_or_init(|| {
        Arc::new(Lazy {
            deadline,
            host: OnceLock::new(),
        })
    });
    Arc::clone(host) as Arc<dyn CodeHost>
}

/// Where compiled modules are kept: `$XDG_CACHE_HOME/zap/wasm`, else under `%LOCALAPPDATA%` on Windows and `~/.cache`
/// elsewhere. Never in a project: they are native code that runs unchecked, and a project comes from others.
fn cache_dir() -> Option<PathBuf> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|d| d.is_absolute())
    };
    let base = absolute("XDG_CACHE_HOME")
        .or_else(|| absolute("LOCALAPPDATA").filter(|_| cfg!(windows)))
        .or_else(|| absolute("HOME").map(|home| home.join(".cache")))?;
    Some(base.join("zap").join("wasm"))
}

/// For what others get too: only the project's `[trust]` counts, and `accepted` (`--trust`).
pub fn for_build(accepted: impl IntoIterator<Item = ContentHash>) -> Runtime {
    static HOST: OnceLock<Arc<Lazy>> = OnceLock::new();
    Runtime {
        host: Some(shared(&HOST, None)),
        accepted: accepted.into_iter().collect(),
        personal: BTreeSet::new(),
    }
}

/// For a person looking at the project in `dir`: what only they trust runs too, and nothing runs for long.
pub fn for_preview(dir: &Path) -> Runtime {
    static HOST: OnceLock<Arc<Lazy>> = OnceLock::new();
    Runtime {
        host: Some(shared(&HOST, Some(PREVIEW))),
        accepted: BTreeSet::new(),
        personal: personal(dir),
    }
}

const PERSONAL: &str = "trust.toml";

/// The modules that the person at this machine trusts in the project in `dir`, for previews.
pub fn personal(dir: &Path) -> BTreeSet<ContentHash> {
    let text = state::read(dir, PERSONAL).unwrap_or_default();
    modules::accepted(&text)
}

/// Adds `accepted` (path and checksum) to them.
pub(crate) fn trust_personally(dir: &Path, accepted: &BTreeMap<String, ContentHash>) -> std::io::Result<()> {
    let file = state::file(dir, PERSONAL)?;
    let old = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let text = modules::trusting(&old, accepted)
        .ok_or_else(|| std::io::Error::other(format!("`{}` is damaged", file.display())))?;
    state::write(dir, PERSONAL, &text).map(drop)
}
