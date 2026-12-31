//! Files of other programs among those of a library: each is seen as the KiCad files it converts to, beside what is there.

use std::collections::BTreeMap;

use zap_io::{altium, easyeda};

use super::kicad::Tree;

#[derive(Debug)]
struct Made {
    /// The path of the file it comes from.
    from: String,
    data: Vec<u8>,
    /// A model of Altium, which is unpacked where somebody reads it: a library can have hundreds.
    is_packed: bool,
    left_out: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Translated {
    tree: Box<dyn Tree>,
    made: BTreeMap<String, Made>,
    is_easyeda: bool,
}

/// The path without `end`, in any case of letters.
fn without<'p>(path: &'p str, end: &str) -> Option<&'p str> {
    let (stem, own) = path.split_at_checked(path.len().checked_sub(end.len())?)?;
    own.eq_ignore_ascii_case(end).then_some(stem)
}

impl Translated {
    /// # Errors
    /// Why a file cannot be read, with its path.
    pub(super) fn of(tree: Box<dyn Tree>) -> Result<Translated, (String, String)> {
        let mut out = Translated {
            tree,
            made: BTreeMap::new(),
            is_easyeda: false,
        };
        for path in out.tree.paths() {
            if let Some(stem) = path.strip_suffix(".json") {
                out.easyeda(&path, stem)?;
            } else if let Some(stem) = without(&path, ".SchLib").or_else(|| without(&path, ".PcbLib")) {
                out.altium(&path, stem)?;
            }
        }
        Ok(out)
    }

    fn open(&self, path: &str) -> Result<Vec<u8>, (String, String)> {
        self.tree.read(path).map_err(|e| (path.to_owned(), e))
    }

    fn easyeda(&mut self, path: &str, stem: &str) -> Result<(), (String, String)> {
        for of in easyeda::read(&String::from_utf8_lossy(&self.open(path)?)) {
            self.is_easyeda = true;
            let at = match of.kind {
                easyeda::Kind::Symbol => format!("{stem}.kicad_symdir/{}.kicad_sym", of.name),
                easyeda::Kind::Footprint => format!("{stem}.pretty/{}.kicad_mod", of.name),
            };
            let mut add = |at: String, data: String| {
                self.made.entry(at).or_insert(Made {
                    from: path.to_owned(),
                    data: data.into_bytes(),
                    is_packed: false,
                    left_out: Vec::new(),
                });
            };
            add(at, of.text);
            if let Some(licence) = of.licence {
                add("LICENSE.txt".to_owned(), licence);
            }
        }
        Ok(())
    }

    fn altium(&mut self, path: &str, stem: &str) -> Result<(), (String, String)> {
        let folder = format!("{stem}.3dshapes");
        let data = self.open(path)?;
        // An empty file is what a repository has of one that was never saved.
        if data.is_empty() {
            return Ok(());
        }
        let read = altium::library::read(&data, &folder);
        for of in read.map_err(|e| (path.to_owned(), e.to_string()))? {
            let name = &of.name;
            let at = match of.kind {
                altium::library::Kind::Symbol => format!("{stem}.kicad_symdir/{name}.kicad_sym"),
                altium::library::Kind::Footprint => format!("{stem}.pretty/{name}.kicad_mod"),
                altium::library::Kind::Model => format!("{folder}/{name}.step"),
            };
            self.made.entry(at).or_insert(Made {
                from: path.to_owned(),
                data: of.data,
                is_packed: of.kind == altium::library::Kind::Model,
                left_out: of.left_out,
            });
        }
        Ok(())
    }

    pub(super) fn is_easyeda(&self) -> bool {
        self.is_easyeda
    }

    /// Whether what was translated has one symbol at most.
    pub(super) fn is_one_part(&self) -> bool {
        let symbols = self.made.keys().filter(|path| path.ends_with(".kicad_sym"));
        symbols.count() <= 1
    }
}

impl Tree for Translated {
    fn paths(&self) -> Vec<String> {
        let mut all = self.tree.paths();
        let new = self.made.keys().filter(|path| !all.contains(path));
        let new: Vec<String> = new.cloned().collect();
        all.extend(new);
        all
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        match self.made.get(path) {
            Some(made) if made.is_packed => altium::library::unpacked(&made.data),
            Some(made) => Ok(made.data.clone()),
            None => self.tree.read(path),
        }
    }

    fn from(&self, path: &str) -> Option<String> {
        self.made.get(path).map(|made| made.from.clone())
    }

    fn left_out(&self, path: &str) -> Vec<String> {
        self.made
            .get(path)
            .map_or_else(Vec::new, |made| made.left_out.clone())
    }
}
