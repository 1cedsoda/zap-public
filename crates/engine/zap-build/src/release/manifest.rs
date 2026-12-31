//! What a release was made of and what came out (spec section 10.9): `releases/<tag>.toml` in the project. Whoever builds
//! the tagged commit gets the files with these checksums, or learns what is another.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use zap_base::world::{ContentHash, Date, Disk};
use zap_lang::project::stdlib;

use crate::packages::PackageCache;
use crate::project::{Linked, Project, ProjectError, files};

#[cfg(test)]
mod tests;

/// The directory of the manifests in a project.
pub const DIR: &str = "releases";
/// Raised when a manifest of before cannot be compared with one of now.
const FORMAT: u32 = 1;
const LOCK_DIR: &str = "zap.lock/";

/// Checksums (SHA-256) by name.
pub type Sums = BTreeMap<String, String>;

/// Everything that decides what a build makes, besides the context and the day.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inputs {
    /// `zap` is its version, `std` the checksum of the library it has compiled in.
    pub toolchain: BTreeMap<String, String>,
    /// The files of the project that a build reads, but the lock.
    pub sources: Sums,
    /// The files of `zap.lock`.
    pub locks: Sums,
    /// Every dependency, by its name and version or its path.
    #[serde(default)]
    pub packages: Sums,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    format: u32,
    pub release: String,
    pub context: String,
    /// The day the build is of, whenever it is repeated.
    pub date: String,
    /// The commit it was made from; the one that is tagged has this manifest besides.
    pub commit: String,
    #[serde(flatten)]
    pub inputs: Inputs,
    /// The files that came out.
    pub outputs: Sums,
}

/// One name whose checksum is another on two sides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// `outputs`, `sources`, ..
    pub of: &'static str,
    pub name: String,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Changed,
    /// The manifest has it, and it is not there any more.
    Gone,
    /// The manifest does not have it.
    New,
}

/// The checksum of a file's contents, as a manifest has it.
pub fn checksum(bytes: &[u8]) -> String {
    ContentHash::of(bytes).to_string()
}

/// One checksum for many files, with their names.
fn together<'f>(files: impl Iterator<Item = (&'f str, &'f [u8])>) -> String {
    let lines: String = files
        .map(|(name, bytes)| format!("{} {name}\n", checksum(bytes)))
        .collect();
    checksum(lines.as_bytes())
}

/// The project in `dir` as `disk` has it, with what a build of it by this program is made from.
pub fn made_of(
    disk: &dyn Disk,
    dir: &Path,
    cache: Option<PackageCache<'_>>,
) -> Result<(Project, Inputs), ProjectError> {
    let project = Project::discover(disk, dir)?;
    let linked = project.link(disk, cache)?;
    let inputs = Inputs::of(disk, &project, &linked)?;
    Ok((project, inputs))
}

impl Inputs {
    fn of(disk: &dyn Disk, project: &Project, linked: &Linked) -> Result<Inputs, ProjectError> {
        let own = format!("{DIR}/");
        let mut out = Inputs::default();
        for (path, bytes) in files(disk, &project.dir)? {
            if path.starts_with(&own) {
                continue;
            }
            let to = match path.starts_with(LOCK_DIR) {
                true => &mut out.locks,
                false => &mut out.sources,
            };
            to.insert(path, checksum(&bytes));
        }
        for (id, dir) in &linked.dirs {
            let sum = match linked.packages.get(id) {
                Some(package) => package.hash().to_string(),
                None => {
                    let files = files(disk, dir)?;
                    together(files.iter().map(|(p, b)| (p.as_str(), b.as_slice())))
                }
            };
            out.packages.insert(id.to_string(), sum);
        }
        let std = stdlib::embedded();
        let std = together(std.iter().map(|(name, text)| (name.as_str(), text.as_bytes())));
        out.toolchain = BTreeMap::from([
            ("zap".to_owned(), env!("CARGO_PKG_VERSION").to_owned()),
            ("std".to_owned(), std),
        ]);
        Ok(out)
    }

    /// What is another in `now`.
    pub fn differences(&self, now: &Inputs) -> Vec<Difference> {
        let all = [
            ("toolchain", &self.toolchain, &now.toolchain),
            ("sources", &self.sources, &now.sources),
            ("locks", &self.locks, &now.locks),
            ("packages", &self.packages, &now.packages),
        ];
        all.into_iter()
            .flat_map(|(of, was, is)| differences(of, was, is))
            .collect()
    }
}

/// What is another in `is` than in `was`, by name.
pub fn differences(of: &'static str, was: &Sums, is: &Sums) -> Vec<Difference> {
    let names: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
    let told = names.into_iter().filter_map(|name| {
        let kind = match (was.get(name), is.get(name)) {
            (Some(a), Some(b)) if a == b => return None,
            (Some(_), Some(_)) => Kind::Changed,
            (Some(_), None) => Kind::Gone,
            (None, _) => Kind::New,
        };
        Some(Difference {
            of,
            name: name.clone(),
            kind,
        })
    });
    told.collect()
}

impl Manifest {
    pub fn new(release: &str, context: &str, (date, commit): (Date, &str), inputs: Inputs) -> Manifest {
        Manifest {
            format: FORMAT,
            release: release.to_owned(),
            context: context.to_owned(),
            date: date.to_string(),
            commit: commit.to_owned(),
            inputs,
            outputs: Sums::new(),
        }
    }

    /// Where the manifest of the release `tag` is, relative to the project.
    pub fn path(tag: &str) -> String {
        format!("{DIR}/{tag}.toml")
    }

    pub fn text(&self) -> Result<String, String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        Ok(format!(
            "# Written by `zap release`; `zap release {} --verify` builds it again and compares.\n{text}",
            self.release
        ))
    }

    pub fn parse(text: &str) -> Result<Manifest, String> {
        let manifest: Manifest = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        match manifest.format {
            FORMAT => Ok(manifest),
            other => Err(format!("its format is {other}, and this zap reads {FORMAT}")),
        }
    }

    pub fn day(&self) -> Option<Date> {
        Date::parse(&self.date).ok()
    }
}
