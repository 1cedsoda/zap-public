//! The Git repository around the project, for the session: its state after every change, read on a thread of its own
//! (a large working tree takes a while), and the staging of settled files.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};

use zap_base::world::{ConflictedFile, FileState, VPath, Vcs, VcsError};
use zap_fs::GitRepository;
use zap_protocol::{FileMark, MarkState};
use zap_session::editor::{ConflictReport, Settled, VcsReport, Versions};

/// How often the state is read again when Git staged something between the reading of its two halves.
const REREADS: usize = 3;

/// Reads the state of the repository around `dir` for every message in `asked` and hands it to `tell` when it is
/// another one; messages that wait are answered by one. Ends when nobody can ask any more.
pub(super) fn follow(
    dir: &Path,
    asked: &Receiver<()>,
    mut tell: impl FnMut(Result<Option<VcsReport>, String>) -> bool,
) {
    let mut told = None;
    while asked.recv().is_ok() {
        while asked.try_recv().is_ok() {}
        let now = report(dir).map_err(|e| format!("reading the Git repository failed: {e}"));
        if told.as_ref() == Some(&now) {
            continue;
        }
        told = Some(now.clone());
        if !tell(now) {
            break;
        }
    }
}

/// The state of the repository `dir` is in, with paths relative to `dir`; `None` outside every repository.
pub(super) fn report(dir: &Path) -> Result<Option<VcsReport>, VcsError> {
    let Some(repository) = GitRepository::open(dir) else {
        return Ok(None);
    };
    let Some(within) = repository.relative(dir) else {
        return Ok(None);
    };
    let (mut status, mut conflicted) = (repository.status(&within)?, repository.conflicts(&within)?);
    for _ in 0..REREADS {
        let marked = status.iter().filter(|f| f.state == FileState::Conflicted);
        if marked.map(|f| &f.path).eq(conflicted.iter().map(|c| &c.path)) {
            break;
        }
        (status, conflicted) = (repository.status(&within)?, repository.conflicts(&within)?);
    }
    let head = repository.head()?;
    let files = status
        .into_iter()
        .map(|file| FileMark {
            path: between(&within, &file.path),
            state: match file.state {
                FileState::Added => MarkState::Added,
                FileState::Modified => MarkState::Modified,
                FileState::Moved { from } => MarkState::Moved {
                    from: between(&within, &from),
                },
                FileState::Deleted => MarkState::Deleted,
                FileState::Conflicted => MarkState::Conflicted,
            },
        })
        .collect();
    let conflicts = conflicted
        .into_iter()
        .map(|file| {
            let path = between(&within, &file.path);
            ConflictReport {
                working: std::fs::read_to_string(dir.join(&path)).ok(),
                path,
                versions: versions(file),
            }
        })
        .collect();
    Ok(Some(VcsReport {
        branch: head.branch,
        commit: head.commit.map(|id| id.short().to_owned()),
        files,
        conflicts,
    }))
}

/// `None` when a version is no text.
fn versions(file: ConflictedFile) -> Option<Versions> {
    let text = |bytes: Option<Vec<u8>>| bytes.map(String::from_utf8).transpose().ok();
    Some(Versions {
        base: text(file.base)?,
        ours: text(file.ours)?,
        theirs: text(file.theirs)?,
    })
}

/// The way from the directory `from` to `to`.
fn between(from: &VPath, to: &VPath) -> String {
    let (from, to): (Vec<&str>, Vec<&str>) = (from.components().collect(), to.components().collect());
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..", from.len() - shared);
    up.chain(to.iter().skip(shared).copied())
        .collect::<Vec<_>>()
        .join("/")
}

/// Stages `files` of the project in `dir`, if they are on disk as the session settled them.
pub(super) fn stage(dir: &Path, files: &[Settled]) -> Result<(), String> {
    let confined = super::confined::Confined::open(dir).map_err(|e| e.to_string())?;
    for file in files {
        if confined.read(&file.path).ok().as_ref() != Some(&file.text) {
            return Err(format!("`{}` is not on disk as it was settled", file.path));
        }
    }
    let repository = GitRepository::open(dir).ok_or("the project is in no repository")?;
    let within = repository
        .relative(dir)
        .ok_or("the project is in no repository")?;
    let paths = files
        .iter()
        .map(|file| within.join(&file.path))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    repository.stage(&paths).map_err(|e| e.to_string())
}

/// Where the project's directory is, for the thread of [`follow`].
pub(super) type Asked = Sender<()>;

/// Starts [`follow`] for `dir`; the state is read once at once.
pub(super) fn start(
    dir: PathBuf,
    tell: impl FnMut(Result<Option<VcsReport>, String>) -> bool + Send + 'static,
) -> Option<Asked> {
    let (ask, asked) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("zap-git".to_owned())
        .spawn(move || follow(&dir, &asked, tell))
        .ok()?;
    let _ = ask.send(());
    Some(ask)
}
