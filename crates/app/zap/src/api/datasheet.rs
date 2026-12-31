//! The MCP tool `datasheet`: the user's agent reads a PDF and drafts a component, and Zap compares the draft with the pages.
//! A PDF is named by its checksum and has to be kept on this machine already: an agent with a token names no file and no
//! address here.

use serde_json::json;
use zap_base::world::MemoryWorld;
use zap_build::BuildOptions;
use zap_build::datasheet::check::Document as _;
use zap_lang::project::{ProjectWorld, stdlib};

use crate::api::agent::{Agent, Failure};
use crate::api::mcp::{DatasheetArg, DraftArg};
use crate::datasheet::pdf::PdfDocument;
use crate::datasheet::{built, draft, judge, kept, symbol};

/// The most pages of one answer.
const PAGES: usize = 8;
const WIDTH: u32 = 1200;

/// How a draft is written, for a model that has read no other word about it.
const GUIDE: &str = include_str!("datasheet/guide.md");

pub enum Part {
    Text(String),
    Picture(Vec<u8>),
}

pub fn answer(agent: &mut Agent, arg: &DatasheetArg) -> Result<Vec<Part>, Failure> {
    let missing = |why| Failure::new("datasheet.missing", why);
    let document = kept(&arg.hash).map_err(missing)?;
    if let Some(of) = &arg.check {
        return Ok(vec![Part::Text(check(agent, of, &document)?)]);
    }
    let count = document.count();
    if arg.pages.is_empty() {
        return Ok(vec![Part::Text(format!("{count} pages\n\n{GUIDE}"))]);
    }
    if arg.pages.len() > PAGES {
        return Err(Failure::bad_request(format!("at most {PAGES} pages at a time")));
    }
    let mut out = Vec::new();
    for number in &arg.pages {
        let page = document
            .page(*number)
            .ok_or_else(|| Failure::bad_request(format!("there is no page {number}, only {count}")))?;
        out.push(Part::Text(format!(
            "--- page {number} of {count}\n{}",
            page.text()
        )));
        if arg.pictures {
            out.extend(document.picture(*number, WIDTH).map(Part::Picture));
        }
    }
    Ok(out)
}

fn check(agent: &mut Agent, of: &DraftArg, document: &PdfDocument) -> Result<String, Failure> {
    agent.sync();
    let files = agent.replica().files.values();
    let mut files: Vec<(String, String)> = files.map(|f| (f.path.clone(), f.text.clone())).collect();
    if let Some(text) = &of.text {
        files.retain(|(path, _)| *path != of.path);
        files.push((of.path.clone(), text.clone()));
    }
    let text = files
        .iter()
        .find(|(path, _)| *path == of.path)
        .map(|(_, text)| text);
    let text =
        text.ok_or_else(|| Failure::new("api.unknown_file", format!("`{}` is not a project file", of.path)))?;
    let draft = draft(text, &of.component).ok_or_else(|| {
        let why = format!(
            "`{}` has no component `{}` that states `provenance(source: \"datasheet\", ..)`",
            of.path, of.component
        );
        Failure::new("datasheet.no_draft", why)
    })?;
    let bad = |why: String| Failure::new("datasheet.build", why);
    let bytes = files.into_iter().map(|(path, text)| (path, text.into_bytes()));
    let world = MemoryWorld::from_files(bytes).map_err(|e| bad(e.to_string()))?;
    let world = ProjectWorld::new(world, stdlib::embedded());
    let built = built(world, BuildOptions::default(), &of.path, &of.component).map_err(bad)?;
    let library = crate::cli::library::here(&mut std::io::sink()).ok().flatten();
    let symbol = library.as_ref().and_then(|library| symbol(library, &draft));
    let report = judge(&draft, document, symbol.as_ref(), built);
    let findings: Vec<_> = report
        .findings
        .iter()
        .map(|f| {
            let fact = f.fact.and_then(|i| draft.facts.get(i)).map(|f| &f.text);
            json!({"level": f.level.name(), "check": f.check, "fact": fact, "message": f.message})
        })
        .collect();
    let answer = json!({
        "facts": draft.facts.len(),
        "findings": findings,
        "compared_with_kicad": symbol.map(|s| s.from),
        "next": "No finding does not mean that a fact is right. A person confirms each with `zap datasheet confirm`; do not do that for them.",
    });
    Ok(answer.to_string())
}
