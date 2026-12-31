use core::fmt;
use std::collections::BTreeMap;

use crate::world::{ContentHash, ParseError};

#[cfg(test)]
mod tests;

/// `namespace/name` as written in `pkg("ns/name")`. The version is not part of the name: it comes from the
/// lock file.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackageName {
    text: String,
    slash: usize,
}

impl PackageName {
    pub fn parse(text: &str) -> Result<PackageName, ParseError> {
        match text.split_once('/') {
            Some((namespace, name)) if is_segment(namespace) && is_segment(name) => Ok(PackageName {
                text: text.to_owned(),
                slash: namespace.len(),
            }),
            _ => Err(ParseError::package_name(text.to_owned())),
        }
    }

    pub fn namespace(&self) -> &str {
        &self.text[..self.slash]
    }

    pub fn name(&self) -> &str {
        &self.text[self.slash + 1..]
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

fn is_segment(segment: &str) -> bool {
    let mut chars = segment.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

impl fmt::Display for PackageName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for PackageName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PackageName({:?})", self.text)
    }
}

/// `major.minor.patch`; no pre-release or build suffixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackageVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl PackageVersion {
    pub const fn new(major: u32, minor: u32, patch: u32) -> PackageVersion {
        PackageVersion { major, minor, patch }
    }

    pub fn parse(text: &str) -> Result<PackageVersion, ParseError> {
        let mut parts = text.split('.');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(major), Some(minor), Some(patch), None) => {
                match (number(major), number(minor), number(patch)) {
                    (Some(major), Some(minor), Some(patch)) => Ok(PackageVersion { major, minor, patch }),
                    _ => Err(ParseError::package_version(text.to_owned())),
                }
            }
            _ => Err(ParseError::package_version(text.to_owned())),
        }
    }
}

fn number(part: &str) -> Option<u32> {
    let canonical = !part.is_empty()
        && part.bytes().all(|b| b.is_ascii_digit())
        && (part == "0" || !part.starts_with('0'));
    if canonical { part.parse().ok() } else { None }
}

impl fmt::Display for PackageVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// One exact package: a name with the version the lock file chose for it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackageSpec {
    pub name: PackageName,
    pub version: PackageVersion,
}

impl PackageSpec {
    pub fn new(name: PackageName, version: PackageVersion) -> PackageSpec {
        PackageSpec { name, version }
    }
}

impl fmt::Display for PackageSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "@{}:{}", self.name, self.version)
    }
}

/// What `zap.lock` says about one package. The checksum is carried for the adapter that fetches packages;
/// a `World` does not verify it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockEntry {
    pub version: PackageVersion,
    pub checksum: Option<ContentHash>,
}

/// The package part of the lock file, provided by the caller. `pkg("ns/name")` resolves only through it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lock {
    packages: BTreeMap<PackageName, LockEntry>,
}

impl Lock {
    pub fn new() -> Lock {
        Lock::default()
    }

    /// Adds or replaces the entry of `name`.
    pub fn insert(&mut self, name: PackageName, entry: LockEntry) {
        self.packages.insert(name, entry);
    }

    pub fn with(mut self, name: PackageName, version: PackageVersion) -> Lock {
        self.insert(
            name,
            LockEntry {
                version,
                checksum: None,
            },
        );
        self
    }

    pub fn get(&self, name: &PackageName) -> Option<&LockEntry> {
        self.packages.get(name)
    }

    /// The exact package `name` is locked to.
    pub fn spec(&self, name: &PackageName) -> Option<PackageSpec> {
        self.get(name)
            .map(|entry| PackageSpec::new(name.clone(), entry.version))
    }

    /// Locked packages in name order.
    pub fn specs(&self) -> impl Iterator<Item = PackageSpec> + '_ {
        self.packages
            .iter()
            .map(|(name, entry)| PackageSpec::new(name.clone(), entry.version))
    }

    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }
}
