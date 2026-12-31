//! The WebAssembly modules a person decides about, grouped by the project they come with: one update of a dependency
//! is one decision (docs 19, "Security of imported code").

use gpui::SharedString;
use zap_protocol::{ModuleInfo, Standing};

/// The modules of one project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// `None` for the project itself.
    pub dependency: Option<String>,
    pub modules: Vec<ModuleInfo>,
}

impl Group {
    pub fn title(&self) -> SharedString {
        match &self.dependency {
            Some(id) => t!("modules-from", id = id),
            None => t!("modules-own"),
        }
    }

    /// The checksums that trust for `wanted` would add to.
    pub fn checksums(&self, wanted: impl Fn(Standing) -> bool) -> Vec<String> {
        let mut out: Vec<String> = self
            .modules
            .iter()
            .filter(|m| wanted(m.standing))
            .filter_map(|m| m.sha256.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

/// The project's own modules first, then those of each dependency.
pub fn groups(modules: &[ModuleInfo]) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for module in modules {
        match out.iter_mut().find(|g| g.dependency == module.dependency) {
            Some(group) => group.modules.push(module.clone()),
            None => out.push(Group {
                dependency: module.dependency.clone(),
                modules: vec![module.clone()],
            }),
        }
    }
    out.sort_by(|a, b| a.dependency.cmp(&b.dependency));
    out
}

/// How many modules nobody let run yet.
pub fn waiting(modules: &[ModuleInfo]) -> usize {
    let untrusted = modules.iter().filter(|m| m.standing == Standing::Untrusted);
    untrusted.count()
}

/// `1 module waits for trust`.
pub fn waiting_label(count: usize) -> SharedString {
    t!("modules-waiting", count = count)
}

/// Where a module stands, for people.
pub fn standing(module: &ModuleInfo) -> SharedString {
    match module.standing {
        Standing::Trusted => t!("modules-trusted"),
        Standing::Personal => t!("modules-personal"),
        Standing::Untrusted if module.changed => t!("modules-changed"),
        Standing::Untrusted => t!("modules-new"),
        Standing::Missing => t!("modules-missing"),
    }
}

/// `412 kB`.
pub fn size(bytes: u64) -> SharedString {
    match bytes {
        0..1000 => t!("modules-bytes", count = bytes),
        1000..1_000_000 => format!("{} kB", bytes.div_ceil(1000)).into(),
        _ => format!("{}.{} MB", bytes / 1_000_000, bytes % 1_000_000 / 100_000).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(path: &str, dependency: Option<&str>, standing: Standing) -> ModuleInfo {
        ModuleInfo {
            path: path.to_owned(),
            dependency: dependency.map(str::to_owned),
            sha256: (standing != Standing::Missing).then(|| format!("hash of {path}")),
            bytes: 41_200,
            standing,
            changed: false,
            declares: Vec::new(),
        }
    }

    #[test]
    fn one_decision_per_dependency() {
        let modules = [
            module("../rf/a.wasm", Some("../rf"), Standing::Untrusted),
            module("../rf/b.wasm", Some("../rf"), Standing::Personal),
            module("lib/own.wasm", None, Standing::Trusted),
            module("../rf/c.wasm", Some("../rf"), Standing::Missing),
        ];
        let groups = groups(&modules);
        let titles: Vec<SharedString> = groups.iter().map(Group::title).collect();
        assert_eq!(titles, ["In this project", "From ../rf"]);
        assert!(groups[0].checksums(|s| s != Standing::Trusted).is_empty());
        assert_eq!(
            groups[1].checksums(|s| s != Standing::Trusted),
            ["hash of ../rf/a.wasm", "hash of ../rf/b.wasm"],
            "a missing file has nothing to accept"
        );
        assert_eq!(waiting(&modules), 1);
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!(size(999), "999 bytes");
        assert_eq!(size(41_200), "42 kB");
        assert_eq!(size(1_250_000), "1.2 MB");
    }
}
