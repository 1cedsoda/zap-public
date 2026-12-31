//! `zap datasheet`: PDFs of datasheets for agents and people, the checks of a component that was drafted from one, and what
//! a person confirms of it (docs/21). Zap has no model of its own: whoever reads the PDF writes the component.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use serde_json::json;
use zap_build::BuildOptions;
use zap_build::datasheet::check::{Document as _, Finding, Level, Report};
use zap_build::datasheet::confirm::{Confirmations, record};
use zap_build::datasheet::facts::Draft;
use zap_build::project::Project;
use zap_fs::OsDisk;
use zap_session::rights::{Act, Actor, admit};

use crate::cli::Env;
use crate::cli::args::{
    DatasheetAddArgs, DatasheetConfirmArgs, DatasheetOf, DatasheetTextArgs, DatasheetViewArgs,
};
use crate::cli::commands::write_file;
use crate::cli::error::CliError;
use crate::cli::git::git;
use crate::cli::library;
use crate::cli::project;
use crate::cli::release::Ask;
use crate::cli::report::write_all;
use crate::datasheet::pdf::PdfDocument;
use crate::datasheet::{built, draft, judge, kept, store, symbol, view};

/// The largest PDF that is fetched.
const LARGEST: u64 = 100 * 1024 * 1024;

fn refused(code: &str, why: impl Into<String>) -> CliError {
    CliError::agent(code.to_owned(), why.into())
}

/// The bytes at an address. Redirects are followed: makers move their files.
fn fetch(url: &str) -> Result<Vec<u8>, CliError> {
    let failed = |e: ureq::Error| refused("datasheet.fetch", format!("{url}: {e}"));
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .https_only(true)
        .user_agent(concat!("zap/", env!("CARGO_PKG_VERSION")))
        .build();
    let agent: ureq::Agent = config.into();
    let mut response = agent.get(url).call().map_err(failed)?;
    let body = response.body_mut().with_config().limit(LARGEST);
    body.read_to_vec().map_err(failed)
}

/// `zap datasheet add`: keeps a PDF and says how a draft names it.
pub fn add(args: &DatasheetAddArgs, env: &Env, out: &mut dyn Write) -> Result<u8, CliError> {
    let data = match args.file.contains("://") {
        true => fetch(&args.file)?,
        false => {
            let path = env.cwd.join(&args.file);
            fs::read(&path).map_err(|e| CliError::at(&path, e))?
        }
    };
    let document = PdfDocument::read(data.clone()).map_err(|why| {
        refused(
            "datasheet.pdf",
            format!("{} is no PDF that can be read: {why}", args.file),
        )
    })?;
    let dir = store().ok_or_else(|| CliError::no_cache())?;
    let path = dir.join(format!("{}.pdf", document.hash()));
    fs::create_dir_all(&dir).map_err(|e| CliError::at(&dir, e))?;
    fs::write(&path, data).map_err(|e| CliError::at(&path, e))?;
    write_all(
        out,
        &format!(
            "sha256:{}\n{} pages, kept as {}\n",
            document.hash(),
            document.count(),
            path.display()
        ),
    )?;
    Ok(0)
}

/// `zap datasheet text`: the text of pages, or one as a picture.
pub fn text(args: &DatasheetTextArgs, env: &Env, out: &mut dyn Write) -> Result<u8, CliError> {
    let document = kept(&args.hash).map_err(|why| refused("datasheet.missing", why))?;
    let count = document.count();
    for number in args.pages.iter().flat_map(|range| range.clone()) {
        let Some(page) = document.page(number) else {
            return Err(refused(
                "datasheet.page",
                format!("there is no page {number}, only {count}"),
            ));
        };
        match &args.png {
            Some(path) => {
                let path = env.cwd.join(path);
                let picture = document.picture(number, args.width).unwrap_or_default();
                fs::write(&path, picture).map_err(|e| CliError::at(&path, e))?;
            }
            None => write_all(out, &format!("--- page {number} of {count}\n{}", page.text()))?,
        }
    }
    Ok(0)
}

/// A draft of a project with what can be said of it.
struct Drafted {
    project: Project,
    /// The file of the component.
    source: String,
    draft: Draft,
    document: PdfDocument,
    report: Report,
    confirmed: Confirmations,
}

fn open(args: &DatasheetOf, env: &Env, err: &mut dyn Write) -> Result<Drafted, CliError> {
    let project = project::open(env, args.project.as_deref())?;
    let files = zap_build::project::files(&OsDisk, &project.dir).map_err(|e| CliError::project(e))?;
    let found = files
        .iter()
        .filter(|(path, _)| path.ends_with(".zap"))
        .find_map(|(path, data)| {
            let draft = draft(std::str::from_utf8(data).ok()?, &args.component)?;
            Some((path.clone(), draft))
        });
    let (source, draft) = found.ok_or_else(|| {
        refused(
            "datasheet.no_draft",
            format!(
                "no component `{}` of the project states `provenance(source: \"datasheet\", ..)`",
                args.component
            ),
        )
    })?;
    let document = match &args.pdf {
        Some(path) => {
            let path = env.cwd.join(path);
            let data = fs::read(&path).map_err(|e| CliError::at(&path, e))?;
            PdfDocument::read(data).map_err(|why| refused("datasheet.pdf", why))?
        }
        None => kept(&draft.hash).map_err(|why| refused("datasheet.missing", why))?,
    };

    let linked = crate::deps::link(&project).map_err(|e| CliError::project(e))?;
    let world = project::memory(&project, &linked, env, None)?;
    let options = BuildOptions {
        name: project.name(),
        ..BuildOptions::linked(linked.links)
    };
    let built =
        built(world, options, &source, &draft.component).map_err(|why| refused("datasheet.build", why))?;
    let symbol = match args.no_library {
        true => None,
        false => match library::here(err)? {
            Some(library) => symbol(&library, &draft),
            None => {
                let text =
                    "note: KiCad's libraries are not here, so no symbol is compared: `zap library fetch`\n";
                write_all(err, text)?;
                None
            }
        },
    };
    let report = judge(&draft, &document, symbol.as_ref(), built);

    let path = project.dir.join(record(&source, &draft.component));
    let confirmed = match fs::read_to_string(&path) {
        Ok(text) => Confirmations::from_toml(&text)
            .map_err(|why| refused("datasheet.record", format!("{}: {why}", path.display())))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Confirmations::default(),
        Err(e) => return Err(CliError::at(&path, e)),
    };
    Ok(Drafted {
        project,
        source,
        draft,
        document,
        report,
        confirmed,
    })
}

fn line(finding: &Finding) -> String {
    format!(
        "{}[{}] {}\n",
        finding.level.name(),
        finding.check,
        finding.message
    )
}

/// `zap datasheet check`: exit code 1 where the pages contradict the draft.
pub fn check(
    args: &DatasheetOf,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let of = open(args, env, err)?;
    let errors = of
        .report
        .findings
        .iter()
        .filter(|f| f.level == Level::Error)
        .count();
    let open = of.confirmed.open(&of.draft);
    if args.json {
        let findings: Vec<_> = of
            .report
            .findings
            .iter()
            .map(|f| json!({"level": f.level.name(), "check": f.check, "fact": f.fact, "message": f.message}))
            .collect();
        let facts: Vec<_> = of.draft.facts.iter().map(|f| &f.text).collect();
        let answer = json!({"component": of.draft.component, "facts": facts, "unconfirmed": open.len(), "findings": findings});
        write_all(out, &format!("{answer}\n"))?;
    } else {
        for finding in &of.report.findings {
            write_all(out, &line(finding))?;
        }
        write_all(
            out,
            &format!(
                "{}: {} facts, {errors} contradicted, {} to look at closely, {} confirmed by nobody\n",
                of.draft.component,
                of.draft.facts.len(),
                of.report.findings.len() - errors,
                open.len()
            ),
        )?;
    }
    Ok(u8::from(errors > 0))
}

/// `zap datasheet view`: every fact beside its page, as one HTML file.
pub fn view(
    args: &DatasheetViewArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let of = open(&args.of, env, err)?;
    let target = match &args.out {
        Some(path) => env.cwd.join(path),
        None => of
            .project
            .dir
            .join(format!("out/datasheet/{}.html", of.draft.component)),
    };
    write_file(
        &target,
        &view::html(&of.draft, &of.document, &of.report, &of.confirmed),
    )?;
    write_all(out, &format!("wrote {}\n", target.display()))?;
    Ok(0)
}

/// `zap datasheet confirm`: asks the person at the terminal about every fact that nobody confirmed.
pub fn confirm(
    args: &DatasheetConfirmArgs,
    env: &Env,
    ask: Ask<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let mut of = open(&args.of, env, err)?;
    if let Some(agent) = crate::server::trees::agent_of(&of.project.dir) {
        admit(&Actor::agent(agent), Act::Approve).map_err(|d| refused(d.code.as_str(), d.message))?;
    }
    if of.draft.hash != of.document.hash() {
        return Err(refused(
            "datasheet.document",
            "the draft names another file than this one: nothing it says can be confirmed with it",
        ));
    }
    let by = match &args.by {
        Some(name) => name.clone(),
        None => name(&of.project.dir)?,
    };
    let today = crate::date::today().ok_or_else(|| CliError::library_date())?;
    let path = of.project.dir.join(record(&of.source, &of.draft.component));
    let mut asked = 0;
    // What is missing is no fact, so no question would tell it.
    for finding in of.report.findings.iter().filter(|f| f.fact.is_none()) {
        write_all(out, &line(finding))?;
    }
    for (index, fact) in of.draft.facts.iter().enumerate() {
        if of.confirmed.of(&of.draft, fact).is_some() {
            continue;
        }
        let mut text = format!("\n{}\n", fact.text);
        for finding in of.report.findings.iter().filter(|f| f.fact == Some(index)) {
            text.push_str(&format!("  {}", line(finding)));
        }
        for reference in &fact.references {
            let Some(page) = of.document.page(reference.page) else {
                continue;
            };
            for (line, _) in page.find_any(&reference.words).into_iter().take(3) {
                let said = page.lines.get(line).map(|l| l.text()).unwrap_or_default();
                text.push_str(&format!("  page {}: {said}\n", reference.page));
            }
        }
        text.push_str("Does the datasheet say this? [y/N/q] ");
        let Some(answer) = ask(&text) else {
            return Err(refused(
                "datasheet.nobody",
                "only a person confirms what a datasheet says: run this at a terminal",
            ));
        };
        asked += 1;
        match answer.to_ascii_lowercase().as_str() {
            "y" | "yes" => {
                of.confirmed.add(&of.draft, fact, &by, today);
                // Each on its own: who stops after half of them keeps that half.
                write_file(&path, &of.confirmed.to_toml())?;
            }
            "q" | "quit" => break,
            _ => {}
        }
    }
    let open = of.confirmed.open(&of.draft).len();
    let said = match (asked, open) {
        (0, 0) => "every fact is confirmed already".to_owned(),
        (_, 0) => "every fact is confirmed".to_owned(),
        _ => format!("{open} of {} facts are confirmed by nobody", of.draft.facts.len()),
    };
    write_all(out, &format!("{}: {said}\n", of.draft.component))?;
    Ok(u8::from(open > 0))
}

/// The name in Git of who is at the terminal.
fn name(dir: &Path) -> Result<String, CliError> {
    let done = git(dir, ["config", "user.name"])?;
    let name = String::from_utf8_lossy(&done.stdout).trim().to_owned();
    match name.is_empty() {
        true => Err(refused(
            "datasheet.name",
            "Git does not know your name: `--by NAME`",
        )),
        false => Ok(name),
    }
}
