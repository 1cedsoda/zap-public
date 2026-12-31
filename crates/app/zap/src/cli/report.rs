//! Writing diagnostics: rendered text for people (standard error), or one JSON object per line for agents
//! (standard output, `--message-format json`): the shared [`zap_base::diag::Report`] plus its rendered text.

use std::io::Write;

use zap_base::diag::{Diagnostic, Report, Severity};
use zap_lang::project::Sources;
use zap_protocol::query::FindingList;

use crate::cli::error::CliError;

/// How diagnostics are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum MessageFormat {
    /// Rendered with source snippets, to standard error.
    #[default]
    Human,
    /// One JSON object per diagnostic and line, to standard output.
    Json,
}

/// Counts of errors and warnings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub errors: usize,
    pub warnings: usize,
}

impl Tally {
    pub fn of(diagnostics: &[Diagnostic]) -> Tally {
        let count = |severity: Severity| diagnostics.iter().filter(|d| d.severity == severity).count();
        Tally {
            errors: count(Severity::Error),
            warnings: count(Severity::Warning),
        }
    }

    /// Whether the run fails: any error, or any warning when warnings are denied.
    pub fn fails(&self, deny_warnings: bool) -> bool {
        self.errors > 0 || (deny_warnings && self.warnings > 0)
    }
}

/// Writes `diagnostics` in `format`: rendered to `err` with a closing count, or as JSON lines to `out`.
pub fn emit(
    diagnostics: &[Diagnostic],
    sources: &Sources,
    format: MessageFormat,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), CliError> {
    match format {
        MessageFormat::Human => {
            if diagnostics.is_empty() {
                return Ok(());
            }
            let text = zap_base::diag::render_all(diagnostics, sources);
            let tally = Tally::of(diagnostics);
            write_all(err, &format!("{text}\n{}\n", summary(tally)))
        }
        MessageFormat::Json => {
            for diagnostic in diagnostics {
                let line =
                    serde_json::to_string(&to_json(diagnostic, sources)?).map_err(|e| CliError::json(e))?;
                write_all(out, &format!("{line}\n"))?;
            }
            Ok(())
        }
    }
}

/// [`emit`] for the findings of a running session, with the same text.
pub fn emit_list(
    list: &FindingList,
    format: MessageFormat,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), CliError> {
    match format {
        MessageFormat::Human if list.findings.is_empty() => Ok(()),
        MessageFormat::Human => {
            let tally = Tally {
                errors: list.summary.errors,
                warnings: list.summary.warnings,
            };
            write_all(
                err,
                &format!("{}\n{}\n", list.rendered.join("\n"), summary(tally)),
            )
        }
        MessageFormat::Json => {
            for (report, rendered) in list.findings.iter().zip(&list.rendered) {
                let line = serde_json::to_string(&with_text(report, rendered.clone())?)
                    .map_err(|e| CliError::json(e))?;
                write_all(out, &format!("{line}\n"))?;
            }
            Ok(())
        }
    }
}

fn summary(tally: Tally) -> String {
    let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    format!(
        "{}, {}",
        plural(tally.errors, "error"),
        plural(tally.warnings, "warning")
    )
}

/// The JSON form of one diagnostic: its [`Report`] (zero-based lines and char columns, byte offsets;
/// `null` locations for detached spans) with the rendered text as `rendered`.
pub fn to_json(diagnostic: &Diagnostic, sources: &Sources) -> Result<serde_json::Value, CliError> {
    with_text(
        &Report::new(diagnostic, sources),
        zap_base::diag::render(diagnostic, sources),
    )
}

fn with_text(report: &Report, rendered: String) -> Result<serde_json::Value, CliError> {
    let mut value = serde_json::to_value(report).map_err(|e| CliError::json(e))?;
    if let serde_json::Value::Object(fields) = &mut value {
        fields.insert("rendered".to_owned(), rendered.into());
    }
    Ok(value)
}

/// Writes `text`, naming the stream in the error.
pub fn write_all(stream: &mut dyn Write, text: &str) -> Result<(), CliError> {
    stream
        .write_all(text.as_bytes())
        .map_err(|e| CliError::at(std::path::Path::new("<output>"), e))
}
