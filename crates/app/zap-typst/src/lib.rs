//! Typst inside our programs (docs/19, "Typst integration"): compiles a document to pages, pictures and PDF, and finds
//! the source behind a place on a page. Reads nothing by itself: every file comes through the port [`Files`], every font
//! is embedded (`fonts/README.md`), and the date is given. The same files give the same bytes.
//!
//! No type of Typst crosses the interface.

mod look;
mod package;
mod world;

use std::sync::Arc;

use typst::diag::{Severity as TypstSeverity, SourceDiagnostic, Tracepoint};
use typst::foundations::{Bytes, Datetime, Smart};
use typst::introspection::PagedPosition;
use typst::layout::{Abs, Frame, FrameItem, Point, Transform};
use typst::syntax::{DiagSpan, FileId, Spanned};
use typst::visualize::ImageKind;
use typst::{World as _, WorldExt as _};
use typst_layout::{Page, PagedDocument};
use zap_base::diag::{Location, Report, Severity};
use zap_base::world::Date;

pub use package::{PACKAGE, TEMPLATES, Template, package_files};

use world::World;

/// The version of Typst documents are compiled with.
pub const VERSION: &str = "0.15.1";

/// No picture of a page is wider or higher, in pixels.
const MAX_PIXELS: f64 = 4096.0;

/// Where the files of a project come from.
pub trait Files: Send + Sync {
    /// The content of the project's file at `path` (`docs/review.typ`), else why there is none, for people.
    fn read(&self, path: &str) -> Result<Vec<u8>, String>;

    /// A file of a package other than ours, `spec` as in an import (`@local/letter:1.0.0`).
    fn package(&self, spec: &str, path: &str) -> Result<Vec<u8>, String>;
}

/// What compiling gave.
#[derive(Debug)]
pub struct Compiled {
    /// `None` after an error.
    pub document: Option<Document>,
    pub problems: Vec<Report>,
    date: Option<Date>,
}

impl Compiled {
    /// The date it was compiled with.
    pub fn date(&self) -> Option<Date> {
        self.date
    }
}

/// A laid out document.
pub struct Document {
    paged: PagedDocument,
    world: World,
    date: Option<Date>,
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Document")
            .field("pages", &self.paged.pages().len())
            .finish_non_exhaustive()
    }
}

/// What lies at a place of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hit {
    /// The file of the picture there, and the place in it as fractions of its width and height.
    pub picture: Option<(String, f64, f64)>,
    /// The statement of the project's Typst source that made it.
    pub source: Option<Location>,
}

/// Compiles the project's file `main`; it is of `date`.
pub fn compile(files: Arc<dyn Files>, main: &str, date: Option<Date>) -> Compiled {
    let world = match World::new(files, main, date) {
        Ok(world) => world,
        Err(why) => {
            return Compiled {
                document: None,
                problems: vec![report(
                    Severity::Error,
                    format!("`{main}`: {why}"),
                    None,
                    Vec::new(),
                )],
                date,
            };
        }
    };
    let result = typst::compile::<PagedDocument>(&world);
    // Results nobody asked for in the last compilations; without this every state of an edited document stays.
    typst::comemo::evict(10);
    let mut found = reports(&world, &result.warnings);
    let document = match result.output {
        Ok(paged) => Some(paged),
        Err(errors) => {
            found.splice(0..0, reports(&world, &errors));
            None
        }
    };
    Compiled {
        document: document.map(|paged| Document { paged, world, date }),
        problems: found,
        date,
    }
}

impl Document {
    pub fn page_count(&self) -> usize {
        self.paged.pages().len()
    }

    /// Width and height of a page in points; `None` beyond the last.
    pub fn page_size(&self, page: usize) -> Option<(f64, f64)> {
        let size = self.paged.pages().get(page)?.frame.size();
        Some((size.x.to_pt(), size.y.to_pt()))
    }

    /// Names what is on a page: equal for pages that look the same.
    pub fn page_hash(&self, page: usize) -> Option<String> {
        let page = self.paged.pages().get(page)?;
        let look = (look::Look(&page.frame), &page.fill);
        Some(format!("{:032x}", typst::utils::hash128(&look)))
    }

    /// A page as PNG with `pixels_per_point`, or fewer when it would be larger than anybody can show.
    pub fn png(&self, page: usize, pixels_per_point: f64) -> Option<Vec<u8>> {
        let page: &Page = self.paged.pages().get(page)?;
        let size = page.frame.size();
        let longest = size.x.to_pt().max(size.y.to_pt()).max(1.0);
        let scale = pixels_per_point.clamp(0.1, 16.0).min(MAX_PIXELS / longest);
        let options = typst_render::RenderOptions {
            pixel_per_pt: scale.into(),
            render_bleed: false,
        };
        typst_render::render(page, &options).encode_png().ok()
    }

    /// The document as PDF, of the date it was compiled with.
    pub fn pdf(&self) -> Result<Vec<u8>, Vec<Report>> {
        let options = typst_pdf::PdfOptions {
            timestamp: self
                .date
                .and_then(|d| Datetime::from_ymd_hms(d.year().into(), d.month(), d.day(), 0, 0, 0))
                .map(typst_pdf::Timestamp::new_utc),
            creator: Smart::Custom(Some(format!("ZapDesigner, Typst {VERSION}"))),
            ..typst_pdf::PdfOptions::default()
        };
        typst_pdf::pdf(&self.paged, &options).map_err(|errors| reports(&self.world, &errors))
    }

    /// What lies at `x`, `y` on a page, in points from its upper left corner.
    pub fn at(&self, page: usize, x: f64, y: f64) -> Hit {
        let Some(shown) = self.paged.pages().get(page) else {
            return Hit::default();
        };
        let point = Point::new(Abs::pt(x), Abs::pt(y));
        let picture = picture_at(&shown.frame, point).and_then(|(data, x, y)| {
            let file = self.world.served(&data)?;
            Some((file, x, y))
        });
        let place = std::num::NonZeroUsize::new(page + 1).map(|page| PagedPosition { page, point });
        let jump = place.and_then(|p| typst_ide::jump_from_click(&self.world, &self.paged, &p));
        let source = match jump {
            Some(typst_ide::Jump::File(file, byte)) => location(&self.world, file, byte..byte),
            _ => None,
        };
        Hit { picture, source }
    }
}

/// The topmost picture at `point` of `frame`: its data and the place in it as fractions.
fn picture_at(frame: &Frame, point: Point) -> Option<(Bytes, f64, f64)> {
    for (at, item) in frame.items().rev() {
        let inside = point - *at;
        match item {
            FrameItem::Group(group) => {
                let Some(back) = inverse(&group.transform) else {
                    continue;
                };
                let inside = inside.transform(back);
                if group
                    .clip
                    .as_ref()
                    .is_some_and(|clip| !clip.contains(typst::visualize::FillRule::NonZero, inside))
                {
                    continue;
                }
                if let Some(found) = picture_at(&group.frame, inside) {
                    return Some(found);
                }
            }
            FrameItem::Image(image, size, _) => {
                let (x, y) = (inside.x / size.x, inside.y / size.y);
                if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) {
                    let data = match image.kind() {
                        ImageKind::Svg(svg) => svg.data().clone(),
                        ImageKind::Raster(raster) => raster.data().clone(),
                        _ => return None,
                    };
                    return Some((data, x, y));
                }
            }
            _ => {}
        }
    }
    None
}

fn inverse(transform: &Transform) -> Option<Transform> {
    transform.invert()
}

fn report(severity: Severity, message: String, location: Option<Location>, hints: Vec<String>) -> Report {
    let code = match severity {
        Severity::Error => "typst.error",
        _ => "typst.warning",
    };
    Report {
        severity,
        code: code.to_owned(),
        message,
        location,
        labels: Vec::new(),
        hints,
        fixes: Vec::new(),
        path: None,
        trace: Vec::new(),
        args: Vec::new(),
    }
}

fn reports(world: &World, found: &[SourceDiagnostic]) -> Vec<Report> {
    let of = |d: &SourceDiagnostic| {
        let severity = match d.severity {
            TypstSeverity::Error => Severity::Error,
            TypstSeverity::Warning => Severity::Warning,
        };
        // An error in a package is shown at the call in the document that led there.
        let calls = d
            .trace
            .iter()
            .map(|t: &Spanned<Tracepoint>| DiagSpan::from(t.span));
        let place = std::iter::once(d.span)
            .chain(calls)
            .find_map(|span| location(world, span.id()?, world.range(span)?));
        let hints = d.hints.iter().map(|h| h.v.to_string()).collect();
        report(severity, d.message.to_string(), place, hints)
    };
    found.iter().map(of).collect()
}

/// The place of `range` in a file of the project; `None` for one of a package.
fn location(world: &World, file: FileId, range: std::ops::Range<usize>) -> Option<Location> {
    if world::package(file).is_some() {
        return None;
    }
    let source = world.source(file).ok()?;
    let lines = zap_base::diag::LineIndex::new(source.text());
    let byte = |at: usize| u32::try_from(at).ok();
    let (start_byte, end_byte) = (byte(range.start)?, byte(range.end)?);
    Some(Location {
        file: file.get().vpath().get_without_slash().to_owned(),
        start: Some(lines.line_col(start_byte)),
        end: Some(lines.line_col(end_byte)),
        start_byte,
        end_byte,
    })
}
