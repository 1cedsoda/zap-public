//! The KiCad libraries as an offline connection: a Git checkout of `kicad-symbols` and `kicad-footprints`
//! (KiCad 10 layout: one `.kicad_sym` per symbol inside `<Lib>.kicad_symdir`, one `.kicad_mod` per
//! footprint inside `<Lib>.pretty`). 3D models are not checked out; they are pulled on demand from the
//! `kicad-packages3D` repository when a body is needed.

pub mod catalogue;

use crate::http::{Https, Transport};
use crate::packages::{Wanted, footprint_parent, outline_fact};
use crate::record::{Fact, FileRef, Link, ListScope, Parent, Record, Target};
use crate::{Capability, ConnectError, Descriptor, Latency, Provider, Result};
use catalogue::{Known, is_number, maker_name, maker_of};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use zs_identity::{PackageName, base_mpn, manufacturer_slug, mpn, mpn_key};
use zs_model::{ArtifactKind, EntityKind, Key, Value};
use zs_schema::KICAD;
use zs_sexpr::Sexpr;

pub const ID: &str = "kicad";
pub const MODELS_RAW: &str = "https://gitlab.com/kicad/libraries/kicad-packages3D/-/raw/master/";

pub struct Kicad<T: Transport = Https> {
    pub symbols: PathBuf,
    pub footprints: PathBuf,
    pub transport: T,
}

/// Where the model behind a `kicad-packages3D:` locator is downloaded from.
pub fn model_url(locator: &str) -> Option<String> {
    let rel = locator.strip_prefix("kicad-packages3D:")?;
    Some(format!("{MODELS_RAW}{rel}"))
}
impl Kicad<Https> {
    pub fn checkout(upstream: &Path) -> Kicad<Https> {
        Kicad {
            symbols: upstream.join("kicad-symbols"),
            footprints: upstream.join("kicad-footprints"),
            transport: Https::default(),
        }
    }
}

fn property<'a>(sym: &'a Sexpr, name: &str) -> Option<&'a str> {
    sym.all("property")
        .find(|p| p.arg(0) == Some(name))
        .and_then(|p| p.arg(1))
}

fn count_pins(sym: &Sexpr) -> usize {
    let mut n = 0;
    for unit in sym.all("symbol") {
        n += unit.all("pin").count();
    }
    n + sym.all("pin").count()
}

/// Whether a KiCad symbol named `name` stands for the part number `mpn`: equal, or the part number with a
/// suffix (`AP2112K-3.3` for `AP2112K-3.3TRG1`, `BC817` for `BC817-40`).
pub fn names_part(name: &str, number: &str) -> bool {
    let n = mpn(name);
    let m = mpn(number);
    if n.len() < 4 {
        return false;
    }
    m == n
        || base_mpn(&m) == n
        || (m.starts_with(&n) && !m[n.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

impl<T: Transport> Kicad<T> {
    fn symbol_record(&self, lib: &str, dir: &Path, name: &str) -> Result<Option<Record>> {
        let path = dir.join(format!("{name}.kicad_sym"));
        let text = fs::read_to_string(&path)?;
        let parsed = zs_sexpr::parse(&text).map_err(|e| ConnectError::Source {
            connection: ID.into(),
            detail: format!("{}: {e}", path.display()),
        })?;
        let Some(sym) = parsed.all("symbol").next().cloned() else {
            return Ok(None);
        };
        let mut lib_items = vec![
            Sexpr::list(
                "version",
                vec![
                    parsed
                        .get("version")
                        .and_then(|v| v.args().first().cloned())
                        .unwrap_or(Sexpr::atom("20251024")),
                ],
            ),
            Sexpr::list("generator", vec![Sexpr::str("zapsourcing")]),
        ];
        let mut pins = count_pins(&sym);
        if let Some(base) = sym.get("extends").and_then(|e| e.arg(0)) {
            let base_text = fs::read_to_string(dir.join(format!("{base}.kicad_sym")))?;
            if let Ok(b) = zs_sexpr::parse(&base_text)
                && let Some(bs) = b.all("symbol").next()
            {
                pins = count_pins(bs);
                lib_items.push(bs.clone());
            }
        }
        lib_items.push(sym.clone());
        let file = Sexpr::list("kicad_symbol_lib", lib_items).to_pretty();
        let mut facts = vec![
            Fact::own("pin_count", Value::Int { value: pins as i64 }),
            Fact::own("library", Value::text(lib)),
            Fact::own("names_part", Value::text(name)),
        ];
        for p in ["Description", "ki_keywords", "Value", "Reference"] {
            if let Some(v) = property(&sym, p).filter(|v| *v != "~") {
                facts.extend(
                    KICAD
                        .map(p, Value::text(v), vec![])
                        .map(|m| Fact::mapped(Target::Own, m)),
                );
            }
        }
        if let Some(ds) = property(&sym, "Datasheet").filter(|d| d.starts_with("http")) {
            facts.push(Fact::own("datasheet_url", Value::text(ds)));
        }
        let mut links = Vec::new();
        if let Some(fp) = property(&sym, "Footprint").filter(|f| f.contains(':')) {
            facts.push(Fact::own("footprint", Value::text(fp)));
            let stem = fp.split(':').nth(1).unwrap_or(fp);
            let mut keys = vec![Key::new("kicad.footprint", fp)];
            let drawn = fp.split_once(':').and_then(|(lib, stem)| {
                let path = self.footprints.join(format!("{lib}.pretty/{stem}.kicad_mod"));
                zs_target::kicad::read_footprint(&fs::read_to_string(path).ok()?).ok()
            });
            if let Some(p) = footprint_parent(drawn.as_ref(), stem) {
                keys.extend(p.keys);
            }
            links.push(Link {
                relation: "footprint".into(),
                entity: EntityKind::Package,
                keys,
                label: fp.into(),
            });
        }
        Ok(Some(Record {
            key: format!("{lib}:{name}"),
            entity: EntityKind::Symbol,
            label: format!("{lib}:{name}"),
            keys: vec![Key::new("kicad.symbol", format!("{lib}:{name}"))],
            parent: None,
            facts,
            files: vec![FileRef {
                kind: ArtifactKind::SourceFile,
                name: format!("{name}.kicad_sym"),
                media_type: "application/x-kicad-symbol".into(),
                target: Target::Own,
                bytes: Some(file.into_bytes()),
                locator: None,
                upstream: None,
            }],
            links,
        }))
    }

    pub fn footprint_record(&self, lib: &str, path: &Path) -> Result<Option<Record>> {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        let bytes = fs::read(path)?;
        let text = String::from_utf8_lossy(&bytes);
        let parent = footprint_parent(zs_target::kicad::read_footprint(&text).ok().as_ref(), &stem);
        if parent.is_none() && PackageName::parse(&stem).is_none() {
            return Ok(None);
        }
        let parsed = zs_sexpr::parse(&text).map_err(|e| ConnectError::Source {
            connection: ID.into(),
            detail: format!("{}: {e}", path.display()),
        })?;
        let pads = parsed
            .all("pad")
            .filter(|p| p.arg(0).is_some_and(|n| !n.is_empty()))
            .count();
        let mut facts = vec![
            Fact::own("pad_count", Value::Int { value: pads as i64 }),
            Fact::own("library", Value::text(lib)),
        ];
        if let Some(d) = parsed.get("descr").and_then(|d| d.arg(0)) {
            facts.push(Fact::own("description", Value::text(d)));
        }
        if let Some(t) = parsed.get("tags").and_then(|d| d.arg(0)) {
            facts.push(Fact::own("keywords", Value::text(t)));
        }
        facts.extend(outline_fact(parent.as_ref()));
        let mut files = vec![FileRef {
            kind: ArtifactKind::SourceFile,
            name: format!("{stem}.kicad_mod"),
            media_type: "application/x-kicad-footprint".into(),
            target: Target::Own,
            bytes: Some(bytes.clone()),
            locator: None,
            upstream: None,
        }];
        for m in parsed.all("model") {
            let Some(p) = m.arg(0) else { continue };
            let rel = p.split_once("3DMODEL_DIR}/").map_or(p, |(_, r)| r);
            for (ext, media) in [("step", "model/step"), ("wrl", "model/vrml")] {
                let rel = match rel.rsplit_once('.') {
                    Some((base, _)) => format!("{base}.{ext}"),
                    None => continue,
                };
                files.push(FileRef {
                    kind: ArtifactKind::Model3d,
                    name: rel.rsplit('/').next().unwrap_or(&rel).to_owned(),
                    media_type: media.into(),
                    target: Target::Own,
                    bytes: None,
                    locator: Some(format!("kicad-packages3D:{rel}")),
                    upstream: None,
                });
            }
        }
        Ok(Some(Record {
            key: format!("{lib}:{stem}"),
            entity: EntityKind::Package,
            label: format!("{lib}:{stem}"),
            keys: vec![Key::new("kicad.footprint", format!("{lib}:{stem}"))],
            parent,
            facts,
            files,
            links: vec![],
        }))
    }
}

/// The part a symbol stands for, where its datasheet lies on the site of the maker.
fn part_of(lib: &str, name: &str, symbol: &Record) -> Option<Record> {
    let text = |property: &str| {
        let f = symbol.facts.iter().find(|f| f.property == property)?;
        f.value.as_text()
    };
    let url = text("datasheet_url")?;
    let maker = maker_name(maker_of(url).filter(|_| is_number(lib, name))?);
    let upstream = format!("manufacturer:{}", manufacturer_slug(&maker));
    let mut facts = vec![
        Fact::own("mpn", Value::text(name)),
        Fact::own("manufacturer", Value::text(&maker)),
        Fact::own("datasheet_url", Value::text(url)),
    ];
    facts.extend(text("description").map(|d| Fact::own("description", Value::text(d))));
    let links = symbol.links.iter().filter(|l| l.relation == "footprint");
    let packages = links.filter_map(|l| {
        // The first key is the footprint's own, the others are the package it is drawn for.
        let keys = l.keys.get(1..).filter(|k| !k.is_empty())?;
        let label = keys.iter().find(|k| k.namespace == zs_identity::PACKAGE_NAME)?;
        Some(Link {
            relation: "package".into(),
            entity: EntityKind::Package,
            keys: keys.to_vec(),
            label: label.value.clone(),
        })
    });
    Some(Record {
        key: format!("part:{lib}:{name}"),
        entity: EntityKind::Part,
        label: name.into(),
        keys: vec![mpn_key(&maker, name)],
        parent: Some(Parent {
            entity: EntityKind::Manufacturer,
            keys: vec![Key::new("manufacturer", manufacturer_slug(&maker))],
            label: maker,
        }),
        facts,
        files: vec![FileRef {
            kind: ArtifactKind::Document,
            name: format!("{name}.pdf"),
            media_type: "application/pdf".into(),
            target: Target::Own,
            bytes: None,
            locator: Some(url.to_owned()),
            upstream: Some(upstream),
        }],
        links: packages.collect(),
    })
}

fn skip_variant(stem: &str) -> bool {
    ["HandSolder", "Hand", "_Pad", "Wide", "ThermalVias", "TopVias"]
        .iter()
        .any(|v| stem.contains(v))
}

impl<T: Transport> Provider for Kicad<T> {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: ID.into(),
            name: "KiCad libraries".into(),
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
        let mut wanted_footprints: HashSet<String> = HashSet::new();
        let known = Known::new(&scope.mpns);
        let mut parts: HashSet<Key> = HashSet::new();
        let wanted = Wanted::new(&scope.packages);
        let mentioned: HashSet<String> = scope.mentions.iter().map(|m| mpn(m)).collect();
        if !scope.mpns.is_empty() || !mentioned.is_empty() || scope.catalogue {
            let mut dirs: Vec<_> = fs::read_dir(&self.symbols)?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .collect();
            dirs.sort();
            for dir in dirs {
                let Some(lib) = dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".kicad_symdir"))
                else {
                    continue;
                };
                let mut names: Vec<String> = fs::read_dir(&dir)?
                    .filter_map(|e| e.ok())
                    .filter_map(|e| {
                        e.file_name()
                            .to_str()?
                            .strip_suffix(".kicad_sym")
                            .map(str::to_owned)
                    })
                    .collect();
                names.sort();
                for name in names {
                    let is_wanted = mentioned.contains(&mpn(&name)) || known.named(&name).next().is_some();
                    if !is_wanted && !(scope.catalogue && is_number(lib, &name)) {
                        continue;
                    }
                    let Some(r) = self.symbol_record(lib, &dir, &name)? else {
                        continue;
                    };
                    // A longer number that is known already is the part; the library's name is only its beginning.
                    let is_stem = !known.has(&name) && known.named(&name).next().is_some();
                    let part = part_of(lib, &name, &r)
                        .filter(|p| scope.catalogue && !is_stem && parts.insert(p.keys[0].clone()));
                    if !is_wanted && part.is_none() {
                        continue;
                    }
                    for l in &r.links {
                        wanted_footprints.insert(l.label.clone());
                    }
                    out.push(r);
                    out.extend(part);
                }
            }
        }
        let mut libs: Vec<_> = fs::read_dir(&self.footprints)?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .collect();
        libs.sort();
        for lib_dir in libs {
            let Some(lib) = lib_dir
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".pretty"))
            else {
                continue;
            };
            let lib = lib.to_owned();
            let mut files: Vec<_> = fs::read_dir(&lib_dir)?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .collect();
            files.sort();
            for f in files {
                let Some(stem) = f.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let full = format!("{lib}:{stem}");
                let by_symbol = wanted_footprints.contains(&full);
                let by_package = !skip_variant(stem)
                    && PackageName::parse(stem).is_some_and(|p| wanted.has(&p))
                    && (lib.starts_with("Package_")
                        || [
                            "Resistor_SMD",
                            "Capacitor_SMD",
                            "Inductor_SMD",
                            "LED_SMD",
                            "Diode_SMD",
                        ]
                        .contains(&lib.as_str()));
                if (by_symbol || by_package)
                    && let Some(r) = self.footprint_record(&lib, &f)?
                {
                    out.push(r);
                }
            }
        }
        Ok(out)
    }

    fn document(&mut self, locator: &str) -> Result<Vec<u8>> {
        // A datasheet the library links to lies on the maker's site.
        let is_link = locator.starts_with("https://") || locator.starts_with("http://");
        let url = if is_link {
            Some(locator.to_owned())
        } else {
            model_url(locator)
        };
        let url = url.ok_or_else(|| ConnectError::Source {
            connection: ID.into(),
            detail: format!("unknown locator {locator}"),
        })?;
        self.transport.get(&url).map_err(|d| ConnectError::Source {
            connection: ID.into(),
            detail: d,
        })
    }
}

/// The manufacturer slug a KiCad datasheet URL points at, as the upstream of the symbol's facts.
pub fn upstream_from_url(url: &str) -> Option<String> {
    let host = url.split("//").nth(1)?.split('/').next()?;
    let core = host.trim_start_matches("www.").split('.').next()?;
    Some(format!("manufacturer:{}", manufacturer_slug(core)))
}
