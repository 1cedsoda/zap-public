//! `zap export --typst [DIR]`: the data set of a context ([`crate::doc`]) as files a Typst document reads (docs/19,
//! "Typst integration"), `out/typst/<context>` in the project by default.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zap_build::Build;

use crate::cli::commands::Run;
use crate::cli::error::CliError;
use crate::doc::DataSet;

/// The data of `run`, of the date of its build.
pub fn data<W>(run: &Run<W>) -> DataSet {
    let build: Arc<Build> = Arc::clone(&run.build);
    let date = build.date();
    DataSet::new(build, date)
}

/// Where the data of `set` goes in the project in `dir` when nobody says.
pub fn default_dir(dir: &Path, set: &DataSet) -> PathBuf {
    dir.join("out/typst").join(set.context())
}

/// Writes every file of `set` into `dir`. A file an earlier set had and this one does not stays; `zap.json` no longer
/// names it.
pub fn write(dir: &Path, set: &DataSet) -> Result<(), CliError> {
    for name in set.names() {
        let Some(bytes) = set.file(name) else { continue };
        let bytes = bytes.map_err(|e| CliError::doc(e))?;
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| CliError::at(parent, e))?;
        }
        fs::write(&path, &bytes).map_err(|e| CliError::at(&path, e))?;
    }
    Ok(())
}
