//! `zap doc`: a document about the design as PDF. The Typst file is written from a template when it is not there and is
//! the person's from then on; the data it shows goes to `out/typst/<context>`, where the `typst` program finds it too.
//! A design with findings is documented with them; the exit code says that it has errors.

use std::fs;
use std::io::Write;
use std::sync::Arc;

use zap_base::diag::{Report, Severity};
use zap_build::Checks;
use zap_typst::Template;

use crate::cli::Env;
use crate::cli::args::DocArgs;
use crate::cli::commands::{open_current, report_beside, write_file};
use crate::cli::error::CliError;
use crate::cli::report::{MessageFormat, write_all};
use crate::cli::{project, typst};
use crate::doc::{ProjectFiles, Sets};

pub fn doc(args: &DocArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.common.path.as_deref())?;
    let run = open_current(
        project,
        env,
        args.common.context.as_deref(),
        args.common.code(),
        err,
    )?;
    let dir = run.project.dir.clone();
    let a = run.build.analysis(Checks::Footprints);
    let failed = report_beside(&a.sources, &a.diagnostics, &args.common, false, out, err)?;
    if !run.build.elaborated().elaborated {
        return Ok(1);
    }

    let sets = Arc::new(Sets::new(Arc::clone(&run.build), run.build.date()));
    let set = Arc::clone(sets.own());
    let template: &Template = args.template;
    let main = match &args.file {
        Some(file) => file.clone(),
        None => zap_protocol::document::path(template.name, set.named_context().as_deref()),
    };
    let path = dir.join(&main);
    let is_new = !path.exists();
    if is_new {
        write_file(&path, &template.document(run.build.name(), set.context()))?;
    }
    let data = typst::default_dir(&dir, &set);
    typst::write(&data, &set)?;

    let root = dir.clone();
    let read = move |path: &str| fs::read(root.join(path)).map_err(|e| e.to_string());
    let files = Arc::new(ProjectFiles::new(Some(sets), Box::new(read)));
    let compiled = zap_typst::compile(files, &main, run.build.date());
    say(&compiled.problems, args, out, err)?;
    let Some(document) = compiled.document else {
        return Ok(1);
    };
    let pdf = match document.pdf() {
        Ok(pdf) => pdf,
        Err(problems) => {
            say(&problems, args, out, err)?;
            return Ok(1);
        }
    };
    let target = match &args.pdf {
        Some(file) => env.cwd.join(file),
        None => dir.join("out").join(&main).with_extension("pdf"),
    };
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| CliError::at(parent, e))?;
    }
    fs::write(&target, pdf).map_err(|e| CliError::at(&target, e))?;
    if args.common.message_format == MessageFormat::Human {
        let from = if is_new {
            "made from the template"
        } else {
            "as it is"
        };
        let pages = document.page_count();
        let said = format!(
            "wrote {} ({pages} page{}) from {main} ({from}) and the data to {}\n",
            target.display(),
            if pages == 1 { "" } else { "s" },
            data.display()
        );
        write_all(err, &said)?;
    }
    let warned = args.common.deny_warnings && !compiled.problems.is_empty();
    Ok(u8::from(failed || warned))
}

/// Writes what Typst found, one line per problem or one JSON object.
fn say(
    problems: &[Report],
    args: &DocArgs,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), CliError> {
    for problem in problems {
        if args.common.message_format != MessageFormat::Human {
            let line =
                serde_json::to_string(problem).map_err(|e| CliError::doc(crate::doc::DocError::json(e)))?;
            write_all(out, &format!("{line}\n"))?;
            continue;
        }
        let word = if problem.severity == Severity::Error {
            "error"
        } else {
            "warning"
        };
        let place = problem.location.as_ref().map(|l| match l.start {
            Some(at) => format!("{}:{}:{}: ", l.file, at.line + 1, at.column + 1),
            None => format!("{}: ", l.file),
        });
        let mut text = format!("{}{word}: {}\n", place.unwrap_or_default(), problem.message);
        for hint in &problem.hints {
            text.push_str(&format!("  hint: {hint}\n"));
        }
        write_all(err, &text)?;
    }
    Ok(())
}
