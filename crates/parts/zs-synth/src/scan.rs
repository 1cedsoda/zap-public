//! A page as it comes out of a scanner, a fax or a camera, as a PDF that holds nothing but images.

use crate::label::Spot;
use crate::rng::Rng;
use crate::typeset::run;
use crate::wear::{Grade, LOST, Pose, SOUND, Stamp, Wear, likeness, pieces, posed, restore, worn};
use flate2::{Compression, write::ZlibEncoder};
use serde::Serialize;
use std::io::Write;
use std::path::Path;
use std::process::Command;

pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Gray {
    /// Binary PGM with 8 bits.
    pub fn from_pgm(b: &[u8]) -> Result<Gray, String> {
        let mut at = 0;
        let mut field = || {
            while b.get(at).is_some_and(u8::is_ascii_whitespace) {
                at += 1;
            }
            let from = at;
            while b.get(at).is_some_and(|c| !c.is_ascii_whitespace()) {
                at += 1;
            }
            std::str::from_utf8(&b[from..at]).unwrap_or_default().to_owned()
        };
        let head = [field(), field(), field(), field()];
        let n = |i: usize| {
            head[i]
                .parse::<usize>()
                .map_err(|_| format!("bad PGM head {head:?}"))
        };
        let (w, h) = (n(1)?, n(2)?);
        let px = b.get(at + 1..at + 1 + w * h).ok_or("short PGM")?.to_vec();
        if head[0] != "P5" || head[3] != "255" {
            return Err(format!("not an 8-bit PGM: {head:?}"));
        }
        Ok(Gray { w, h, px })
    }

    pub fn at(&self, x: i64, y: i64) -> f64 {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
            return 255.0;
        }
        f64::from(self.px[y as usize * self.w + x as usize])
    }
}

/// What was done to the pages of one document; goes into the manifest.
#[derive(Clone, Debug, Serialize)]
pub struct Recipe {
    pub grade: Grade,
    pub dpi: u32,
    /// Degrees, one per page.
    pub skew: Vec<f64>,
    pub blur: f64,
    pub noise: f64,
    pub shade: f64,
    /// JPEG quality; `None` is black and white.
    pub quality: Option<u8>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stamped: Vec<usize>,
    /// Characters put back because the wear had taken them and nothing in the label would say so.
    pub restored: usize,
    /// Facts the label calls unreadable.
    pub unreadable: usize,
}

impl Recipe {
    pub fn draw(rng: &mut Rng, pages: usize, least: u32, grade: Grade) -> Recipe {
        let fax = match grade {
            Grade::Office => rng.chance(0.3),
            Grade::Poor => rng.chance(0.5),
            Grade::Photo => false,
        };
        let dpi = match (grade, fax) {
            (Grade::Office, false) => *rng.pick(&[150, 170, 200, 250, 300]),
            (Grade::Photo, _) => *rng.pick(&[180, 200, 220]),
            (Grade::Poor, false) => *rng.pick(&[150, 160, 170]),
            _ => *rng.pick(&[200, 204, 240]),
        };
        let lean = rng.between(-0.9, 0.9);
        let two = |v: f64| (v * 100.0).round() / 100.0;
        let (blur, noise, shade) = match grade {
            Grade::Office => ((0.2, 0.9), (2.0, 11.0), (0.0, 28.0)),
            Grade::Poor => ((1.0, 2.0), (8.0, 15.0), (20.0, 55.0)),
            Grade::Photo => ((0.3, 1.0), (3.0, 7.0), (20.0, 60.0)),
        };
        Recipe {
            grade,
            dpi: dpi.max(least),
            skew: (0..pages)
                .map(|_| two((lean + rng.between(-0.5, 0.5)).clamp(-1.4, 1.4)))
                .collect(),
            blur: two(rng.between(blur.0, blur.1)),
            noise: rng.between(noise.0, noise.1).round(),
            shade: rng.between(shade.0, shade.1).round(),
            quality: (!fax).then(|| *rng.pick(&[35, 45, 55, 70])),
            stamped: Vec::new(),
            restored: 0,
            unreadable: 0,
        }
    }
}

/// One bit per pixel, white is 1.
fn packed(g: &Gray) -> Vec<u8> {
    let row = g.w.div_ceil(8);
    let mut out = vec![0u8; row * g.h];
    for (i, _) in g.px.iter().enumerate().filter(|(_, p)| **p > 127) {
        let (x, y) = (i % g.w, i / g.w);
        out[y * row + x / 8] |= 0x80 >> (x % 8);
    }
    out
}

fn raster(file: &Path, page: usize, dpi: u32) -> Result<Gray, String> {
    let n = page.to_string();
    let pgm = run(Command::new("pdftoppm")
        .args(["-gray", "-r", &dpi.to_string()])
        .args(["-f", &n, "-l", &n, "-singlefile"])
        .arg(file))?;
    Gray::from_pgm(&pgm)
}

/// Rubber stamps of a goods-in desk, a page each.
fn stamps(dir: &Path, rng: &mut Rng, dpi: u32) -> Result<Vec<Gray>, String> {
    let mut words = vec!["RECEIVED", "COPY", "GOODS IN", "CHECKED", "UNCONTROLLED COPY"];
    rng.shuffle(&mut words);
    let mut t = "#set page(width: auto, height: auto, margin: 3pt)\n#set text(font: \"Liberation Sans\", weight: \"bold\")\n".to_owned();
    for (i, w) in words.iter().take(3).enumerate() {
        let date = format!(
            "{:02} / {:02} / {}",
            rng.range(1, 28),
            rng.range(1, 12),
            rng.range(2011, 2025)
        );
        let deg = rng.range(-24, 24);
        if i > 0 {
            t.push_str("#pagebreak()\n");
        }
        t.push_str(&format!("#rotate({deg}deg, reflow: true, rect(stroke: 2.4pt, inset: 9pt, align(center, [#text(size: 24pt, \"{w}\") \\ #text(size: 12pt, \"{date}\")])))\n"));
    }
    let (source, file) = (dir.join("stamps.typ"), dir.join("stamps.pdf"));
    std::fs::write(&source, t).map_err(|e| e.to_string())?;
    run(Command::new("typst")
        .args(["compile", "--creation-timestamp", "0", "--jobs", "1"])
        .arg(&source)
        .arg(&file))?;
    (1..=3).map(|p| raster(&file, p, dpi)).collect()
}

/// Facts of a label. Of anything else on the page a label could not say that it is worn away.
fn labelled(s: &Spot) -> bool {
    s.id.split('|').any(|id| {
        let id = id.strip_prefix("d/").unwrap_or(id);
        [
            "pin:", "rate:", "dim:", "land:", "order:", "pkg:", "std:", "tab:", "code:", "mech:",
        ]
        .iter()
        .any(|k| id.starts_with(k))
    })
}

fn deflate(b: &[u8]) -> Result<Vec<u8>, String> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::new(6));
    e.write_all(b)
        .and_then(|()| e.finish())
        .map_err(|e| e.to_string())
}

struct PageImage {
    w: usize,
    h: usize,
    /// The page in points.
    size: (f64, f64),
    data: Vec<u8>,
    jpeg: bool,
}

/// A PDF of nothing but one image per page.
fn pdf(pages: &[PageImage]) -> Vec<u8> {
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut at = Vec::new();
    let mut object = |out: &mut Vec<u8>, head: String, data: Option<&[u8]>| {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{head}\n", at.len()).bytes());
        if let Some(d) = data {
            out.extend(b"stream\n");
            out.extend(d);
            out.extend(b"\nendstream\n");
        }
        out.extend(b"endobj\n");
    };
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 3 + i * 3)).collect();
    object(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into(), None);
    object(
        &mut out,
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        ),
        None,
    );
    for (i, p) in pages.iter().enumerate() {
        let n = 3 + i * 3;
        let (w, h) = p.size;
        object(
            &mut out,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.2} {h:.2}] /Resources << /XObject << /I {} 0 R >> >> /Contents {} 0 R >>",
                n + 1,
                n + 2
            ),
            None,
        );
        let (bits, filter) = if p.jpeg {
            (8, "DCTDecode")
        } else {
            (1, "FlateDecode")
        };
        object(
            &mut out,
            format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent {bits} /Filter /{filter} /Length {} >>",
                p.w,
                p.h,
                p.data.len()
            ),
            Some(&p.data),
        );
        let draw = format!("q {w:.2} 0 0 {h:.2} 0 0 cm /I Do Q");
        object(
            &mut out,
            format!("<< /Length {} >>", draw.len()),
            Some(draw.as_bytes()),
        );
    }
    let start = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).bytes());
    for a in &at {
        out.extend(format!("{a:010} 00000 n \n").bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
            at.len() + 1
        )
        .bytes(),
    );
    out
}

pub struct Scan {
    pub pdf: Vec<u8>,
    pub spots: Vec<Spot>,
    pub recipe: Recipe,
}

/// The pages a stamp lands on: two of those that hold most pins, and two others.
fn stamped(rng: &mut Rng, spots: &[Spot], pages: usize) -> Vec<usize> {
    let mut count = vec![0usize; pages];
    for s in spots.iter().filter(|s| s.id.starts_with("pin:")) {
        count[s.page as usize - 1] += 1;
    }
    let mut order: Vec<usize> = (0..pages).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(count[i]));
    let mut out: Vec<usize> = order.iter().copied().take(2).collect();
    out.extend((0..2).map(|_| rng.below(pages)));
    out.sort_unstable();
    out.dedup();
    out
}

/// Scan a typeset document. `sizes`: its pages in points; `least`: the resolution its smallest type needs.
///
/// Characters the wear takes away are put back, unless the grade loses characters and a fact of the label holds
/// them: then the fact is marked as lost.
pub fn scan(
    dir: &Path,
    source: &[u8],
    sizes: &[(f64, f64)],
    spots: &[Spot],
    least: u32,
    grade: Grade,
    rng: &mut Rng,
) -> Result<Scan, String> {
    let mut recipe = Recipe::draw(rng, sizes.len(), least, grade);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let file = dir.join("scan-source.pdf");
    std::fs::write(&file, source).map_err(|e| e.to_string())?;
    let mut marks = Vec::new();
    if grade == Grade::Photo {
        marks = stamps(dir, rng, recipe.dpi)?;
        recipe.stamped = stamped(rng, spots, sizes.len());
    }
    let fax = recipe.quality.is_none();
    let wear = Wear {
        grade,
        dpi: f64::from(recipe.dpi),
        blur: recipe.blur,
        noise: recipe.noise,
        shade: recipe.shade,
        fax,
    };
    let k = 72.0 / f64::from(recipe.dpi);
    let mut spots = spots.to_vec();
    let mut pages = Vec::new();
    for (i, size) in sizes.iter().enumerate() {
        let pose = Pose::draw(rng, recipe.skew[i], grade);
        let page = posed(&raster(&file, i + 1, recipe.dpi)?, &pose);
        let (w, h) = (page.ink.w, page.ink.h);
        let on: Vec<Stamp> = if recipe.stamped.contains(&i) {
            let ink = rng.pick(&marks);
            vec![Stamp {
                ink,
                x: rng.below(w.saturating_sub(ink.w)),
                y: h / 8 + rng.below((h * 3 / 4).saturating_sub(ink.h)),
                strength: rng.between(0.45, 0.75),
            }]
        } else {
            Vec::new()
        };
        let mut g = worn(rng, &page, &pose, &wear, &on);
        let mut here: Vec<&mut Spot> = spots.iter_mut().filter(|s| s.page as usize == i + 1).collect();
        for s in &mut here {
            s.bbox = pose.bbox(s.bbox, size.0, size.1);
        }
        for p in pieces(&page.ink, wear.dpi) {
            if likeness(&page.ink, &g, &p) >= if grade == Grade::Office { SOUND } else { LOST } {
                continue;
            }
            let (x, y) = ((p.x0 + p.x1) as f64 / 2.0 * k, (p.y0 + p.y1) as f64 / 2.0 * k);
            let mut told = false;
            for s in here.iter_mut().filter(|s| grade != Grade::Office && labelled(s)) {
                let b = s.bbox;
                // The full stop at the end is no part of a value.
                if s.text.ends_with('.') && x > b[2] - 3.0 && ((p.y1 - p.y0) as f64) * k < 2.4 {
                    continue;
                }
                if x > b[0] - 0.3 && x < b[2] + 0.3 && y > b[1] - 0.3 && y < b[3] + 0.3 {
                    s.lost = true;
                    told = true;
                }
            }
            if !told {
                restore(&page.ink, &mut g, &p, fax);
                recipe.restored += 1;
            }
        }
        let data = match recipe.quality {
            Some(q) => {
                let mut v = Vec::new();
                let side = |n: usize| u16::try_from(n).map_err(|_| "page too large for JPEG".to_owned());
                jpeg_encoder::Encoder::new(&mut v, q)
                    .encode(&g.px, side(w)?, side(h)?, jpeg_encoder::ColorType::Luma)
                    .map_err(|e| e.to_string())?;
                v
            }
            None => deflate(&packed(&g))?,
        };
        pages.push(PageImage {
            w,
            h,
            size: *size,
            data,
            jpeg: !fax,
        });
    }
    recipe.unreadable = spots.iter().filter(|s| s.lost).count();
    Ok(Scan {
        pdf: pdf(&pages),
        spots,
        recipe,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_is_a_pdf_without_text() {
        let page = PageImage {
            w: 8,
            h: 2,
            size: (80.0, 20.0),
            data: deflate(&[0xF0, 0x0F]).unwrap(),
            jpeg: false,
        };
        let text = zs_extract::text_pages(&pdf(&[page])).unwrap();
        assert_eq!(text.pages.len(), 1);
        assert!(text.pages[0].lines.is_empty());
    }
}
