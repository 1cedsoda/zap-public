//! Files in a directory somebody else may write: the working tree of an agent, and the project itself, which may be the
//! clone of a stranger's repository. The server has the owner's rights and they do not, so nothing there may lead the
//! server out of it: every step of a path is opened below the one
//! before without following links, also when the agent swaps a directory for a link meanwhile.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use zap_base::world::MANIFEST;
use zap_lang::project::discover;

use crate::server::LoadLimits;

/// A directory that is held open.
#[derive(Debug)]
pub(crate) struct Confined {
    path: PathBuf,
    #[cfg(unix)]
    root: rustix::fd::OwnedFd,
}

/// A change of one file up to its last step. Dropped before that, it leaves nothing.
#[derive(Debug)]
pub(crate) struct Staged {
    #[cfg(unix)]
    dir: rustix::fd::OwnedFd,
    #[cfg(not(unix))]
    dir: PathBuf,
    name: String,
    /// The name of the new text beside the file; `None` removes the file.
    temporary: Option<String>,
}

fn temporary_name(name: &str) -> String {
    // Not a project file by its ending, so the watcher and a second server pass over it.
    format!(".{name}.{}.zap-tmp", std::process::id())
}
/// The steps of a relative path; anything but plain names is refused.
fn steps(path: &str) -> io::Result<Vec<&str>> {
    let steps: Option<Vec<&str>> = Path::new(path)
        .components()
        .map(|c| match c {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    steps
        .filter(|s| !s.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "it is not a path in the directory"))
}

fn no_file() -> io::Error {
    io::Error::other("it is a link or no regular file")
}

fn too_large(limit: u64) -> io::Error {
    io::Error::other(format!("it is larger than {} MB", limit / (1024 * 1024)))
}

impl Confined {
    /// The text of a file, `None` when there is none.
    pub fn read(&self, path: &str) -> io::Result<Option<String>> {
        let Some(bytes) = self.read_bytes(path, LoadLimits::default().max_file_bytes)? else {
            return Ok(None);
        };
        let text = String::from_utf8(bytes).map_err(|_| io::Error::other("it is not a text file"))?;
        Ok(Some(text))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Makes a new file of `data`, whole or not at all. One that is there already must be the same.
    pub fn create(&self, path: &str, data: &[u8]) -> io::Result<()> {
        let another = || io::Error::new(io::ErrorKind::AlreadyExists, "another file of this name is there");
        let made = match self.stage_bytes(path, Some(data), 0o644)? {
            Some(staged) => staged.commit_new(),
            None => Err(no_file()),
        };
        match made {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let there = self.read_bytes(path, data.len() as u64).map_err(|_| another())?;
                if there.as_deref() == Some(data) {
                    Ok(())
                } else {
                    Err(another())
                }
            }
            result => result,
        }
    }

    /// The files a session shares with the tree (sources, manifest, lock, supply data), in no order. Links are listed
    /// as files, and reading them fails.
    pub fn list(&self) -> io::Result<Vec<String>> {
        let mut out = Vec::new();
        let mut open = vec![(self.path.clone(), String::new())];
        while let Some((dir, prefix)) = open.pop() {
            for entry in fs::read_dir(&dir)?.flatten() {
                let (name, Ok(kind)) = (entry.file_name(), entry.file_type()) else {
                    continue;
                };
                let Some(name) = name.to_str().filter(|n| !n.contains('\\')) else {
                    continue;
                };
                let relative = if prefix.is_empty() {
                    name.to_owned()
                } else {
                    format!("{prefix}/{name}")
                };
                let path = entry.path();
                if kind.is_dir() {
                    if discover::enters_dir(name, || path.join(MANIFEST).is_file()) {
                        open.push((path, relative));
                    }
                } else if discover::is_loaded(&relative) {
                    out.push(relative);
                }
                if out.len() + open.len() > LoadLimits::default().max_files {
                    return Err(io::Error::other("the directory has too many files"));
                }
            }
        }
        Ok(out)
    }

    /// Writes a file by a temporary one and a rename, with the permissions of the one there, else `mode` less the umask; removes it for
    /// `None`.
    pub fn write(&self, path: &str, text: Option<&str>, mode: u32) -> io::Result<()> {
        match self.stage(path, text, mode)? {
            Some(mut staged) => staged.commit(),
            None => Ok(()),
        }
    }

    /// The first half of [`Confined::write`]; `None` when there is nothing to do.
    pub fn stage(&self, path: &str, text: Option<&str>, mode: u32) -> io::Result<Option<Staged>> {
        self.stage_bytes(path, text.map(str::as_bytes), mode)
    }
    /// Makes `path` say `text` (`None`: removes it) if it still says `was`; `false` when it does not.
    pub fn replace(&self, path: &str, was: Option<&str>, text: Option<&str>) -> io::Result<bool> {
        let there = self.read(path)?;
        if there.as_deref() == text {
            return Ok(true);
        }
        if there.as_deref() != was {
            return Ok(false);
        }
        self.write(path, text, 0o644)?;
        Ok(true)
    }
}

#[cfg(unix)]
mod unix {
    use std::io::{Read as _, Write as _};

    use rustix::fd::{AsFd as _, OwnedFd};
    use rustix::fs::{self as sys, AtFlags, CWD, FileType, Mode, OFlags};

    use super::*;

    const DIR: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);

    impl Confined {
        /// Holds `path`, which must be a directory itself, not a link to one.
        pub fn open(path: &Path) -> io::Result<Confined> {
            Ok(Confined {
                path: path.to_owned(),
                root: sys::openat(CWD, path, DIR, Mode::empty())?,
            })
        }

        /// The directory `path` is in and its name there; `None` when the directory does not exist and is not to be
        /// made.
        fn parent<'p>(&self, path: &'p str, make: bool) -> io::Result<Option<(OwnedFd, &'p str)>> {
            let mut steps = steps(path)?;
            let Some(name) = steps.pop() else {
                return Err(no_file());
            };
            let mut dir = self.root.try_clone()?;
            for step in steps {
                dir = match sys::openat(&dir, step, DIR, Mode::empty()) {
                    Ok(next) => next,
                    Err(rustix::io::Errno::NOENT) if make => {
                        match sys::mkdirat(&dir, step, Mode::from_raw_mode(0o755)) {
                            Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                            Err(e) => return Err(e.into()),
                        }
                        sys::openat(&dir, step, DIR, Mode::empty())?
                    }
                    Err(rustix::io::Errno::NOENT) => return Ok(None),
                    Err(rustix::io::Errno::LOOP | rustix::io::Errno::NOTDIR) => return Err(no_file()),
                    Err(e) => return Err(e.into()),
                };
            }
            Ok(Some((dir, name)))
        }

        /// The bytes of a file with at most `limit` of them, `None` when there is none.
        pub fn read_bytes(&self, path: &str, limit: u64) -> io::Result<Option<Vec<u8>>> {
            let Some((dir, name)) = self.parent(path, false)? else {
                return Ok(None);
            };
            // Opening a pipe without this would wait for somebody to write into it.
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let file = match sys::openat(&dir, name, flags, Mode::empty()) {
                Ok(file) => file,
                Err(rustix::io::Errno::NOENT) => return Ok(None),
                Err(rustix::io::Errno::LOOP) => return Err(no_file()),
                Err(e) => return Err(e.into()),
            };
            if FileType::from_raw_mode(sys::fstat(&file)?.st_mode) != FileType::RegularFile {
                return Err(no_file());
            }
            let mut bytes = Vec::new();
            fs::File::from(file).take(limit + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > limit {
                return Err(too_large(limit));
            }
            Ok(Some(bytes))
        }

        pub(super) fn stage_bytes(
            &self,
            path: &str,
            data: Option<&[u8]>,
            mode: u32,
        ) -> io::Result<Option<Staged>> {
            let Some((dir, name)) = self.parent(path, data.is_some())? else {
                return Ok(None);
            };
            let mut staged = Staged {
                dir,
                name: name.to_owned(),
                temporary: None,
            };
            let Some(data) = data else {
                return Ok(Some(staged));
            };
            let dir = &staged.dir;
            let there = sys::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).ok();
            let there = there.filter(|s| FileType::from_raw_mode(s.st_mode) == FileType::RegularFile);
            let there = there.map(|s| Mode::from_raw_mode(s.st_mode & 0o777));
            let mode = there.unwrap_or(Mode::from_raw_mode(mode as sys::RawMode));
            let temporary = temporary_name(name);
            let _ = sys::unlinkat(dir, temporary.as_str(), AtFlags::empty());
            let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            let file = sys::openat(dir, temporary.as_str(), flags, mode)?;
            // From here on it is removed when something fails.
            staged.temporary = Some(temporary);
            fs::File::from(file.as_fd().try_clone_to_owned()?).write_all(data)?;
            // The umask is for new files only.
            if let Some(mode) = there {
                sys::fchmod(&file, mode)?;
            }
            Ok(Some(staged))
        }
    }

    impl Staged {
        /// Gives the new file its name only where nothing is. The temporary name goes away with `self`.
        pub(super) fn commit_new(self) -> io::Result<()> {
            let temporary = self.temporary.as_deref().ok_or_else(no_file)?;
            Ok(sys::linkat(
                &self.dir,
                temporary,
                &self.dir,
                self.name.as_str(),
                AtFlags::empty(),
            )?)
        }
        pub fn commit(&mut self) -> io::Result<()> {
            match &self.temporary {
                Some(temporary) => {
                    sys::renameat(&self.dir, temporary.as_str(), &self.dir, self.name.as_str())?
                }
                None => match sys::unlinkat(&self.dir, self.name.as_str(), AtFlags::empty()) {
                    Err(e) if e != rustix::io::Errno::NOENT => return Err(e.into()),
                    _ => {}
                },
            }
            self.temporary = None;
            Ok(())
        }
    }

    impl Drop for Staged {
        fn drop(&mut self) {
            if let Some(temporary) = &self.temporary {
                let _ = sys::unlinkat(&self.dir, temporary.as_str(), AtFlags::empty());
            }
        }
    }
}

/// Without `openat` a link put there between the check and the use is followed.
#[cfg(not(unix))]
impl Confined {
    pub fn open(path: &Path) -> io::Result<Confined> {
        if !fs::symlink_metadata(path)?.is_dir() {
            return Err(no_file());
        }
        Ok(Confined {
            path: path.to_owned(),
        })
    }

    /// The path of `path`, whose directories are no links.
    fn target(&self, path: &str) -> io::Result<PathBuf> {
        let mut steps = steps(path)?;
        let name = steps.pop().ok_or_else(no_file)?;
        let mut dir = self.path.clone();
        for step in steps {
            dir.push(step);
            match fs::symlink_metadata(&dir) {
                Ok(meta) if !meta.is_dir() => return Err(no_file()),
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(dir.join(name))
    }

    pub fn read_bytes(&self, path: &str, limit: u64) -> io::Result<Option<Vec<u8>>> {
        let target = self.target(path)?;
        match fs::symlink_metadata(&target) {
            Ok(meta) if !meta.is_file() => return Err(no_file()),
            Ok(meta) if meta.len() > limit => return Err(too_large(limit)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        fs::read(target).map(Some)
    }

    fn stage_bytes(&self, path: &str, data: Option<&[u8]>, _mode: u32) -> io::Result<Option<Staged>> {
        let target = self.target(path)?;
        let (Some(dir), Some(name)) = (target.parent(), target.file_name().and_then(|n| n.to_str())) else {
            return Err(no_file());
        };
        let mut staged = Staged {
            dir: dir.to_owned(),
            name: name.to_owned(),
            temporary: None,
        };
        if let Some(data) = data {
            fs::create_dir_all(dir)?;
            let temporary = temporary_name(name);
            fs::write(dir.join(&temporary), data)?;
            staged.temporary = Some(temporary);
        }
        Ok(Some(staged))
    }
}

#[cfg(not(unix))]
impl Staged {
    fn commit_new(self) -> io::Result<()> {
        let temporary = self.temporary.as_deref().ok_or_else(no_file)?;
        fs::hard_link(self.dir.join(temporary), self.dir.join(&self.name))
    }
    pub fn commit(&mut self) -> io::Result<()> {
        let target = self.dir.join(&self.name);
        match &self.temporary {
            Some(temporary) => fs::rename(self.dir.join(temporary), target)?,
            None => match fs::remove_file(target) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            },
        }
        self.temporary = None;
        Ok(())
    }
}

#[cfg(not(unix))]
impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(temporary) = &self.temporary {
            let _ = fs::remove_file(self.dir.join(temporary));
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tree(name: &str) -> (PathBuf, Confined) {
        let base = std::env::temp_dir().join(format!("zap-confined-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("tree/src")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        fs::write(base.join("outside/secret.zap"), "secret").unwrap();
        fs::write(base.join("tree/src/a.zap"), "a").unwrap();
        let confined = Confined::open(&base.join("tree")).unwrap();
        (base, confined)
    }

    #[test]
    fn files_are_read_written_and_removed_in_the_directory() {
        let (base, tree) = tree("plain");
        assert_eq!(tree.read("src/a.zap").unwrap().as_deref(), Some("a"));
        assert_eq!(tree.read("src/b.zap").unwrap(), None);
        assert_eq!(tree.read("lib/b.zap").unwrap(), None);
        assert!(tree.replace("lib/deep/b.zap", None, Some("b")).unwrap());
        assert_eq!(fs::read_to_string(base.join("tree/lib/deep/b.zap")).unwrap(), "b");
        assert!(
            !tree.replace("src/a.zap", Some("x"), Some("y")).unwrap(),
            "it says `a`"
        );
        assert!(tree.replace("src/a.zap", Some("a"), None).unwrap());
        assert!(!base.join("tree/src/a.zap").exists());
        assert_eq!(tree.list().unwrap(), ["lib/deep/b.zap"]);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn no_link_leads_out_of_the_directory() {
        use std::os::unix::fs::symlink;
        let (base, tree) = tree("links");
        let outside = base.join("outside");
        symlink(outside.join("secret.zap"), base.join("tree/src/link.zap")).unwrap();
        symlink(&outside, base.join("tree/lib")).unwrap();
        for path in [
            "src/link.zap",
            "lib/secret.zap",
            "../outside/secret.zap",
            "/etc/passwd",
            "",
        ] {
            assert!(tree.read(path).is_err(), "{path}");
            assert!(tree.replace(path, Some("secret"), Some("x")).is_err(), "{path}");
        }
        assert!(tree.write("lib/new.zap", Some("x"), 0o644).is_err());
        // A write in the place of a link replaces the link, not what it names.
        tree.write("src/link.zap", Some("x"), 0o644).unwrap();
        assert_eq!(fs::read_to_string(outside.join("secret.zap")).unwrap(), "secret");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
        // Also when the tree itself is swapped for a link after it was opened.
        fs::rename(base.join("tree"), base.join("moved")).unwrap();
        symlink(&outside, base.join("tree")).unwrap();
        assert_eq!(tree.read("secret.zap").unwrap(), None);
        assert!(Confined::open(&base.join("tree")).is_err());
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn a_new_file_never_replaces_one_or_leaves_the_directory() {
        let (base, tree) = tree("create");
        tree.create("assets/logo.svg", b"\xff<svg/>").unwrap();
        assert_eq!(
            fs::read(base.join("tree/assets/logo.svg")).unwrap(),
            b"\xff<svg/>"
        );
        // The same again is the file that is there; another is not.
        tree.create("assets/logo.svg", b"\xff<svg/>").unwrap();
        for other in [&b"<svg/>"[..], b"another longer file"] {
            let refused = tree.create("assets/logo.svg", other).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        }
        std::os::unix::fs::symlink(base.join("outside"), base.join("tree/lib")).unwrap();
        std::os::unix::fs::symlink(base.join("outside/new.svg"), base.join("tree/link.svg")).unwrap();
        for path in ["lib/new.svg", "link.svg", "../outside/new.svg", "/new.svg", ""] {
            assert!(tree.create(path, b"x").is_err(), "{path}");
        }
        assert_eq!(fs::read_dir(base.join("outside")).unwrap().count(), 1);
        // No temporary file stays behind.
        assert_eq!(fs::read_dir(base.join("tree/assets")).unwrap().count(), 1);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_pipe_and_a_binary_file_are_refused_without_waiting() {
        let (base, tree) = tree("pipe");
        let pipe = base.join("tree/src/pipe.zap");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        assert!(tree.read("src/pipe.zap").is_err());
        fs::write(base.join("tree/src/b.zap"), [0xff, 0xfe]).unwrap();
        assert!(tree.read("src/b.zap").is_err());
        fs::remove_dir_all(base).unwrap();
    }
}
