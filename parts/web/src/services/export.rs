use std::io::{Cursor, Write};

use zip::ZipWriter;
use zip::write::SimpleFileOptions;
use zs_engine::Engine;
use zs_model::Id;
use zs_terms::Audience;

/// One part in a CAD format, with its licence notices.
pub fn part(engine: &mut Engine, id: &Id, target: &str, audience: &Audience) -> Result<Vec<u8>, String> {
    let emission = engine.emit(id, target, audience)?;
    let mut files = Vec::new();
    for (path, hash) in &emission.files {
        files.push((path.clone(), engine.artifact_bytes(hash, audience)?));
    }
    if !files.iter().any(|(path, _)| path == "NOTICES.txt") {
        files.push(("NOTICES.txt".to_owned(), emission.notices.into_bytes()));
    }
    archive(&files)
}

/// Many parts as one library.
pub fn library(engine: &mut Engine, ids: &[Id], target: &str, audience: &Audience) -> Result<Vec<u8>, String> {
    archive(&engine.emit_library(ids, target, audience)?.files)
}

fn archive(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in files {
        zip.start_file(path.as_str(), SimpleFileOptions::default())
            .map_err(|error| error.to_string())?;
        zip.write_all(bytes).map_err(|error| error.to_string())?;
    }
    let done = zip.finish().map_err(|error| error.to_string())?;
    Ok(done.into_inner())
}
