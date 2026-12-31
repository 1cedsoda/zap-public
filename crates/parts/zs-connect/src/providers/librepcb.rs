//! The LibrePCB base library as an offline connection: a Git checkout of `LibrePCB_Base.lplib`.
//! Packages (with footprints and STEP models) and devices with manufacturer parts are listed; symbols and
//! components travel with their device as files, so the importer can build a symbol and pin map.

use crate::packages::{Wanted, footprint_parent, outline_fact};
use crate::record::{Fact, FileRef, Link, ListScope, Parent, Record, Target};
use crate::{Capability, ConnectError, Descriptor, Latency, Provider, Result};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use zs_identity::{PackageName, mpn, mpn_key};
use zs_model::{ArtifactKind, EntityKind, Key, Value};
use zs_schema::LIBREPCB;
use zs_sexpr::Sexpr;

pub const ID: &str = "librepcb";

pub struct LibrePcb {
    pub root: PathBuf,
}

impl LibrePcb {
    pub fn checkout(upstream: &Path) -> LibrePcb {
        LibrePcb {
            root: upstream.join("LibrePCB_Base.lplib"),
        }
    }

    fn read(&self, rel: &str) -> Result<(Vec<u8>, Sexpr)> {
        let path = self.root.join(rel);
        let bytes = fs::read(&path)?;
        let s = zs_sexpr::parse(&String::from_utf8_lossy(&bytes)).map_err(|e| ConnectError::Source {
            connection: ID.into(),
            detail: format!("{rel}: {e}"),
        })?;
        Ok((bytes, s))
    }

    /// What the library calls the package: its name, else the first keyword a rule knows. A hint beside the
    /// pads: LibrePCB names both three-lead SOT-23 outlines `SOT23-3…`.
    fn package_hint(s: &Sexpr) -> Option<PackageName> {
        let name = s.get("name")?.arg(0)?;
        PackageName::parse(name).or_else(|| {
            s.get("keywords")?
                .arg(0)?
                .split(',')
                .find_map(|k| PackageName::parse(k.trim()))
        })
    }

    /// The package identity of a `package.lp`: its outline by the pads, the hint deciding what they leave open.
    pub fn package_parent(text: &str) -> Option<Parent> {
        let s = zs_sexpr::parse(text).ok()?;
        let hint = LibrePcb::package_hint(&s)
            .map(|n| n.name())
            .or_else(|| Some(s.get("name")?.arg(0)?.to_owned()))?;
        footprint_parent(zs_target::librepcb::read_package(text).ok().as_ref(), &hint)
    }
    fn package_record(&self, uuid: &str) -> Result<Option<Record>> {
        let rel = format!("pkg/{uuid}/package.lp");
        let (bytes, s) = self.read(&rel)?;
        let name = s.get("name").and_then(|n| n.arg(0)).unwrap_or(uuid).to_owned();
        let parent = LibrePcb::package_parent(&String::from_utf8_lossy(&bytes));
        let mut facts = vec![Fact::own(
            "pad_count",
            Value::Int {
                value: s.all("pad").count() as i64,
            },
        )];
        if let Some(d) = s.get("description").and_then(|d| d.arg(0)) {
            facts.push(Fact::own("description", Value::text(d)));
        }
        if let Some(k) = s.get("keywords").and_then(|d| d.arg(0)) {
            facts.push(Fact::own("keywords", Value::text(k)));
        }
        facts.extend(outline_fact(parent.as_ref()));
        let mut files = vec![FileRef {
            kind: ArtifactKind::SourceFile,
            name: "package.lp".into(),
            media_type: "application/x-librepcb-package".into(),
            target: Target::Own,
            bytes: Some(bytes),
            locator: None,
            upstream: None,
        }];
        let dir = self.root.join("pkg").join(uuid);
        let mut steps: Vec<_> = fs::read_dir(&dir)?
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .filter(|n| n.ends_with(".step"))
            .collect();
        steps.sort();
        for model in s.all("3d_model").filter_map(|m| m.arg(0)) {
            let file = format!("{model}.step");
            if steps.contains(&file) {
                files.push(FileRef {
                    kind: ArtifactKind::Model3d,
                    name: file.clone(),
                    media_type: "model/step".into(),
                    target: Target::Own,
                    bytes: None,
                    locator: Some(format!("librepcb:pkg/{uuid}/{file}")),
                    upstream: None,
                });
            }
        }
        Ok(Some(Record {
            key: format!("pkg/{uuid}"),
            entity: EntityKind::Package,
            label: name,
            keys: vec![Key::new("librepcb.package", uuid)],
            parent,
            facts,
            files,
            links: vec![],
        }))
    }
}

fn uuid_dirs(dir: &Path) -> Result<Vec<String>> {
    let mut v: Vec<String> = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .collect();
    v.sort();
    Ok(v)
}

impl Provider for LibrePcb {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: ID.into(),
            name: "LibrePCB base library".into(),
            capabilities: vec![Capability::List, Capability::Documents],
            trust: 0.85,
            latency: Latency::Offline,
            freshness_secs: 30 * 24 * 3600,
            terms: super::terms(ID),
            upstream_of_all: None,
        }
    }

    fn list(&mut self, scope: &ListScope) -> Result<Vec<Record>> {
        let mut out = Vec::new();
        let mut wanted_packages: Vec<String> = Vec::new();
        let wanted: HashMap<String, ()> = scope
            .mpns
            .iter()
            .chain(&scope.mentions)
            .map(|m| (mpn(m), ()))
            .collect();
        for dev in uuid_dirs(&self.root.join("dev"))? {
            let rel = format!("dev/{dev}/device.lp");
            let Ok((bytes, s)) = self.read(&rel) else {
                continue;
            };
            let device_name = s
                .get("name")
                .and_then(|n| n.arg(0))
                .unwrap_or_default()
                .to_owned();
            let package = s
                .get("package")
                .and_then(|p| p.arg(0))
                .unwrap_or_default()
                .to_owned();
            let component = s
                .get("component")
                .and_then(|p| p.arg(0))
                .unwrap_or_default()
                .to_owned();
            for part in s.all("part") {
                let (Some(number), Some(maker)) =
                    (part.arg(0), part.get("manufacturer").and_then(|m| m.arg(0)))
                else {
                    continue;
                };
                if !wanted.contains_key(&mpn(number)) {
                    continue;
                }
                let mut files = vec![FileRef {
                    kind: ArtifactKind::SourceFile,
                    name: "device.lp".into(),
                    media_type: "application/x-librepcb-device".into(),
                    target: Target::Own,
                    bytes: Some(bytes.clone()),
                    locator: None,
                    upstream: None,
                }];
                if let Ok((cb, cs)) = self.read(&format!("cmp/{component}/component.lp")) {
                    files.push(FileRef {
                        kind: ArtifactKind::SourceFile,
                        name: "component.lp".into(),
                        media_type: "application/x-librepcb-component".into(),
                        target: Target::Own,
                        bytes: Some(cb),
                        locator: None,
                        upstream: None,
                    });
                    let mut syms: Vec<String> = Vec::new();
                    for v in cs.all("variant") {
                        for g in v.all("gate") {
                            if let Some(sym) = g.get("symbol").and_then(|x| x.arg(0))
                                && !syms.contains(&sym.to_owned())
                            {
                                syms.push(sym.to_owned());
                            }
                        }
                    }
                    for sym in syms {
                        if let Ok((sb, _)) = self.read(&format!("sym/{sym}/symbol.lp")) {
                            files.push(FileRef {
                                kind: ArtifactKind::SourceFile,
                                name: format!("symbol-{sym}.lp"),
                                media_type: "application/x-librepcb-symbol".into(),
                                target: Target::Own,
                                bytes: Some(sb),
                                locator: None,
                                upstream: None,
                            });
                        }
                    }
                }
                let mut facts = vec![
                    Fact::own("manufacturer", Value::text(maker)),
                    Fact::own("mpn", Value::text(number)),
                    Fact::own("librepcb_device", Value::text(&device_name)),
                ];
                if let Some(d) = s.get("description").and_then(|d| d.arg(0)) {
                    facts.push(Fact::own(
                        "description",
                        Value::text(d.lines().next().unwrap_or(d)),
                    ));
                }
                for a in part.all("attribute") {
                    let (Some(name), Some(value)) = (a.arg(0), a.get("value").and_then(|v| v.arg(0))) else {
                        continue;
                    };
                    let unit = a.get("unit").and_then(|u| u.arg(0)).unwrap_or("none");

                    let scale = match unit {
                        "milliampere" | "millivolt" | "milliwatt" => 1e-3,
                        "microampere" => 1e-6,
                        "picofarad" => 1e-12,
                        "megahertz" => 1e6,
                        _ => 1.0,
                    };
                    let u = match unit {
                        "volt" | "millivolt" => Some(zs_model::Unit::Volt),
                        "ampere" | "milliampere" | "microampere" => Some(zs_model::Unit::Ampere),
                        "watt" | "milliwatt" => Some(zs_model::Unit::Watt),
                        "picofarad" => Some(zs_model::Unit::Farad),
                        "megahertz" => Some(zs_model::Unit::Hertz),
                        _ => None,
                    };
                    let value = match (u, value.parse::<f64>()) {
                        (Some(u), Ok(v)) => Value::qty(v * scale, u),
                        _ => Value::text(value),
                    };
                    facts.extend(
                        LIBREPCB
                            .map(name, value, vec![])
                            .map(|m| Fact::mapped(Target::Own, m)),
                    );
                }
                let mut links = Vec::new();
                if !package.is_empty() {
                    links.push(Link {
                        relation: "footprint".into(),
                        entity: EntityKind::Package,
                        keys: vec![Key::new("librepcb.package", &package)],
                        label: package.clone(),
                    });
                    wanted_packages.push(package.clone());
                }
                out.push(Record {
                    key: format!("dev/{dev}/{number}"),
                    entity: EntityKind::Part,
                    label: number.to_owned(),
                    keys: vec![mpn_key(maker, number)],
                    parent: None,
                    facts,
                    files,
                    links,
                });
            }
        }
        let packages = Wanted::new(&scope.packages);
        for uuid in uuid_dirs(&self.root.join("pkg"))? {
            let by_device = wanted_packages.contains(&uuid);
            let by_package = !by_device
                && self
                    .read(&format!("pkg/{uuid}/package.lp"))
                    .ok()
                    .and_then(|(_, s)| LibrePcb::package_hint(&s))
                    .is_some_and(|p| packages.has(&p));
            if (by_device || by_package)
                && let Some(r) = self.package_record(&uuid)?
            {
                out.push(r);
            }
        }
        Ok(out)
    }

    fn document(&mut self, locator: &str) -> Result<Vec<u8>> {
        let rel = locator
            .strip_prefix("librepcb:")
            .filter(|r| !r.contains(".."))
            .ok_or_else(|| ConnectError::Source {
                connection: ID.into(),
                detail: format!("unknown locator {locator}"),
            })?;
        Ok(fs::read(self.root.join(rel))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pads_tell_the_sot23_outlines_apart() {
        let label = |text: &str| LibrePcb::package_parent(text).map(|p| p.label);
        let to236 = label(include_str!(
            "../../../zs-engine/tests/fixtures/librepcb-sot23-to236.lp"
        ));
        let mo178 = label(include_str!(
            "../../../zs-engine/tests/fixtures/librepcb-sot23-mo178.lp"
        ));
        assert_eq!(to236.as_deref(), Some("SOT-23-3"));
        assert_eq!(mo178.as_deref(), Some("SOT-23-3_MO-178"));
    }
}
