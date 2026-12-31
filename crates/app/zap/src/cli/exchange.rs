//! The exchange with mechanical design: `zap export --idx` and `--idf` write the board ([`zap_io::idx`],
//! [`zap_io::idf`]), `zap import idx FILE` turns what the other side changed into a proposal of the session
//! ([`Request::Exchange`]), which a person accepts in the editor. Without a running editor the proposal waits for the
//! next one.

use std::io::Write;
use std::path::{Path, PathBuf};

use zap_build::Build;
use zap_io::{idf, idx};
use zap_protocol::drawing::BOARD_FILE;
use zap_protocol::{Exchange, FileData, Request, Role};

use crate::api;
use crate::cli::args::{ExportArgs, IdxImportArgs};

use crate::cli::error::CliError;
use crate::cli::report::write_all;
use crate::cli::{Env, attach, project};

/// The files the arguments ask for: those with a path of their own where `own` puts it, the others in `out_dir`.
pub fn files(
    args: &ExportArgs,
    build: &Build,
    timestamp: Option<&str>,
    out_dir: &Path,
    own: &dyn Fn(&Path) -> PathBuf,
    env: &Env,
    err: &mut dyn Write,
) -> Result<Vec<(PathBuf, String)>, CliError> {
    let mut out = Vec::new();
    if args.idx.is_none() && args.idf.is_none() {
        return Ok(out);
    }
    let board = build.mechanical().board;
    let plain = idx::Options::default();
    let options = idx::Options {
        name: build.name().to_owned(),
        timestamp: timestamp.map_or(plain.timestamp, |at| format!("{at}Z")),
        ..plain
    };
    let place = |given: &Option<PathBuf>, ending: &str| match given {
        Some(file) => own(file),
        None => out_dir.join(format!("{}.{ending}", options.name)),
    };
    if let Some(file) = &args.idx {
        let text = match &args.since {
            None => Some(idx::baseline(&board, &options)),
            Some(since) => {
                let since = env.cwd.join(since);
                let bytes = std::fs::read(&since).map_err(|e| CliError::at(&since, e))?;
                let before = idx::read(&bytes)
                    .map_err(|e| CliError::exchange(since.display().to_string(), e.message()))?;
                let text = idx::changes(&before.board, &board, &options);
                if text.is_none() {
                    write_all(err, &format!("nothing changed since {}\n", since.display()))?;
                }
                text
            }
        };
        out.extend(text.map(|text| (place(file, "idx"), text)));
    }
    if let Some(file) = &args.idf {
        let files = idf::write(&board, &options.name, &options.timestamp);
        let path = place(file, "emn");
        out.push((path.with_extension("emp"), files.library));
        out.push((path, files.board));
    }
    Ok(out)
}

/// `zap import idx`.
pub fn import(
    args: &IdxImportArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let file = env.resolve(Some(&args.file));
    let project = project::open(env, args.project.as_deref())?;
    crate::cli::edit::not_in_a_tree(&project.dir)?;
    let data = std::fs::read(&file).map_err(|e| CliError::at(&file, e))?;
    let seat = attach::session(&project, env, Role::Writer, err)?;
    let mut agent = seat.agent();
    let name = file
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let outcome = agent.change(Request::Exchange(Exchange {
        name,
        data: Some(FileData(data)),
    }))?;
    let Some(id) = outcome.proposal else {
        write_all(out, &format!("nothing changed since {BOARD_FILE}\n"))?;
        return Ok(0);
    };
    let open = api::calls::proposals(&mut agent);
    let said = open
        .iter()
        .find(|p| p.id == id)
        .and_then(|p| p.transaction.intent.clone());
    let text = format!("proposed as {}: {}\n", id.0, said.unwrap_or_default());
    write_all(out, &text)?;
    Ok(0)
}
