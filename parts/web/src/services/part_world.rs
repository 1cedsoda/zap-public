use std::path::{Path, PathBuf};
use std::sync::Mutex;

use laravel::config::Section;
use laravel::container::singleton;
use laravel::task;
use zs_engine::Engine;
use zs_model::Hash;
use zs_terms::Audience;

use crate::models::User;

/// Whom an answer is for: a guest sees what the licences allow to show publicly, a signed-in user also
/// the files they uploaded.
pub fn audience(user: Option<&User>) -> Audience {
    match user {
        Some(user) => Audience::Tenant(tenant(user)),
        None => Audience::Anyone,
    }
}

/// The owner of a user's uploads, as the store names them.
pub fn tenant(user: &User) -> String {
    format!("user-{}", user.id)
}

#[derive(Clone, Section)]
pub struct PartWorldConfig {
    /// The ZapSourcing home (`store/`, `upstream/`); `zs_engine::home()` when unset.
    #[env("ZS_HOME")]
    pub home: Option<String>,
}

/// The engine of the part world, opened once and shared by every request. Part data lives only here,
/// never in the framework's database.
pub struct PartWorld {
    engine: Mutex<Engine>,
}

#[singleton]
async fn part_world(config: Section<PartWorldConfig>) -> laravel::Result<PartWorld> {
    let home = config
        .home
        .as_deref()
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_home);

    PartWorld::open(&home)
}

impl PartWorld {
    pub fn open(home: &Path) -> laravel::Result<PartWorld> {
        Ok(PartWorld::new(Engine::open(home).map_err(laravel::Error::msg)?))
    }

    pub fn new(engine: Engine) -> PartWorld {
        PartWorld {
            engine: Mutex::new(engine),
        }
    }

    /// Run `f` on the engine after picking up what other processes (the CLI worker) appended.
    pub fn with<T>(&self, f: impl FnOnce(&mut Engine) -> T) -> laravel::Result<T> {
        // A panicking engine call must not lock every later request out...
        let mut engine = self.engine.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

        engine.refresh().map_err(laravel::Error::msg)?;

        Ok(f(&mut engine))
    }
}

/// [`PartWorld::with`] on a thread of its own, for calls that ask a distributor or derive drawings: they
/// would hold up the other requests of the thread they run on.
pub async fn ask<T: Send + 'static>(f: impl FnOnce(&mut Engine) -> T + Send + 'static) -> laravel::Result<T> {
    let world = laravel::resolve::<PartWorld>().await?;

    task::spawn_blocking(move || world.with(f)).await?
}

/// `zs_engine::home()`, except that an empty `ZS_HOME` (as `.env` files leave it) counts as unset
/// instead of naming the working directory.
fn default_home() -> PathBuf {
    match std::env::var_os("ZS_HOME") {
        Some(home) if !home.is_empty() => PathBuf::from(home),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share/zapsourcing"),
    }
}

/// Artifact hashes travel in URLs as bare hex; the store names them `sha256:<hex>`.
pub fn artifact_hash(param: &str) -> Hash {
    if param.contains(':') {
        Hash(param.to_owned())
    } else {
        Hash(format!("sha256:{param}"))
    }
}
