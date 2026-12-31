//! `zap.lock/packages.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use toml::{Table, Value};
use zap_base::world::{CommitId, ContentHash, Disk};
use zap_solvers::supply::merge::entries;

/// The pin file, relative to the project directory.
pub const PACKAGES_FILE: &str = "zap.lock/packages.toml";

const VERSION: i64 = 1;

/// Why the pin file says nothing.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum PinsError {
    #[code("deps.lock_syntax")]
    #[description("The file is not valid TOML.")]
    Syntax { reason: String },
    #[code("deps.lock_version")]
    #[description("The file has a format this zap does not read; use the zap that wrote it, or a newer one.")]
    Version,
    #[code("deps.lock_entry")]
    #[description("An entry of the file is not complete or not valid.")]
    Entry { entry: String },
}

/// One locked package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackagePin {
    /// How the first project that needs it calls it: part of the name of its copy in `vendor/`.
    pub name: String,
    /// The commit of a Git dependency; `None` for a project on disk.
    pub commit: Option<CommitId>,
    /// What `zap.toml` files ask for that led to the commit (`tag v0.7.2`).
    pub requests: BTreeSet<String>,
    /// [`PackageFiles::hash`](zap_base::world::PackageFiles::hash).
    pub sha256: ContentHash,
    /// The compiled code modules by path, each with its own hash.
    pub modules: BTreeMap<String, ContentHash>,
}

impl PackagePin {
    /// The name of the package's directory in `vendor/`, and of the package in messages and paths: the same wherever
    /// its files are.
    pub fn id(&self) -> String {
        package_id(&self.name, &self.sha256)
    }
}

pub(super) fn package_id(name: &str, hash: &ContentHash) -> String {
    let hash = hash.to_string();
    format!("{name}@{}", hash.get(..12).unwrap_or(&hash))
}

/// The standard library the dependencies were locked with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StdPin {
    /// Of zap.
    pub version: String,
    pub sha256: ContentHash,
}

/// The contents of the pin file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackagePins {
    pub std: Option<StdPin>,
    /// By the address of the repository ([`GitUrl::key`](zap_base::world::GitUrl::key)), or by the directory of a
    /// project on disk relative to this one.
    pub packages: BTreeMap<String, PackagePin>,
}

impl PackagePins {
    /// The pins of the project in `dir`; `None` when it has none.
    pub fn of(disk: &dyn Disk, dir: &Path) -> Result<Option<PackagePins>, String> {
        let file = dir.join(PACKAGES_FILE);
        if disk.kind(&file).is_none() {
            return Ok(None);
        }
        let bytes = disk.read(&file).map_err(|e| e.to_string())?;
        let text = String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned())?;
        PackagePins::from_toml(&text)
            .map(Some)
            .map_err(|e| match e.kind() {
                PinsErrorKind::Syntax { reason } => reason.clone(),
                PinsErrorKind::Entry { entry } => format!("the entry `{entry}` is not valid"),
                PinsErrorKind::Version => e.to_string(),
            })
    }

    pub fn from_toml(text: &str) -> Result<PackagePins, PinsError> {
        let root: Table = text
            .parse()
            .map_err(|e: toml::de::Error| PinsError::syntax(e.message().to_owned()))?;
        if root.get("version").and_then(Value::as_integer) != Some(VERSION) {
            return Err(PinsError::version());
        }
        let std = match root.get("std") {
            None => None,
            Some(value) => {
                let read = || {
                    Some(StdPin {
                        version: value.get("version")?.as_str()?.to_owned(),
                        sha256: hash(value.get("sha256")?)?,
                    })
                };
                Some(read().ok_or_else(|| PinsError::entry("std".to_owned()))?)
            }
        };
        let mut packages = BTreeMap::new();
        for (key, value) in root
            .get("packages")
            .and_then(Value::as_table)
            .into_iter()
            .flatten()
        {
            let pin = pin(value).ok_or_else(|| PinsError::entry(key.clone()))?;
            packages.insert(key.clone(), pin);
        }
        Ok(PackagePins { std, packages })
    }

    /// One package in a line, so that Git merges packages.
    pub fn to_toml(&self) -> String {
        let mut out = String::from(
            "# The packages this project is built with. Written by `zap deps update`; commit it.\nversion = 1\n",
        );
        if let Some(std) = &self.std {
            out.push_str(&format!(
                "std = {{ version = {}, sha256 = \"{}\" }}\n",
                quoted(&std.version),
                std.sha256
            ));
        }
        out.push_str("\n[packages]\n");
        for (key, pin) in &self.packages {
            out.push_str(&format!("{} = {{ name = {}", quoted(key), quoted(&pin.name)));
            if let Some(commit) = &pin.commit {
                let requests: Vec<String> = pin.requests.iter().map(|r| quoted(r)).collect();
                out.push_str(&format!(
                    ", commit = \"{commit}\", requests = [{}]",
                    requests.join(", ")
                ));
            }
            out.push_str(&format!(", sha256 = \"{}\"", pin.sha256));
            if !pin.modules.is_empty() {
                let modules = pin
                    .modules
                    .iter()
                    .map(|(p, h)| format!("{} = \"{h}\"", quoted(p)));
                let modules: Vec<String> = modules.collect();
                out.push_str(&format!(", modules = {{ {} }}", modules.join(", ")));
            }
            out.push_str(" }\n");
        }
        out
    }

    /// Merges what two branches changed. A package both changed differently is left as the base has it, or out when
    /// the base has none, and named in the second result: it no longer fits `zap.toml`, so a build says
    /// `deps.unlocked` until `zap deps update` has decided.
    pub fn merge(
        base: Option<&PackagePins>,
        ours: &PackagePins,
        theirs: &PackagePins,
    ) -> (PackagePins, Vec<String>) {
        let empty = PackagePins::default();
        let base = base.unwrap_or(&empty);
        let (mut packages, open) = entries(&base.packages, &ours.packages, &theirs.packages);
        let mut unsettled = Vec::new();
        for key in open {
            // The same content, asked for in two ways.
            if let (Some(a), Some(b)) = (ours.packages.get(&key), theirs.packages.get(&key))
                && a.commit == b.commit
                && a.sha256 == b.sha256
            {
                let mut both = a.clone();
                both.requests.extend(b.requests.iter().cloned());
                packages.insert(key, both);
            } else {
                unsettled.push(key);
            }
        }
        let std = if ours.std == base.std {
            theirs.std.clone()
        } else {
            ours.std.clone()
        };
        (PackagePins { std, packages }, unsettled)
    }
}

fn quoted(text: &str) -> String {
    Value::String(text.to_owned()).to_string()
}

fn hash(value: &Value) -> Option<ContentHash> {
    ContentHash::parse_hex(value.as_str()?).ok()
}

fn pin(value: &Value) -> Option<PackagePin> {
    let name = value.get("name")?.as_str()?;
    // It becomes the name of a directory.
    let is_name = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let commit = match value.get("commit") {
        None => None,
        Some(commit) => {
            let commit = commit.as_str()?;
            let is_commit = matches!(commit.len(), 40 | 64) && commit.bytes().all(|b| b.is_ascii_hexdigit());
            Some(is_commit.then(|| CommitId::new(commit))?)
        }
    };
    let mut requests = BTreeSet::new();
    for request in value
        .get("requests")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        requests.insert(request.as_str()?.to_owned());
    }
    let mut modules = BTreeMap::new();
    for (path, module) in value
        .get("modules")
        .and_then(Value::as_table)
        .into_iter()
        .flatten()
    {
        modules.insert(path.clone(), hash(module)?);
    }
    is_name.then_some(PackagePin {
        name: name.to_owned(),
        commit,
        requests,
        sha256: hash(value.get("sha256")?)?,
        modules,
    })
}
