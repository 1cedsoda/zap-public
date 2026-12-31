//! A PDF as text with places and as pictures, by `hayro`: pure Rust, and in this program already, because Typst draws the
//! PDFs in a document with it.

use hayro::hayro_interpret::font::Glyph as PdfGlyph;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::hayro_syntax::Pdf;
use hayro::hayro_interpret::util::TransformExt as _;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, GlyphDrawMode, Image, InterpreterCache, InterpreterSettings, Paint,
    PathDrawMode, SoftMask, interpret_page,
};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::kurbo::{Affine, BezPath, Point, Rect};
use hayro::{RenderCache, RenderSettings, render};
use zap_base::world::ContentHash;
use zap_build::datasheet::check::Document;
use zap_build::datasheet::page::{Glyph, Page};

/// The widest picture of a page, in pixels.
const WIDEST: f32 = 4000.0;

pub struct PdfDocument {
    pdf: Pdf,
    hash: String,
}

impl std::fmt::Debug for PdfDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfDocument")
            .field("hash", &self.hash)
            .finish_non_exhaustive()
    }
}

impl PdfDocument {
    /// # Errors
    /// Why the file is no PDF that can be read, one with a password among them.
    pub fn read(data: Vec<u8>) -> Result<PdfDocument, String> {
        let hash = ContentHash::of(&data).to_string();
        let pdf = Pdf::new(data).map_err(|e| format!("{e:?}"))?;
        Ok(PdfDocument { pdf, hash })
    }

    /// A page as PNG, `width` pixels wide; `None` for a page it does not have.
    pub fn picture(&self, number: u32, width: u32) -> Option<Vec<u8>> {
        let page = self.pdf.pages().get(index(number)?)?;
        #[expect(clippy::cast_precision_loss, reason = "a width of some thousand pixels")]
        let scale = (width as f32).clamp(100.0, WIDEST) / page.render_dimensions().0.max(1.0);
        let settings = RenderSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
            ..RenderSettings::default()
        };
        let picture = render(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &settings,
        );
        picture.into_png().ok()
    }
}

fn index(number: u32) -> Option<usize> {
    usize::try_from(number.checked_sub(1)?).ok()
}

impl Document for PdfDocument {
    fn hash(&self) -> &str {
        &self.hash
    }

    fn count(&self) -> u32 {
        u32::try_from(self.pdf.pages().len()).unwrap_or(u32::MAX)
    }

    fn page(&self, number: u32) -> Option<Page> {
        let page = self.pdf.pages().get(index(number)?)?;
        let (width, height) = page.render_dimensions();
        let cache = InterpreterCache::new();
        let area = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let mut context = Context::new(
            page.initial_transform(true).to_kurbo(),
            area,
            &cache,
            page.xref(),
            InterpreterSettings::default(),
        );
        let mut text = Text::default();
        interpret_page(page, &mut context, &mut text);
        Some(Page::of(number, width, height, text.0))
    }
}

/// Keeps the letters and draws nothing.
#[derive(Default)]
struct Text(Vec<Glyph>);

impl<'a> Device<'a> for Text {
    fn draw_glyph(
        &mut self,
        glyph: &PdfGlyph<'a>,
        transform: Affine,
        glyph_transform: Affine,
        _: &Paint<'a>,
        _: &GlyphDrawMode,
    ) {
        let Some(text) = glyph.as_unicode() else { return };
        let text = match text {
            BfString::Char(c) => c.to_string(),
            BfString::String(s) => s,
        };
        let place = transform * glyph_transform;
        let advance = match glyph {
            PdfGlyph::Outline(outline) => outline.advance_width().map_or(500.0, f64::from),
            PdfGlyph::Type3(_) => 500.0,
        };
        let from = place * Point::ZERO;
        let to = place * Point::new(advance, 0.0);
        let up = place * Point::new(0.0, 1000.0);
        // Text on its side belongs to drawings; its lines are not those of the page.
        if (to.y - from.y).abs() > 0.2 * (to.x - from.x).abs() {
            return;
        }
        #[expect(clippy::cast_possible_truncation, reason = "places on a page in points")]
        let single = |x: f64| x as f32;
        let count = text.chars().count().max(1);
        #[expect(clippy::cast_precision_loss, reason = "a ligature has a few letters")]
        let step = (to.x - from.x) / count as f64;
        for (i, char) in text.chars().enumerate() {
            #[expect(clippy::cast_precision_loss, reason = "a ligature has a few letters")]
            let x = from.x + step * i as f64;
            self.0.push(Glyph {
                char,
                x0: single(x),
                x1: single(x + step),
                y: single(from.y),
                size: single((up - from).hypot()),
            });
        }
    }

    fn set_soft_mask(&mut self, _: Option<SoftMask<'a>>) {}
    fn set_blend_mode(&mut self, _: BlendMode) {}
    fn draw_path(&mut self, _: &BezPath, _: Affine, _: &Paint<'a>, _: &PathDrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: Affine) {}
    fn pop_clip_path(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
