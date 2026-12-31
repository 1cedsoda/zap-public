//! Images of the views: a scene as SVG ([`zap_scene::svg`]) and, rasterized from it, as PNG (resvg, with
//! the system's fonts), so a model sees what the person sees.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use zap_protocol::query::ItemSource;
use zap_protocol::{SceneSnapshot, ViewKey};
use zap_scene::{SourceId, SvgOptions, SvgSource};

use crate::api::Failure;

/// Which view to draw.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum View {
    /// A schematic sheet.
    #[default]
    Schematic,
    /// The board (its 2D layers).
    Board,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Svg,
    Png,
}

impl View {
    /// The protocol's view key; `sheet` is the instance whose sheet to draw (empty: the root's).
    pub fn key(&self, sheet: Option<&str>) -> ViewKey {
        match self {
            View::Schematic => ViewKey::Schematic {
                sheet: sheet.unwrap_or_default().to_owned(),
            },
            View::Board => ViewKey::Board,
        }
    }
}

/// A drawn view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// `image/svg+xml` or `image/png`.
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// Draws `snapshot`, its items with the design paths and statements that `sources` gives, as `format`; PNGs are `width` pixels wide (default 1600, at most 8192).
pub fn render(
    snapshot: &SceneSnapshot,
    sources: Vec<ItemSource>,
    format: Format,
    width: Option<u32>,
) -> Result<Image, Failure> {
    let made: BTreeMap<SourceId, SvgSource> = sources
        .into_iter()
        .map(|item| {
            let source = SvgSource {
                path: item.path,
                src: item.src,
            };
            (SourceId(item.id), source)
        })
        .collect();
    let made = |id| made.get(&id).cloned();
    let svg = zap_scene::to_svg_sourced(&snapshot.to_scene(), &SvgOptions::default(), &made);
    match format {
        Format::Svg => Ok(Image {
            mime: "image/svg+xml",
            bytes: svg.into_bytes(),
        }),
        Format::Png => Ok(Image {
            mime: "image/png",
            bytes: png(&svg, width.unwrap_or(1600).clamp(16, 8192))?,
        }),
    }
}

pub(crate) fn png(svg: &str, width: u32) -> Result<Vec<u8>, Failure> {
    let failure = |what: &str| Failure::new("api.render", format!("the PNG could not be made: {what}"));
    let resolvers = resvg::usvg::Resolvers {
        font: fonts(),
        ..resvg::usvg::Resolvers::default()
    };
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default(), &resolvers)
        .map_err(|e| failure(&e.to_string()))?;
    let size = tree.size();
    let scale = width as f32 / size.width().max(1e-3);
    let height = ((size.height() * scale).ceil() as u32).clamp(1, 8192);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height).ok_or_else(|| failure("no pixmap"))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().map_err(|e| failure(&e.to_string()))
}

/// The system's fonts, loaded on first use, once per process.
fn fonts() -> &'static resvg::usvg::FontdbResolver {
    static FONTS: OnceLock<resvg::usvg::FontdbResolver> = OnceLock::new();
    FONTS.get_or_init(resvg::usvg::FontdbResolver::system)
}
