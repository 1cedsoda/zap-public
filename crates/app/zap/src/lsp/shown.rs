//! What the language server builds: the context somebody set in the text editor, else what the running Zap editor of the
//! project shows, else the default of the project.

use std::io::sink;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;
use zap_protocol::context::ContextList;
use zap_protocol::{Hello, ModuleName, ParticipantKind, Role, Shown};

use crate::cli::attach;

/// How often a project without a running editor is looked at for one.
const LOOK: Duration = Duration::from_secs(2);
/// How long at most the end of the client goes unnoticed.
const TICK: Duration = Duration::from_millis(500);

/// The context the client's settings name, `{ "zap": { "context": "Series" } }` or without the outer object; `None` to
/// follow the editor.
pub fn configured(settings: &Value) -> Option<String> {
    let own = settings.get("zap").unwrap_or(settings);
    let name = own.get("context")?.as_str()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// What a session builds, as somebody would ask for it.
fn shown(list: &ContextList) -> Shown {
    match (&list.module, &list.context) {
        (Some(ModuleName { file, name }), _) => Shown::Module(ModuleName {
            file: file.clone(),
            name: name.clone(),
        }),
        (None, Some(context)) if list.chosen => Shown::Context(context.clone()),
        _ => Shown::Default,
    }
}

/// Follows the editor of a project until it is dropped.
#[derive(Debug)]
pub struct Follower {
    over: Arc<AtomicBool>,
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

/// Tells `changed` what the running editor of the project in `dir` builds, whenever that is something else than before:
/// at first the default, and the default again when the editor ends.
pub fn follow(dir: &Path, changed: impl Fn(Shown) + Send + 'static) -> std::io::Result<Follower> {
    let over = Arc::new(AtomicBool::new(false));
    let follower = Follower {
        over: Arc::clone(&over),
    };
    let dir: PathBuf = dir.canonicalize()?;
    std::thread::Builder::new()
        .name("zap-lsp-context".to_owned())
        .spawn(move || {
            let mut told = Shown::Default;
            let mut tell = |now: Shown| {
                if now != told {
                    told = now.clone();
                    changed(now);
                }
            };
            let is_over = || over.load(Ordering::Relaxed);
            while !is_over() {
                let hello = Hello {
                    kind: ParticipantKind::Cli,
                    ..Hello::new("lsp", Role::Viewer)
                };
                // Why an editor does not let this in is nothing the reader of a file can do something about.
                if let Ok(Some(seat)) = attach::join(&dir, hello, &mut sink()) {
                    let mut agent = seat.agent();
                    // The snapshot comes before the contexts, which the first question brings.
                    if let Ok(list) = attach::contexts(&mut agent) {
                        tell(shown(&list));
                        while agent.is_open() && !is_over() {
                            agent.pause(TICK);
                            if agent.replica().contexts != ContextList::default() {
                                tell(shown(&agent.replica().contexts));
                            }
                        }
                    }
                    if !is_over() {
                        tell(Shown::Default);
                    }
                }
                let mut left = LOOK;
                while !left.is_zero() && !is_over() {
                    std::thread::sleep(TICK);
                    left = left.saturating_sub(TICK);
                }
            }
        })?;
    Ok(follower)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::configured;

    #[test]
    fn a_setting_names_a_context_or_none() {
        let of = |v: serde_json::Value| configured(&v);
        assert_eq!(of(json!({"context": "Series"})).as_deref(), Some("Series"));
        assert_eq!(
            of(json!({"zap": {"context": "Series"}})).as_deref(),
            Some("Series")
        );
        for none in [
            json!(null),
            json!({}),
            json!({"zap": {}}),
            json!({"context": null}),
            json!({"context": " "}),
        ] {
            assert_eq!(of(none.clone()), None, "{none}");
        }
    }
}
