//! `zap ready`: whether a context can be ordered ([`zap_build::ready`]). The editor and MCP give the same answer from the
//! query `ready`. Exit code 0: it can; 1: it cannot, for the reasons listed.

use std::io::Write;

use zap_build::Build;
use zap_protocol::ready::{ReadyReason, ReadyReport};
use zap_protocol::{Query, QueryResult};

use crate::cli::Env;
use crate::cli::args::ReadyArgs;
use crate::cli::commands::{Run, open_current};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::registry::json;
use crate::cli::report::{MessageFormat, write_all};

pub fn ready(args: &ReadyArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let common = &args.common;
    let project = project::open(env, common.path.as_deref())?;
    // With the trust of this person, to say that it is not enough rather than that there is none.
    let code = common.preview(&project.dir);
    let run = open_current(project, env, common.context.as_deref(), code, err)?;
    let report = verdict(of(&run))?;
    match common.message_format {
        MessageFormat::Json => write_all(out, &json(&report)?)?,
        MessageFormat::Human => write_all(out, &text(&report))?,
    }
    let fails = !report.ready || common.deny_warnings && !report.looks.is_empty();
    Ok(u8::from(fails))
}

fn verdict(answer: Result<QueryResult, (String, String)>) -> Result<ReadyReport, CliError> {
    match answer {
        Ok(QueryResult::Ready(report)) => Ok(*report),
        Ok(_) => Err(CliError::agent(
            "api.protocol".to_owned(),
            "an unexpected answer".to_owned(),
        )),
        Err((code, message)) => Err(CliError::agent(code, message)),
    }
}

/// The verdict about a build that only reads its pins already.
pub(super) fn of_build(build: &Build) -> Result<ReadyReport, CliError> {
    let answer = zap_session::editor::query::answer(build, &Query::Ready { context: None }, None);
    verdict(answer.map_err(|no| (no.code.to_owned(), no.message)))
}
/// The answer of a build that only reads its pins: nothing is routed for the verdict.
pub(super) fn of<W: zap_base::world::World>(run: &Run<W>) -> Result<QueryResult, (String, String)> {
    let build = run.rebuilt(|options| options.solve.read = true);
    zap_session::editor::query::answer(&build, &Query::Ready { context: None }, None)
        .map_err(|no| (no.code.to_owned(), no.message))
}

/// The verdict as people read it.
pub(super) fn text(report: &ReadyReport) -> String {
    let context = match report.context.as_str() {
        "" => "the design".to_owned(),
        name => format!("`{name}`"),
    };
    let mut text = match (report.ready, report.checking) {
        (true, _) => format!("{context} is ready to be ordered\n"),
        (false, true) if report.blocks.is_empty() => format!("{context} is still being checked\n"),
        (false, _) => format!(
            "{context} is not ready: {} to settle\n",
            things(report.blocks.len())
        ),
    };
    for reason in &report.blocks {
        list(&mut text, reason);
    }
    if !report.looks.is_empty() {
        let count = things(report.looks.len());
        text.push_str(&format!("\n{count} to look at before the order:\n"));
        for reason in &report.looks {
            list(&mut text, reason);
        }
    }
    text
}

fn things(count: usize) -> String {
    crate::fab::counted(count, "thing")
}

fn list(text: &mut String, reason: &ReadyReason) {
    let ReadyReason {
        what,
        why,
        todo,
        finding,
        ..
    } = reason;
    text.push_str(&format!("\n{what}: {} [{}]\n", finding.message, finding.code));
    if let Some(at) = &finding.location
        && let Some(start) = at.start
        && !what.starts_with(&at.file)
    {
        text.push_str(&format!("  at:  {}:{start}\n", at.file));
    }
    text.push_str(&format!("  why: {why}\n  do:  {todo}\n"));
}
