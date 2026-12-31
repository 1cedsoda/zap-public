//! What a dependency is made of, wherever it comes from: the address of a Git repository and the revision asked of
//! it, the files of a package with their one hash, and the port that fetches them ([`Remotes`]; the adapter is
//! `zap_fs::GitRemotes`). Everything a stranger wrote is checked here, before it reaches a disk.

use core::fmt;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::files::skips_dir;
use crate::world::{CommitId, ContentHash, VPath};

#[cfg(test)]
mod tests;

/// More files than this are no package.
pub const MAX_FILES: usize = 10_000;
/// The largest file of a package, in bytes.
pub const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// All files of a package together, in bytes.
pub const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// How deep the directories of a package go.
pub const MAX_DEPTH: usize = 32;

/// Why files are no package.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum PackageError {
    #[code("deps.path")]
    #[description("A file of the package has a name that is not safe on every system.")]
    Path { path: String },
    #[code("deps.case")]
    #[description("Two files of the package differ only in upper and lower case.")]
    Case { path: String },
    #[code("deps.too_large")]
    #[description("The package is larger than a package may be.")]
    TooLarge { path: String, limit: u64 },
    #[code("deps.unreadable")]
    #[description("A file or directory of the package could not be read.")]
    Unreadable { path: String, reason: String },
}

/// The files of a package: no link, nothing hidden, no build output, only names every system can hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageFiles {
    files: BTreeMap<String, Arc<[u8]>>,
    /// Every path and directory in lower case, with its spelling.
    spelled: BTreeMap<String, String>,
    bytes: u64,
}

impl PackageFiles {
    pub fn new() -> PackageFiles {
        PackageFiles::default()
    }

    /// Whether a package has the entry `name` of a directory at all.
    pub fn takes(name: &str, directory: bool) -> bool {
        !name.starts_with('.') && !(directory && skips_dir(name))
    }

    /// The path of `name` in the directory `dir` ("" for the top). Fails for a name that would lead elsewhere or
    /// that some system cannot hold; `name` is one component as the source spells it, never split.
    pub fn join(dir: &str, name: &str) -> Result<String, PackageError> {
        let path = if dir.is_empty() {
            name.to_owned()
        } else {
            format!("{dir}/{name}")
        };
        if !portable(name) || path.split('/').count() > MAX_DEPTH {
            return Err(PackageError::path(path));
        }
        Ok(path)
    }

    /// Adds the file at `path`, made by [`PackageFiles::join`].
    pub fn add(&mut self, path: &str, data: impl Into<Arc<[u8]>>) -> Result<(), PackageError> {
        let data: Arc<[u8]> = data.into();
        if path.is_empty() || !path.split('/').all(portable) {
            return Err(PackageError::path(path.to_owned()));
        }
        let size = u64::try_from(data.len()).unwrap_or(u64::MAX);
        self.room(path, size)?;
        for (at, _) in path.match_indices('/').chain([(path.len(), "")]) {
            let part = &path[..at];
            let known = self
                .spelled
                .entry(part.to_lowercase())
                .or_insert_with(|| part.to_owned());
            if known != part {
                return Err(PackageError::case(path.to_owned()));
            }
        }
        self.bytes += size;
        self.files.insert(path.to_owned(), data);
        Ok(())
    }

    /// Fails when a file of `size` bytes at `path` is one too many; to ask before it is read.
    pub fn room(&self, path: &str, size: u64) -> Result<(), PackageError> {
        let too_large = |limit| Err(PackageError::too_large(path.to_owned(), limit));
        if size > MAX_FILE_BYTES {
            return too_large(MAX_FILE_BYTES);
        }
        if self.bytes.saturating_add(size) > MAX_BYTES {
            return too_large(MAX_BYTES);
        }
        if self.files.len() >= MAX_FILES {
            return too_large(MAX_FILES as u64);
        }
        Ok(())
    }

    pub fn get(&self, path: &str) -> Option<&Arc<[u8]>> {
        self.files.get(path)
    }

    /// By path, in the order of its bytes.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Arc<[u8]>)> {
        self.files.iter().map(|(path, data)| (path.as_str(), data))
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The one hash of all files: the SHA-256 of what `sha256sum` prints for them, sorted by the bytes of their paths.
    /// `find * -type f | LC_ALL=C sort | xargs -d '\n' sha256sum | sha256sum` in the directory of a package gives
    /// the same.
    pub fn hash(&self) -> ContentHash {
        let mut list = String::new();
        for (path, data) in &self.files {
            list.push_str(&format!("{}  {path}\n", ContentHash::of(data)));
        }
        ContentHash::of(list.as_bytes())
    }

    /// The compiled code modules (`*.wasm`) with the hash each has alone, as `from wasm(.., sha256: ..)` states it.
    pub fn modules(&self) -> BTreeMap<String, ContentHash> {
        let modules = self.files.iter().filter(|(path, _)| path.ends_with(".wasm"));
        modules
            .map(|(path, data)| (path.clone(), ContentHash::of(data)))
            .collect()
    }

    /// The files below the directory `dir`, by their path from there.
    pub fn below(&self, dir: &VPath) -> PackageFiles {
        if dir.is_root() {
            return self.clone();
        }
        let prefix = format!("{dir}/");
        let mut out = PackageFiles::new();
        for (path, data) in self.files.range(prefix.clone()..) {
            let Some(rest) = path.strip_prefix(&prefix) else {
                break;
            };
            out.bytes += u64::try_from(data.len()).unwrap_or(u64::MAX);
            out.files.insert(rest.to_owned(), Arc::clone(data));
        }
        out
    }

    /// The directories with a file called `name`, the top as "".
    pub fn directories_with(&self, name: &str) -> BTreeSet<&str> {
        let found = self.files.keys().filter_map(|path| match path.rsplit_once('/') {
            Some((dir, file)) => (file == name).then_some(dir),
            None => (path == name).then_some(""),
        });
        found.collect()
    }
}

/// Whether every system can hold a file called `name`, and it is one name: no separator, no control character,
/// nothing Windows gives a meaning.
fn portable(name: &str) -> bool {
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    let port = stem
        .strip_prefix("com")
        .or_else(|| stem.strip_prefix("lpt"))
        .is_some_and(|n| n.len() == 1 && n.bytes().all(|b| b.is_ascii_digit()));
    !name.is_empty()
        && name.len() <= 255
        && !name.ends_with(['.', ' '])
        && !name.chars().any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
        && !RESERVED.contains(&stem.as_str())
        && !port
}

/// The address of a Git repository: `https://`, `ssh://` (also as `git@host:path`) or `file://`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GitUrl {
    written: String,
    key: String,
}

impl GitUrl {
    /// Fails with what is wrong, for a person.
    pub fn parse(text: &str) -> Result<GitUrl, &'static str> {
        if text
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        {
            return Err("an address has no spaces and no `\\`");
        }
        if text.contains(['?', '#']) {
            return Err("an address has no `?` and no `#`");
        }
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest.to_owned()),
            // `git@host:path`, as Git hosts show it.
            None => match text.split_once(':') {
                Some((host, path)) if host.contains('@') && !path.starts_with('/') => {
                    ("ssh".to_owned(), format!("{host}/{path}"))
                }
                _ => return Err("an address starts with `https://`, `ssh://` or `file://`"),
            },
        };
        let (authority, path) = rest.split_once('/').unwrap_or((rest.as_str(), ""));
        let path = path.trim_end_matches('/');
        if path.is_empty() || path.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return Err("an address has a path without `.` and `..`");
        }
        let (user, host) = match authority.rsplit_once('@') {
            Some((user, host)) => (Some(user), host.to_ascii_lowercase()),
            None => (None, authority.to_ascii_lowercase()),
        };
        match scheme.as_str() {
            "file" if authority.is_empty() => {}
            "file" => return Err("`file://` is followed by an absolute path"),
            "https" if user.is_some() => {
                return Err("an address holds no user and no password: Git's credential helper has them");
            }
            "ssh" if user.is_some_and(|u| !is_word(u)) => {
                return Err("an address holds no password: SSH has the key");
            }
            "https" | "ssh" => {
                if !is_word(host.split(':').next().unwrap_or("")) || !host.split(':').skip(1).all(is_word) {
                    return Err("the host is not valid");
                }
            }
            "http" | "git" => return Err("the transport is not protected: use `https://` or `ssh://`"),
            _ => return Err("an address starts with `https://`, `ssh://` or `file://`"),
        }
        let user = user.map(|u| format!("{u}@")).unwrap_or_default();
        Ok(GitUrl {
            written: format!("{scheme}://{user}{host}/{path}"),
            key: format!(
                "{scheme}://{user}{host}/{}",
                path.strip_suffix(".git").unwrap_or(path)
            ),
        })
    }

    /// The address to fetch from.
    pub fn as_str(&self) -> &str {
        &self.written
    }

    /// One spelling for one repository: its name in the lock.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Whether it is on this machine.
    pub fn is_local(&self) -> bool {
        self.key.starts_with("file:")
    }
}

/// A user, host or port: never an option of a program that gets it as an argument.
fn is_word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

impl fmt::Display for GitUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.written)
    }
}

/// The one commit a dependency asks for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GitRequest {
    /// The digits a commit starts with, seven or more, or all of them.
    Rev(String),
    Tag(String),
}

impl GitRequest {
    pub fn rev(text: &str) -> Option<GitRequest> {
        let hex = text.bytes().all(|b| b.is_ascii_hexdigit());
        (hex && (7..=64).contains(&text.len())).then(|| GitRequest::Rev(text.to_ascii_lowercase()))
    }

    pub fn tag(text: &str) -> Option<GitRequest> {
        let valid = !text.is_empty()
            && !text.contains("..")
            && !text.contains("@{")
            && !text.chars().any(|c| c.is_control() || " ~^:?*[\\".contains(c))
            && text
                .split('/')
                .all(|part| !part.is_empty() && !part.starts_with(['.', '-']) && !part.ends_with(".lock"))
            && !text.ends_with('.');
        valid.then(|| GitRequest::Tag(text.to_owned()))
    }
}

/// `rev 4f2c9e1`, `tag v0.7.2`; the lock keeps it like this.
impl fmt::Display for GitRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitRequest::Rev(rev) => write!(f, "rev {rev}"),
            GitRequest::Tag(tag) => write!(f, "tag {tag}"),
        }
    }
}

/// A commit of a repository as a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    pub commit: CommitId,
    pub files: PackageFiles,
    /// The links and submodules it has, which are no part of a package.
    pub left_out: Vec<String>,
}

/// Why nothing was fetched.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum RemoteError {
    #[code("deps.unreachable")]
    #[description(
        "The repository could not be fetched. Without a network only what is in the cache or in `vendor/` can be used."
    )]
    Unreachable { url: String, reason: String },
    #[code("deps.no_revision")]
    #[description("No branch or tag of the repository has the revision.")]
    NoRevision { url: String, revision: String },
    #[code("deps.download_too_large")]
    #[description("The repository was larger or slower than a fetch may be; it was stopped.")]
    TooLarge { url: String },
    #[code("deps.package")]
    #[description("The files of the commit are no package.")]
    Package {
        url: String,
        #[caused_by(inception)]
        source: PackageError,
    },
}

/// The port to Git repositories elsewhere.
pub trait Remotes {
    /// The commit `request` names in the repository at `url`; with `locked`, that commit whatever the request names by
    /// now. Runs nothing the repository brings: no hook, no filter, no submodule.
    fn fetch(
        &self,
        url: &GitUrl,
        request: &GitRequest,
        locked: Option<&CommitId>,
    ) -> Result<Checkout, RemoteError>;
}
