//! Lays out the Typst documents of a project and answers the questions about them ([`Query::is_of_document`]) the same way
//! for the editor server, which keeps a [`Desk`] on a thread of its own, and for the command line. A document is laid out
//! again when a file it read or the design it shows is another one.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use zap_base::diag::Report;
use zap_base::world::{ContentHash, Date};
use zap_build::Build;
use zap_lang::project::discover;
use zap_protocol::document::{DocumentPages, DocumentPlace, PageImage, PageInfo, TextPlace};
use zap_protocol::{FileData, Query, QueryResult};
use zap_session::editor::{DocumentQuestion, codes};
use zap_typst::{Compiled, Document};

use crate::doc::{ProjectFiles, Sets};
use crate::server::documents;

/// A file that a document reads may be this large.
const MAX_FILE: u64 = 64 * 1024 * 1024;

/// The width of the picture of a page in pixels when nobody says.
const WIDTH: i64 = 1000;

/// What each file of the project was when a document read it; `None` for one that could not be read.
type Seen = Arc<Mutex<BTreeMap<String, Option<ContentHash>>>>;

struct Laid {
    files: Arc<ProjectFiles>,
    seen: Seen,
    compiled: Compiled,
}

/// The documents looked at last.
#[derive(Default)]
pub struct Desk {
    dir: Option<PathBuf>,
    sets: Option<Arc<Sets>>,
    laid: BTreeMap<String, Laid>,
}

impl std::fmt::Debug for Desk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Desk")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

type Answered<T> = Result<T, (String, String)>;

fn refused<T>(code: &str, message: impl Into<String>) -> Answered<T> {
    Err((code.to_owned(), message.into()))
}

/// Micrometers in points, 1/72 inch.
fn points(um: i64) -> f64 {
    um as f64 * 72.0 / 25_400.0
}

fn micrometers(points: f64) -> i64 {
    (points * 25_400.0 / 72.0).round() as i64
}

/// The file at `path` of the project in `dir`: what the session has opened, else what is on disk. Hidden files and what
/// links lead to are none of the project's.
fn file(dir: Option<&PathBuf>, texts: &BTreeMap<String, String>, path: &str) -> Result<Vec<u8>, String> {
    if let Some(text) = texts.get(path) {
        return Ok(text.clone().into_bytes());
    }
    if !discover::is_document(path) && !discover::is_project_file(path) {
        return Err("this is no file of the project".to_owned());
    }
    match dir {
        Some(dir) => documents::bytes(dir, path, MAX_FILE),
        None => Err("this session has no directory".to_owned()),
    }
}

impl Desk {
    /// For the project in `dir`; without one only opened documents are there.
    pub fn new(dir: Option<PathBuf>) -> Desk {
        Desk {
            dir,
            ..Desk::default()
        }
    }

    pub fn answer(&mut self, question: &DocumentQuestion) -> Answered<QueryResult> {
        match &question.query {
            Query::Document { path } => {
                let compiled = &self.laid_out(path, question)?.compiled;
                Ok(QueryResult::Document(Box::new(pages(compiled))))
            }
            Query::DocumentPage { path, page, width } => {
                let document = self.document(path, question)?;
                let (index, size) = page_of(document, *page)?;
                let width = width.unwrap_or(WIDTH).clamp(16, 4096);
                let png = document.png(index, width as f64 / size.0.max(1.0));
                let hash = document.page_hash(index).unwrap_or_default();
                match png {
                    Some(png) => Ok(QueryResult::DocumentPage(Box::new(PageImage {
                        hash,
                        png: FileData(png),
                    }))),
                    None => refused(codes::BAD_QUERY, "the page cannot be drawn"),
                }
            }
            Query::DocumentPlace {
                path,
                page,
                x_um,
                y_um,
            } => {
                let laid = self.laid_out(path, question)?;
                let document = document_of(path, &laid.compiled)?;
                let (index, _) = page_of(document, *page)?;
                let place = place(document, &laid.files, index, points(*x_um), points(*y_um));
                Ok(QueryResult::DocumentPlace(Box::new(place)))
            }
            Query::DocumentPdf { path } => {
                let made = self.document(path, question)?.pdf();
                match made {
                    Ok(pdf) => Ok(QueryResult::DocumentPdf(FileData(pdf))),
                    Err(problems) => refused("typst.error", first_problem(path, &problems)),
                }
            }
            other => refused(
                codes::BAD_QUERY,
                format!("`{}` is not about a document", other.name()),
            ),
        }
    }

    fn document(&mut self, path: &str, question: &DocumentQuestion) -> Answered<&Document> {
        document_of(path, &self.laid_out(path, question)?.compiled)
    }

    /// The data of the design in question, those of before when it is the same.
    fn data(&mut self, build: Option<&Arc<Build>>, date: Option<Date>) -> Option<Arc<Sets>> {
        let build = build.filter(|b| b.elaborated().elaborated)?;
        match self.sets.as_ref().filter(|sets| sets.is_of(build, date)) {
            Some(sets) => Some(Arc::clone(sets)),
            None => {
                let sets = Arc::new(Sets::new(Arc::clone(build), date));
                self.sets = Some(Arc::clone(&sets));
                Some(sets)
            }
        }
    }

    fn laid_out(&mut self, path: &str, question: &DocumentQuestion) -> Answered<&Laid> {
        if !path.ends_with(".typ") {
            return refused(codes::UNREADABLE, format!("`{path}` is no Typst file"));
        }
        if let Err(why) = file(self.dir.as_ref(), &question.texts, path) {
            self.laid.remove(path);
            return refused(codes::UNREADABLE, format!("`{path}`: {why}"));
        }
        // As `zap doc` states it, which builds the files and not the day the session is of.
        let date = question.date.or_else(|| {
            let dir = self.dir.as_ref()?;
            crate::date::of_build(dir, None).ok().flatten()
        });
        let sets = self.data(question.build.as_ref(), date);
        let same = self.laid.get(path).is_some_and(|laid| {
            let same_design = match (laid.files.sets(), &sets) {
                (Some(before), Some(now)) => Arc::ptr_eq(before, now),
                (None, None) => true,
                _ => false,
            };
            let seen = laid.seen.lock().unwrap_or_else(PoisonError::into_inner);
            (same_design || !laid.files.has_shown_data())
                && laid.compiled.date() == date
                && seen.iter().all(|(path, was)| {
                    let now = file(self.dir.as_ref(), &question.texts, path).ok();
                    now.map(|data| ContentHash::of(&data)) == *was
                })
        });
        if !same {
            let laid = self.lay_out(path, question, sets, date);
            self.laid.insert(path.to_owned(), laid);
        }
        match self.laid.get(path) {
            Some(laid) => Ok(laid),
            None => refused(codes::UNREADABLE, format!("`{path}` is gone")),
        }
    }

    fn lay_out(
        &self,
        path: &str,
        question: &DocumentQuestion,
        sets: Option<Arc<Sets>>,
        date: Option<Date>,
    ) -> Laid {
        let seen = Seen::default();
        let read = {
            let (dir, texts, seen) = (self.dir.clone(), question.texts.clone(), Arc::clone(&seen));
            move |path: &str| {
                let data = file(dir.as_ref(), &texts, path);
                let hash = data.as_ref().ok().map(|data| ContentHash::of(data));
                let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
                seen.insert(path.to_owned(), hash);
                data
            }
        };
        let files = Arc::new(ProjectFiles::new(sets, Box::new(read)));
        let compiled = zap_typst::compile(files.clone(), path, date);
        Laid {
            files,
            seen,
            compiled,
        }
    }
}

fn first_problem(path: &str, problems: &[Report]) -> String {
    let why = problems
        .first()
        .map_or("it cannot be laid out", |p| p.message.as_str());
    format!("`{path}`: {why}")
}

fn document_of<'a>(path: &str, compiled: &'a Compiled) -> Answered<&'a Document> {
    match &compiled.document {
        Some(document) => Ok(document),
        None => refused("typst.error", first_problem(path, &compiled.problems)),
    }
}

/// The index and size of the page `number`, counted from 1.
fn page_of(document: &Document, number: i64) -> Answered<(usize, (f64, f64))> {
    let index = usize::try_from(number.saturating_sub(1)).ok();
    let found = index.and_then(|index| Some((index, document.page_size(index)?)));
    let count = document.page_count();
    match found {
        Some(found) => Ok(found),
        None => refused(
            codes::BAD_QUERY,
            format!("there is no page {number}; the document has {count}"),
        ),
    }
}

fn pages(compiled: &Compiled) -> DocumentPages {
    let document = compiled.document.as_ref();
    let count = document.map_or(0, Document::page_count);
    let page = |index| {
        let document = document?;
        let (width, height) = document.page_size(index)?;
        Some(PageInfo {
            width_um: micrometers(width),
            height_um: micrometers(height),
            hash: document.page_hash(index)?,
        })
    };
    DocumentPages {
        pages: (0..count).filter_map(page).collect(),
        problems: compiled.problems.clone(),
    }
}

fn place(document: &Document, files: &ProjectFiles, page: usize, x: f64, y: f64) -> DocumentPlace {
    let hit = document.at(page, x, y);
    let mark = hit.picture.and_then(|(path, x, y)| {
        let (set, name) = files.data(&path)?.ok()?;
        set.drawing(name)?.at(x, y).cloned()
    });
    let source = hit.source.and_then(|l| {
        let start = l.start?;
        Some(TextPlace {
            file: l.file,
            line: start.line,
            column: start.column,
        })
    });
    DocumentPlace {
        document: source,
        statement: mark.as_ref().and_then(|m| text_place(&m.src)),
        path: mark.map(|m| m.path).filter(|path| !path.is_empty()),
    }
}

/// `src/main.zap:41:3`, which counts from 1.
fn text_place(src: &str) -> Option<TextPlace> {
    let mut parts = src.rsplitn(3, ':');
    let column: u32 = parts.next()?.parse().ok()?;
    let line: u32 = parts.next()?.parse().ok()?;
    Some(TextPlace {
        file: parts.next()?.to_owned(),
        line: line.checked_sub(1)?,
        column: column.checked_sub(1)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_statement_is_counted_from_zero() {
        let place = text_place("src/main.zap:41:3").unwrap_or_else(|| panic!("no place"));
        assert_eq!(
            (place.file.as_str(), place.line, place.column),
            ("src/main.zap", 40, 2)
        );
        assert_eq!(text_place(""), None);
    }
}
