//! What a labeller gets: the target, the guideline and the pages as images. No text layer, no label, no
//! library data and no extractor output, so that two passes are blind to all of them.

use super::targets::{Asked, Case};
use serde_json::json;
use std::path::{Path, PathBuf};

/// A capital of 5 pt print is 10 pixels high here, which is still read without a cut-out (README.md has
/// the measurement).
pub const PAGE_DPI: u32 = 200;
pub const CROP_DPI: u32 = 400;
/// Models scale an image down to about this; a fold-out page is not rendered larger.
const LONGEST: f32 = 2600.0;

pub fn dir(cache_root: &Path, case: &str) -> PathBuf {
    cache_root.join("truth").join(case)
}

/// Width and height from the header of a PNG.
pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let at = |i: usize| Some(u32::from_be_bytes(png.get(i..i + 4)?.try_into().ok()?));
    (png.get(12..16)? == b"IHDR").then_some((at(16)?, at(20)?))
}

pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

pub struct Packed {
    pub dir: PathBuf,
    pub pages: usize,
    pub bytes: usize,
    pub size: (u32, u32),
}

pub fn pack(
    root: &Path,
    cache_root: &Path,
    pdf: &[u8],
    case: &Case,
    url: Option<&str>,
    asked: &Asked,
) -> Result<Packed, String> {
    let out = dir(cache_root, &case.case);
    let sizes: Vec<(f32, f32)> = zs_extract::text_pages(pdf)?
        .pages
        .iter()
        .map(|p| (p.width, p.height))
        .collect();
    let mut pages = Vec::new();
    let mut done = Packed {
        dir: out.clone(),
        pages: sizes.len(),
        bytes: 0,
        size: (0, 0),
    };
    for (i, (w, h)) in sizes.iter().enumerate() {
        let n = i as u32 + 1;
        let dpi = PAGE_DPI.min((LONGEST * 72.0 / w.max(*h).max(1.0)) as u32);
        let png = zs_extract::render_page(pdf, n, dpi)?;
        let size = png_size(&png).ok_or_else(|| format!("page {n}: no PNG"))?;
        let file = format!("pages/{n:03}.png");
        write(&out.join(&file), &png)?;
        done.bytes += png.len();
        done.size = (done.size.0.max(size.0), done.size.1.max(size.1));
        let points = |px: u32| (f64::from(px) * 72.0 / f64::from(dpi) * 10.0).round() / 10.0;
        pages.push(json!({
            "page": n, "file": file, "dpi": dpi, "pixels": [size.0, size.1],
            "points": [points(size.0), points(size.1)],
        }));
    }
    let sample = case.sample()?;
    let target = json!({
        "case": case.case,
        "document": {
            "sha256": case.sha256, "url": url, "pages": sizes.len(),
        },
        "manufacturer": case.manufacturer,
        "target": case.target,
        "class": case.class,
        "category": case.category,
        "asks": case.category.as_deref().and_then(super::vocab::category).map(|c| &c.asks),
        "ratings_asked": asked,
        "pins_complete": sample.is_none(),
        "pins_sampled": sample,
        "sample_seed": case.case,
        "points_per_pixel": "72 / dpi of the page",
        "pages": pages,
    });
    let text = serde_json::to_string_pretty(&target).map_err(|e| e.to_string())? + "\n";
    write(&out.join("target.json"), text.as_bytes())?;
    for f in ["GUIDELINE.md", "FORMAT.md"] {
        let from = root.join("data/truth").join(f);
        let text = std::fs::read(&from).map_err(|e| format!("{}: {e}", from.display()))?;
        write(&out.join(f), &text)?;
    }
    Ok(done)
}

pub fn parse_box(s: &str) -> Result<[f64; 4], String> {
    let v: Vec<f64> = s
        .split(',')
        .map(|x| x.trim().parse::<f64>().map_err(|e| format!("{x:?}: {e}")))
        .collect::<Result<_, _>>()?;
    let b: [f64; 4] = v
        .try_into()
        .map_err(|_| "a box is x0,y0,x1,y1 in points".to_owned())?;
    if b.iter().any(|x| !x.is_finite()) || b[0] >= b[2] || b[1] >= b[3] {
        return Err(format!("{b:?} is no box"));
    }
    Ok(b)
}

pub fn crop(pdf: &[u8], page: u32, b: [f64; 4], margin: f64, dpi: u32) -> Result<Vec<u8>, String> {
    let wide = [
        (b[0] - margin).max(0.0) as f32,
        (b[1] - margin).max(0.0) as f32,
        (b[2] + margin) as f32,
        (b[3] + margin) as f32,
    ];
    zs_extract::render_region(pdf, page, wide, dpi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_and_png_headers() {
        assert_eq!(parse_box("1, 2,3.5,4"), Ok([1.0, 2.0, 3.5, 4.0]));
        assert!(parse_box("3,2,1,4").is_err() && parse_box("1,2,3").is_err());
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 1, 2, 0, 0, 0, 3]);
        assert_eq!(png_size(&png), Some((258, 3)));
        assert_eq!(png_size(b"GIF"), None);
    }
}
