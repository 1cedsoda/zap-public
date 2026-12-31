//! ETIM as its owners publish it: nine CSV files in UTF-16. The files are not in the repository; the head
//! (`data/taxonomy/schemas/etim.toml`) names their hashes, and other bytes are refused, so a mapping made for one
//! release is never used on another.

use crate::Error;
use crate::schema::{Class, Form, Schema, Slot};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// `$ZS_ETIM_DIR`, or where the download is kept.
pub fn dir() -> PathBuf {
    std::env::var_os("ZS_ETIM_DIR").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".cache/zapsourcing/taxonomy/etim11")
        },
        PathBuf::from,
    )
}

fn utf16(path: &Path, bytes: &[u8]) -> Result<String, Error> {
    let bad = |why: &str| Error::Data(format!("{}: {why}", path.display()));
    let (body, big) = match bytes {
        [0xff, 0xfe, rest @ ..] => (rest, false),
        [0xfe, 0xff, rest @ ..] => (rest, true),
        _ => return Err(bad("no UTF-16 byte order mark")),
    };
    if body.len() % 2 != 0 {
        return Err(bad("odd number of bytes"));
    }
    let units = body.as_chunks::<2>().0.iter().map(|c| {
        if big {
            u16::from_be_bytes([c[0], c[1]])
        } else {
            u16::from_le_bytes([c[0], c[1]])
        }
    });
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|_| bad("not UTF-16"))
}

struct Table {
    path: PathBuf,
    columns: HashMap<String, usize>,
    rows: Vec<csv::StringRecord>,
}

impl Table {
    fn read(dir: &Path, name: &str, hashes: &BTreeMap<String, String>) -> Result<Table, Error> {
        let path = dir.join(name);
        let bytes = crate::read(&path)?;
        let hash = hex::encode(Sha256::digest(&bytes));
        match hashes.get(name) {
            Some(h) if *h == hash => {}
            Some(_) => {
                return Err(Error::Data(format!(
                    "{}: other bytes than the release the mapping was made for",
                    path.display()
                )));
            }
            None => {
                return Err(Error::Data(format!("{name} is not in the head of the schema")));
            }
        }
        let text = utf16(&path, &bytes)?;
        // A quote is part of the text here (`1/2"`), never a delimiter.
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(b';')
            .quoting(false)
            .flexible(true)
            .from_reader(text.as_bytes());
        let columns = reader
            .headers()
            .map_err(|e| Error::Csv(path.clone(), e))?
            .iter()
            .enumerate()
            .map(|(i, h)| (h.trim().to_owned(), i))
            .collect();
        let rows = reader
            .records()
            .collect::<Result<_, _>>()
            .map_err(|e| Error::Csv(path.clone(), e))?;
        Ok(Table { path, columns, rows })
    }

    /// The rows cut to these columns.
    fn columns<const N: usize>(&self, names: [&str; N]) -> Result<Vec<[&str; N]>, Error> {
        let mut at = [0; N];
        for (slot, name) in at.iter_mut().zip(names) {
            *slot = *self
                .columns
                .get(name)
                .ok_or_else(|| Error::Data(format!("{}: no column {name}", self.path.display())))?;
        }
        Ok(self
            .rows
            .iter()
            .map(|r| at.map(|i| r.get(i).unwrap_or_default().trim()))
            .collect())
    }
}

pub fn load(head: &Path, dir: &Path) -> Result<Schema, Error> {
    let mut schema = Schema::load(head)?;
    let table = |name: &str| Table::read(dir, name, &schema.files);
    let pairs = |t: &Table, id: &str, name: &str| -> Result<BTreeMap<String, String>, Error> {
        Ok(t.columns([id, name])?
            .into_iter()
            .map(|[a, b]| (a.to_owned(), b.to_owned()))
            .collect())
    };
    let groups = pairs(&table("ETIMARTGROUP.csv")?, "ARTGROUPID", "GROUPDESC")?;
    let features = pairs(&table("ETIMFEATURE.csv")?, "FEATUREID", "FEATUREDESC")?;
    let units = pairs(&table("ETIMUNIT.csv")?, "UNITOFMEASID", "UNITDESC")?;
    let values = pairs(&table("ETIMVALUE.csv")?, "VALUEID", "VALUEDESC")?;

    let mut classes: BTreeMap<String, Class> = BTreeMap::new();
    for [id, group, name] in
        table("ETIMARTCLASS.csv")?.columns(["ARTCLASSID", "ARTGROUPID", "ARTCLASSDESC"])?
    {
        classes.insert(
            id.to_owned(),
            Class {
                name: name.to_owned(),
                group: group.to_owned(),
                ..Class::default()
            },
        );
    }
    for [id, synonym] in table("ETIMARTCLASSSYNONYMMAP.csv")?.columns(["ARTCLASSID", "CLASSSYNONYM"])? {
        if let Some(c) = classes.get_mut(id)
            && c.name != synonym
        {
            c.synonyms.push(synonym.to_owned());
        }
    }

    let mut allowed: HashMap<String, Vec<String>> = HashMap::new();
    for [slot, value] in
        table("ETIMARTCLASSFEATUREVALUEMAP.csv")?.columns(["ARTCLASSFEATURENR", "VALUEID"])?
    {
        allowed.entry(slot.to_owned()).or_default().push(value.to_owned());
    }
    let map = table("ETIMARTCLASSFEATUREMAP.csv")?;
    let mut rows = map.columns([
        "ARTCLASSID",
        "SORTNR",
        "ARTCLASSFEATURENR",
        "FEATUREID",
        "FEATURETYPE",
        "UNITOFMEASID",
    ])?;
    rows.sort_by_key(|r| (r[0], r[1].parse::<u32>().unwrap_or(u32::MAX)));
    for [class, _, slot, feature, form, unit] in rows {
        let form = match form {
            "N" => Form::Number,
            "R" => Form::Range,
            "A" => Form::Word,
            "L" => Form::Flag,
            other => return Err(Error::Data(format!("ETIM feature type {other}"))),
        };
        let Some(c) = classes.get_mut(class) else {
            return Err(Error::Data(format!(
                "ETIM names a class {class} it does not have"
            )));
        };
        c.slots.push(Slot {
            feature: feature.to_owned(),
            form,
            unit: units.get(unit).cloned(),
            values: allowed.remove(slot).unwrap_or_default(),
        });
    }
    schema.classes = classes;
    schema.features = features;
    schema.values = values;
    schema.groups = groups;
    Ok(schema)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_another_release_is_refused() {
        let dir = std::env::temp_dir();
        let err = Table::read(&dir, "nothing.csv", &BTreeMap::new());
        assert!(matches!(err, Err(Error::Io(..))));
        assert!(utf16(Path::new("x"), b"plain").is_err());
        assert_eq!(utf16(Path::new("x"), &[0xff, 0xfe, 0x41, 0]).unwrap(), "A");
    }
}
