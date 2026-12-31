//! Snapshots Git leaves out: the terms of DigiKey and Mouser forbid to pass their data on, and a repository does. The file
//! stays where every build finds it, named in a `.gitignore` beside it. `[supply] commit` in `zap.toml` names the sources
//! whose data the project may commit.

use std::fs;
use std::path::Path;

use zap_solvers::supply::Snapshot;

use crate::cli::commands::write_file;
use crate::cli::error::CliError;
use crate::cli::git::git;

use super::{digikey, element14, mouser, nexar};

#[cfg(test)]
mod tests;

const IGNORE: &str = ".gitignore";

/// The sources whose data stays on this machine, with the sellers their offers name. Nexar passes on what both say, and
/// nobody has read its terms.
const PRIVATE: [(&str, &[&str]); 4] = [
    (mouser::NAME, &["Mouser"]),
    (digikey::NAME, &["DigiKey"]),
    (element14::NAME, &["Farnell", "Newark", "element14"]),
    (nexar::NAME, &[]),
];

/// The sources of `snapshot` whose data `allowed` does not let into the repository. An offer that was copied from another
/// snapshot counts by its seller.
fn withheld(snapshot: &Snapshot, allowed: &[String]) -> Vec<&'static str> {
    // What Nexar gave under the name of a seller needs the word of the project for Nexar only.
    let is_from_nexar = snapshot.sources.iter().any(|s| s == nexar::NAME);
    let sells = |sellers: &[&str]| {
        let mut offers = snapshot.parts.values().flatten();
        let is_theirs = |by: &str| sellers.iter().any(|seller| by.eq_ignore_ascii_case(seller));
        !is_from_nexar && offers.any(|offer| is_theirs(&offer.distributor))
    };
    PRIVATE
        .into_iter()
        .filter(|(source, sellers)| snapshot.sources.iter().any(|s| s == source) || sells(sellers))
        .map(|(source, _)| source)
        .filter(|source| !allowed.iter().any(|a| a == source))
        .collect()
}

/// Makes Git leave out the snapshot in `file`, or take it again when the project allows it now. What to tell about it.
pub(super) fn keep_out(
    file: &Path,
    snapshot: &Snapshot,
    allowed: &[String],
) -> Result<Option<String>, CliError> {
    let (Some(dir), Some(name)) = (file.parent(), file.file_name().and_then(|n| n.to_str())) else {
        return Ok(None);
    };
    let ignore = dir.join(IGNORE);
    let text = match fs::read_to_string(&ignore) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(CliError::at(&ignore, error)),
    };
    let line = format!("/{name}");
    let is_named = text.lines().any(|l| l.trim() == line);
    let withheld = withheld(snapshot, allowed);
    if withheld.is_empty() {
        if is_named {
            let rest = text.lines().filter(|l| l.trim() != line);
            write_file(&ignore, &rest.map(|l| format!("{l}\n")).collect::<String>())?;
        }
        return Ok(None);
    }
    if !is_named {
        let gap = if text.is_empty() || text.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        write_file(&ignore, &format!("{text}{gap}{line}\n"))?;
    }
    let names = withheld.join(", ");
    let quoted: Vec<String> = withheld.iter().map(|s| format!("\"{s}\"")).collect();
    let mut told = format!(
        "Git leaves {name} out ({}), because of the terms of {names}: whoever clones the project fetches its own. With \
         their consent, `[supply] commit = [{}]` in `zap.toml` lets it in",
        ignore.display(),
        quoted.join(", ")
    );
    // A `.gitignore` does nothing for a file that Git has. Without Git there is nothing to say.
    let known = git(dir, ["ls-files", "--error-unmatch", "--", name]);
    if known.is_ok_and(|done| done.status.success()) {
        told.push_str(&format!(
            ". Git already has an earlier {name} and would commit this one: `git rm --cached {}`",
            file.display()
        ));
    }
    Ok(Some(told))
}
