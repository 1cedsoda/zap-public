//! One library with many parts, the download of a parts list. Names and order depend only on the set of
//! parts, never on the order they were asked in, so the same list gives the same bytes.

use crate::{File, Loss, PartBundle, Profile, Refusal, Target, safe_name};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use zs_ir::{Footprint, natural};

/// A source whose licence travels with the export.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Notice {
    /// What the notice is about, e.g. `KiCad footprint library`.
    pub source: String,
    pub licence: String,
    pub attribution: String,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct LibraryItem {
    pub part: PartBundle,
    pub notices: Vec<Notice>,
}

/// A part with the name it has in the library.
#[derive(Clone, Debug)]
pub struct NamedPart {
    pub name: String,
    pub part: PartBundle,
    /// Index into [`Library::footprints`]; the bundle's own footprint is the same one before renaming.
    pub footprint: Option<usize>,
    /// Indices into [`Library::models`].
    pub models: Vec<usize>,
}

/// What a target writes: parts with settled names, each shared footprint and model file once.
#[derive(Clone, Debug, Default)]
pub struct Library {
    pub parts: Vec<NamedPart>,
    pub footprints: Vec<Footprint>,
    pub models: Vec<(String, Vec<u8>)>,
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn json<T: Serialize>(v: &T) -> Vec<u8> {
    serde_json::to_vec(v).expect("neutral artifacts serialize")
}

/// The identity of a footprint inside a library. The description is left out: two parts whose sources
/// describe one land pattern differently still share it.
fn footprint_key(fp: &Footprint, models: &[(String, Vec<u8>)]) -> String {
    let models: Vec<&str> = models.iter().map(|(n, _)| n.as_str()).collect();
    digest(&json(&(&fp.name, &fp.pads, &fp.graphics, models)))
}

fn part_key(p: &PartBundle) -> String {
    let models: Vec<String> = p.model_files.iter().map(|(_, b)| digest(b)).collect();
    digest(&json(&(p, models)))
}

fn base_name(p: &PartBundle, profile: &Profile) -> String {
    let own = p
        .symbol
        .as_ref()
        .map(|s| s.name.clone())
        .or_else(|| p.footprint.as_ref().map(|f| f.name.clone()))
        .unwrap_or_default();
    if (profile.naming == "mpn" || own.is_empty()) && !p.record.mpn.is_empty() {
        p.record.mpn.clone()
    } else {
        own
    }
}

/// Names for entries that wish for the same one. Case is ignored, because the names become file names on
/// systems that ignore it. Every entry of a clash is qualified, not only the later one: which part keeps the
/// short name would otherwise depend on what else is in the list.
fn settle(wishes: &[(String, String, String)]) -> Vec<String> {
    let count = |names: &[String]| {
        let mut m: BTreeMap<String, usize> = BTreeMap::new();
        for n in names {
            *m.entry(n.to_lowercase()).or_default() += 1;
        }
        m
    };
    let mut names: Vec<String> = wishes.iter().map(|w| w.0.clone()).collect();
    let clash = count(&names);
    for (n, (_, qualifier, _)) in names.iter_mut().zip(wishes) {
        if clash[&n.to_lowercase()] > 1 && !qualifier.is_empty() {
            *n = format!("{n}_{}", safe_name(qualifier));
        }
    }
    let clash = count(&names);
    for (n, (_, _, key)) in names.iter_mut().zip(wishes) {
        if clash[&n.to_lowercase()] > 1 {
            *n = format!("{n}_{}", &key[..8]);
        }
    }
    names
}

impl Library {
    pub fn single(part: &PartBundle, profile: &Profile) -> Library {
        Library::new(std::slice::from_ref(part), profile)
    }

    pub fn new(parts: &[PartBundle], profile: &Profile) -> Library {
        let mut keyed: Vec<(String, &PartBundle)> = parts.iter().map(|p| (part_key(p), p)).collect();
        keyed.sort_by(|(ka, a), (kb, b)| {
            natural(&a.record.mpn, &b.record.mpn)
                .then_with(|| a.record.mpn.cmp(&b.record.mpn))
                .then_with(|| a.record.manufacturer.cmp(&b.record.manufacturer))
                .then_with(|| ka.cmp(kb))
        });
        keyed.dedup_by(|a, b| a.0 == b.0);

        let mut models: BTreeMap<(String, String), Vec<u8>> = BTreeMap::new();
        let mut prints: BTreeMap<String, Footprint> = BTreeMap::new();
        for (_, p) in &keyed {
            for (n, b) in &p.model_files {
                models.insert((n.clone(), digest(b)), b.clone());
            }
            if let Some(f) = &p.footprint {
                let f = f.clone();
                let e = prints
                    .entry(footprint_key(&f, &p.model_files))
                    .or_insert_with(|| f.clone());
                if json(&f) < json(e) {
                    *e = f;
                }
            }
        }

        let wishes: Vec<_> = models
            .keys()
            .map(|(n, k)| {
                let (stem, _) = n.rsplit_once('.').unwrap_or((n, ""));
                (safe_name(stem), String::new(), k.clone())
            })
            .collect();
        let model_names: Vec<String> = settle(&wishes)
            .into_iter()
            .zip(models.keys())
            .map(|(stem, (n, _))| match n.rsplit_once('.') {
                Some((_, ext)) => format!("{stem}.{ext}"),
                None => stem,
            })
            .collect();
        let model_index = |n: &str, b: &[u8]| {
            let k = (n.to_owned(), digest(b));
            models.keys().position(|m| *m == k).expect("model listed")
        };

        let wishes: Vec<_> = prints
            .iter()
            .map(|(k, f)| (safe_name(&f.name), String::new(), k.clone()))
            .collect();
        let print_names = settle(&wishes);

        let wishes: Vec<_> = keyed
            .iter()
            .map(|(k, p)| (base_name(p, profile), p.record.manufacturer.clone(), k.clone()))
            .collect();
        let names = settle(&wishes);

        let parts = keyed
            .iter()
            .zip(names)
            .map(|((_, p), name)| NamedPart {
                name,
                footprint: p.footprint.as_ref().map(|f| {
                    let k = footprint_key(f, &p.model_files);
                    prints.keys().position(|x| *x == k).expect("listed")
                }),
                models: p.model_files.iter().map(|(n, b)| model_index(n, b)).collect(),
                part: (*p).clone(),
            })
            .collect();
        let mut footprints: Vec<Footprint> = prints.into_values().collect();
        for (f, n) in footprints.iter_mut().zip(print_names) {
            f.name = n;
        }
        Library {
            parts,
            footprints,
            models: model_names.into_iter().zip(models.into_values()).collect(),
        }
    }

    /// The parts that use a footprint, in library order.
    pub fn users(&self, footprint: usize) -> impl Iterator<Item = &NamedPart> {
        self.parts.iter().filter(move |p| p.footprint == Some(footprint))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub mpn: String,
    pub manufacturer: String,
    /// The part's name in the library.
    pub name: String,
    pub footprint: Option<String>,
    pub losses: Vec<Loss>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RefusedPart {
    pub mpn: String,
    pub manufacturer: String,
    pub refusal: Refusal,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LibraryEmission {
    pub target: String,
    pub format: String,
    pub files: Vec<File>,
    pub parts: Vec<LibraryEntry>,
    /// Parts the profile's forbidden losses keep out; they do not stop the others.
    pub refused: Vec<RefusedPart>,
}

/// Writes one library for all parts, with `NOTICES.txt` beside it.
pub fn export(target: &dyn Target, items: &[LibraryItem], profile: &Profile) -> LibraryEmission {
    let mut accepted = Vec::new();
    let mut refused = Vec::new();
    for item in items {
        match target.check(&item.part, profile) {
            Ok(_) => accepted.push(item.part.clone()),
            Err(refusal) => refused.push(RefusedPart {
                mpn: item.part.record.mpn.clone(),
                manufacturer: item.part.record.manufacturer.clone(),
                refusal,
            }),
        }
    }
    refused.sort_by(|a, b| (&a.mpn, &a.manufacturer).cmp(&(&b.mpn, &b.manufacturer)));
    let lib = Library::new(&accepted, profile);
    let mut files = target.write_library(&lib, profile);
    files.push(File {
        path: "NOTICES.txt".into(),
        media_type: "text/plain".into(),
        bytes: notices(&lib, items).into_bytes(),
    });
    files.sort_by(|a, b| a.path.cmp(&b.path));
    LibraryEmission {
        target: target.id().into(),
        format: target.format().into(),
        files,
        parts: lib
            .parts
            .iter()
            .map(|p| LibraryEntry {
                mpn: p.part.record.mpn.clone(),
                manufacturer: p.part.record.manufacturer.clone(),
                name: p.name.clone(),
                footprint: p.footprint.map(|i| lib.footprints[i].name.clone()),
                losses: target.plan(&p.part, profile).losses,
            })
            .collect(),
        refused,
    }
}

fn notices(lib: &Library, items: &[LibraryItem]) -> String {
    let mut by_notice: BTreeMap<&Notice, Vec<&str>> = BTreeMap::new();
    let mut unstated = Vec::new();
    for p in &lib.parts {
        let key = part_key(&p.part);
        let mut found = false;
        for n in items
            .iter()
            .filter(|i| part_key(&i.part) == key)
            .flat_map(|i| &i.notices)
        {
            found = true;
            let users = by_notice.entry(n).or_default();
            if users.last() != Some(&p.name.as_str()) && !users.contains(&p.name.as_str()) {
                users.push(&p.name);
            }
        }
        if !found {
            unstated.push(p);
        }
    }
    let mut s = String::from("Licences of the sources used in this library.\n");
    for (n, users) in by_notice {
        s += &format!("\n{}\n  Licence: {}\n", n.source, n.licence);
        if !n.attribution.is_empty() {
            s += &format!("  Attribution: {}\n", n.attribution);
        }
        if let Some(u) = &n.url {
            s += &format!("  Source: {u}\n");
        }
        s += &format!("  Parts: {}\n", users.join(", "));
    }
    if !unstated.is_empty() {
        s += "\nParts without a source notice\n";
        for p in unstated {
            let l = &p.part.record.licence;
            let l = if l.is_empty() { "not stated" } else { l };
            s += &format!("  {}: licence {l}\n", p.name);
        }
    }
    s
}
