//! KiCad's libraries as a schema: each symbol or footprint library is a class. Only the names of the libraries are
//! read, no content.

use crate::Error;
use crate::schema::{Class, Schema};
use std::path::{Path, PathBuf};

/// `$ZS_KICAD_DIR`, or the checkout zs-connect uses; it is only read.
pub fn dir() -> PathBuf {
    std::env::var_os("ZS_KICAD_DIR").map_or_else(
        || {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local/share/zapsourcing/upstream")
        },
        PathBuf::from,
    )
}

pub fn load(head: &Path, upstream: &Path) -> Result<Schema, Error> {
    let mut schema = Schema::load(head)?;
    for (sub, extension, group) in [
        ("kicad-symbols", "kicad_symdir", "symbol"),
        ("kicad-footprints", "pretty", "footprint"),
    ] {
        for path in crate::files(&upstream.join(sub), extension)? {
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            schema.classes.insert(
                format!("{group}:{name}"),
                Class {
                    name: name.replace('_', " "),
                    group: group.to_owned(),
                    ..Class::default()
                },
            );
        }
    }
    Ok(schema)
}
