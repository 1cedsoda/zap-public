//! `zap test`: runs the tests of a project (docs 10, spec section 11.3) on the files on disk.

use std::io::Write;

use zap_base::diag::{Diagnostic, render_all};
use zap_lang::project::Sources;
use zap_protocol::query::{QueryResult, TestReport};
use zap_protocol::testing::{AssertionInfo, TestInfo, TestOutcome, TestRun};

use crate::cli::args::TestArgs;
use crate::cli::error::CliError;
use crate::cli::report::{MessageFormat, write_all};
use crate::cli::{Env, commands, project};
use crate::sim::{Settings, Simulation};

/// Exit code 0: every test passed. 1: one did not, or the program has errors. 2: there is nothing to run.
pub fn test(args: &TestArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    let settings = Settings::from_process().in_project(&project.dir);
    let run = commands::open(project, env, args.common.context.as_deref(), args.common.code())?;
    let engine = Simulation::new(&settings).engine_of_tests();
    let wanted = |name: &str| args.name.as_deref().is_none_or(|part| name.contains(part));
    let found = run.build.test(Some(&engine), &wanted, &args.probe);
    let report = zap_session::editor::testing::describe(&run.build, &found);
    match args.common.message_format {
        MessageFormat::Json => {
            let json = serde_json::to_string(&report).map_err(|e| CliError::json(e))?;
            write_all(out, &format!("{json}\n"))?;
        }
        MessageFormat::Human => {
            write_all(out, &plain(&report))?;
            let diagnostics: Vec<Diagnostic> = found.diagnostics().cloned().collect();
            if !diagnostics.is_empty() {
                let mut sources = Sources::new();
                sources.add(run.build.world(), &diagnostics);
                write_all(err, &render_all(&diagnostics, &sources))?;
            }
        }
    }
    if report.tests.is_empty() && report.findings.is_empty() {
        let what = match &args.name {
            Some(name) => format!("no test has `{name}` in its name"),
            None => "the project has no tests: write `test Name for Module { .. }`".to_owned(),
        };
        write_all(err, &format!("zap: {what}\n"))?;
        return Ok(2);
    }
    Ok(u8::from(!report.is_good()))
}

/// The answer of `zap q tests` for people, which is the same.
pub fn plain_result(result: &QueryResult) -> Option<String> {
    match result {
        QueryResult::Tests(report) => Some(plain(report)),
        _ => None,
    }
}

fn plain(report: &TestReport) -> String {
    let mut text: String = report.tests.iter().map(of_test).collect();
    let s = &report.summary;
    let counts = [
        (s.passed, "passed"),
        (s.failed, "failed"),
        (s.undecided, "undecided"),
        (s.not_run, "not run"),
    ];
    let counts: Vec<String> = counts
        .iter()
        .filter(|(n, what)| *n > 0 || *what == "passed")
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
    text.push_str(&format!("{}\n", counts.join(", ")));
    text
}

fn word(outcome: TestOutcome) -> &'static str {
    match outcome {
        TestOutcome::Passed => "passed",
        TestOutcome::Undecided => "undecided",
        TestOutcome::NotRun => "not run",
        TestOutcome::Failed => "FAILED",
    }
}

fn of_test(test: &TestInfo) -> String {
    let mut text = format!("{} for {}: {}\n", test.name, test.subject, word(test.outcome));
    for run in &test.runs {
        text.push_str(&of_run(test, run));
    }
    text
}

fn of_run(test: &TestInfo, run: &TestRun) -> String {
    let mut text = String::new();
    if !run.arguments.is_empty() {
        let name = zap_build::testing::named(&test.name, &run.arguments);
        text.push_str(&format!("  {name}: {}\n", word(run.outcome)));
    }
    text.extend(run.assertions.iter().map(of_assertion));
    text.extend(run.unseen.iter().map(|why| format!("    no curve: {why}\n")));
    // Why it did not pass may be what the simulation left out.
    if run.outcome != TestOutcome::Passed {
        text.extend(run.notes.iter().map(|note| format!("    note: {note}\n")));
    }
    text
}

fn of_assertion(assertion: &AssertionInfo) -> String {
    let mut text = format!("    {}: {}\n", word(assertion.outcome), assertion.text);
    let measured = assertion.measured.iter().map(|line| format!("      {line}\n"));
    text.extend(measured);
    let causes = assertion.causes.iter();
    text.extend(causes.map(|line| format!("      because {line}\n")));
    text
}
