//! Words of pinout drawings that carry no text: drawings embedded as images, or labels drawn as
//! outlines. Candidate pages are rendered at 300 and 600 dpi (poppler's `pdftocairo`) and read by
//! `tesseract … tsv` for words with boxes, both run as processes. Without the tools the document simply
//! has no OCR pages. Tesseract's output is kept on disk by PDF hash and page, so a document is read
//! once (`ZS_OCR_CACHE`, default `~/.cache/zapsourcing/ocr`).

use crate::{Cost, Extraction, Extractor, Hint, Line, Open, Page, PageText, Word};
use regex::Regex;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Bump when the rendering, the tesseract call or the word clean-up changes.
pub const OCR_VERSION: u32 = 3;
/// Each candidate page is read at both: small labels need 600 dpi, while 300 dpi reads some bold
/// drawing labels that 600 dpi breaks apart. One pass per resolution, in this order.
const DPIS: [u32; 2] = [300, 600];
/// Names the rendering and tesseract call in the cache key; the clean-up is applied on every read.
const TESS_ARGS_V: &str = "psm11";
/// Cut-out drawings are read at up to 1200 dpi, the longer side at most this many pixels.
const CROP_DPI: u32 = 1200;
const CROP_MAX_PX: u32 = 5000;
/// Characters OCR reads from the strokes and boxes around drawing labels.
const FRAME: &str = "|[]{}!_‘’'\"";
/// Pages read per document: the pinout is on the first pages that talk about pins.
const MAX_PAGES: usize = 3;

/// Whether `pdftocairo` and `tesseract` can be run.
pub fn available() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        ["pdftocairo", "tesseract"].iter().all(|t| {
            std::process::Command::new(crate::pdf::tool(t))
                .arg("-v")
                .output()
                .is_ok()
        })
    })
}

/// Pages that likely hold a pinout: a pin keyword or a package name in their text, keyword pages first.
pub(crate) fn candidates(doc: &PageText) -> Vec<u32> {
    const KEYWORDS: &[&str] = &[
        "pin configuration",
        "pin assignment",
        "pin connection",
        "pin diagram",
        "pin description",
        "pin definition",
        "pinout",
        "pinning",
        "top view",
        "pin functions",
        "引脚",
        "管脚",
    ];
    let text = |p: &Page| {
        p.lines
            .iter()
            .map(|l| l.text.to_lowercase())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut keyword: Vec<u32> = Vec::new();
    let mut package: Vec<u32> = Vec::new();
    for p in &doc.pages {
        let t = text(p);
        if KEYWORDS.iter().any(|k| t.contains(k)) {
            keyword.push(p.number);
        } else if p.number <= 3
            && p.lines
                .iter()
                .any(|l| !crate::package::package_keys(&l.text).is_empty())
        {
            package.push(p.number);
        }
    }
    keyword.extend(package);
    keyword.truncate(MAX_PAGES);
    keyword
}

fn cache_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("ZS_OCR_CACHE") {
        return Some(PathBuf::from(d));
    }
    let base = std::env::var("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .ok()?;
    Some(base.join("zapsourcing").join("ocr"))
}

/// OCR words of the candidate pages; pages that fail to render or read are left out.
pub(crate) fn pages(pdf: &[u8], doc: &PageText) -> Vec<Page> {
    if !available() {
        return Vec::new();
    }
    let hash = zs_model::Hash::of(pdf);
    let pages = candidates(doc);
    let size = |n: u32| {
        doc.pages
            .iter()
            .find(|p| p.number == n)
            .map(|p| (p.width, p.height))
    };
    let mut out = Vec::new();
    for dpi in DPIS {
        for &n in &pages {
            let Some((w, h)) = size(n) else { continue };
            let key = format!("{}-{n}-{dpi}-{TESS_ARGS_V}", hash.hex());
            if let Some(tsv) = cached(&key, || read_tsv(pdf, n, dpi)) {
                out.push(parse_tsv(&tsv, n, w, h, dpi));
            }
        }
    }
    // Last passes: the drawings of the page cut out and read large, for labels too small for a page;
    // then the same with the box strokes taken out, which glue to boxed pin numbers (`[1`, `7}`).
    for nolines in [false, true] {
        out.extend(crop_pass(pdf, doc, &pages, &hash, nolines));
    }
    out
}

fn crop_pass(pdf: &[u8], doc: &PageText, pages: &[u32], hash: &zs_model::Hash, nolines: bool) -> Vec<Page> {
    let size = |n: u32| {
        doc.pages
            .iter()
            .find(|p| p.number == n)
            .map(|p| (p.width, p.height))
    };
    let mut out = Vec::new();
    for &n in pages {
        let (Some((w, h)), Some(page)) = (size(n), doc.pages.iter().find(|p| p.number == n)) else {
            continue;
        };
        let mut lines = Vec::new();
        for r in drawing_regions(pdf, page) {
            let side = (r[2] - r[0]).max(r[3] - r[1]);
            let dpi = ((CROP_MAX_PX as f32 * 72.0 / side) as u32).min(CROP_DPI);
            let px = |v: f32| (v * dpi as f32 / 72.0).round() as u32;
            let (x, y, cw, ch) = (px(r[0]), px(r[1]), px(r[2] - r[0]), px(r[3] - r[1]));
            let variant = if nolines {
                format!("nolines{NOLINES_V}")
            } else {
                "psm6".to_owned()
            };
            let base = format!("{}-{n}-crop{x}_{y}_{cw}_{ch}-{dpi}", hash.hex());
            let plain = || cached(&format!("{base}-psm6"), || read_crop(pdf, n, dpi, [x, y, cw, ch]));
            let tsv = if nolines {
                // Without strokes the sparse and the block mode each read other boxed digits; the
                // plain read keeps labels the stroke removal thinned. The best-read word wins.
                let clean = |psm: &str| {
                    cached(&format!("{base}-{variant}-psm{psm}"), || {
                        read_crop_nolines(pdf, n, dpi, [x, y, cw, ch], psm)
                    })
                };
                let all: Vec<String> = [plain(), clean("11"), clean("6")].into_iter().flatten().collect();
                (!all.is_empty()).then(|| merge_tsv(&all))
            } else {
                plain()
            };
            let Some(tsv) = tsv else {
                continue;
            };
            let mut part = parse_tsv(&tsv, n, w, h, dpi);
            for l in &mut part.lines {
                shift(&mut l.bbox, r[0], r[1]);
                for wd in &mut l.words {
                    shift(&mut wd.bbox, r[0], r[1]);
                }
            }
            lines.extend(part.lines);
        }
        if !lines.is_empty() {
            let mut page = Page {
                number: n,
                width: w,
                height: h,
                lines,
            };
            snap_numbers(&mut page);
            out.push(page);
        }
    }
    out
}

fn shift(b: &mut [f32; 4], dx: f32, dy: f32) {
    b[0] += dx;
    b[2] += dx;
    b[1] += dy;
    b[3] += dy;
}

/// The raw TSV for `key`, from the cache or made and kept; the clean-up runs on every read.
fn cached(key: &str, make: impl FnOnce() -> Result<String, String>) -> Option<String> {
    let file = cache_dir().map(|d| d.join(format!("{key}.tsv")));
    if let Some(t) = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()) {
        return Some(t);
    }
    let t = make().ok()?;
    if let Some(f) = &file {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, &t);
    }
    Some(t)
}

/// Boxes (PDF points) of the drawings on a page: ink that is not vector text, found on a coarse
/// greyscale rendering, grouped where strokes come within a few points, kept when drawing-sized and
/// nearly free of vector words (labels that are text are read without OCR). Largest first.
fn drawing_regions(pdf: &[u8], page: &Page) -> Vec<[f32; 4]> {
    const DPI: f32 = 36.0;
    let Ok(pgm) = crate::pdf::run(
        "pdftoppm",
        &[
            "-gray",
            "-r",
            "36",
            "-f",
            &page.number.to_string(),
            "-l",
            &page.number.to_string(),
            "-singlefile",
            "-",
        ],
        pdf,
    ) else {
        return Vec::new();
    };
    let Some((w, h, px)) = parse_pgm(&pgm) else {
        return Vec::new();
    };
    let s = DPI / 72.0;
    let mut ink: Vec<bool> = px.iter().map(|&v| v < 160).collect();
    let words: Vec<&Word> = page.lines.iter().flat_map(|l| l.words.iter()).collect();
    for wd in &words {
        let (x0, y0) = ((wd.bbox[0] * s) as usize, (wd.bbox[1] * s) as usize);
        let (x1, y1) = (
            ((wd.bbox[2] * s) as usize + 1).min(w),
            ((wd.bbox[3] * s) as usize + 1).min(h),
        );
        for y in y0.min(h)..y1 {
            for x in x0.min(w)..x1 {
                ink[y * w + x] = false;
            }
        }
    }
    // Components of ink, joined over gaps of up to 3 px (6 pt).
    let mut seen = vec![false; w * h];
    let mut comps: Vec<[f32; 4]> = Vec::new();
    for start in 0..w * h {
        if !ink[start] || seen[start] {
            continue;
        }
        let mut stack = vec![start];
        seen[start] = true;
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        let mut count = 0usize;
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            count += 1;
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            let r = 3usize;
            for ny in y.saturating_sub(r)..(y + r + 1).min(h) {
                for nx in x.saturating_sub(r)..(x + r + 1).min(w) {
                    let j = ny * w + nx;
                    if ink[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        let b = [
            x0 as f32 / s,
            y0 as f32 / s,
            (x1 + 1) as f32 / s,
            (y1 + 1) as f32 / s,
        ];
        if count >= 4 {
            comps.push(b);
        }
    }
    // A drawing's labels are separate specks beside its outline: pieces within 15 pt are one drawing.
    comps.truncate(3000);
    let near = |a: &[f32; 4], b: &[f32; 4]| {
        a[0] - 15.0 <= b[2] && b[0] - 15.0 <= a[2] && a[1] - 15.0 <= b[3] && b[1] - 15.0 <= a[3]
    };
    loop {
        let mut merged = false;
        let mut i = 0;
        while i < comps.len() {
            let mut j = i + 1;
            while j < comps.len() {
                if near(&comps[i], &comps[j]) {
                    let b = comps.swap_remove(j);
                    let a = &mut comps[i];
                    *a = [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])];
                    merged = true;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
        if !merged {
            break;
        }
    }
    let mut out: Vec<[f32; 4]> = comps
        .into_iter()
        .filter(|b| {
            let (bw, bh) = (b[2] - b[0], b[3] - b[1]);
            let inside = words
                .iter()
                .filter(|wd| {
                    wd.bbox[0] >= b[0] && wd.bbox[2] <= b[2] && wd.bbox[1] >= b[1] && wd.bbox[3] <= b[3]
                })
                .count();
            (30.0..=420.0).contains(&bw) && (30.0..=420.0).contains(&bh) && inside <= 4
        })
        .collect();
    out.sort_by(|a, b| ((b[2] - b[0]) * (b[3] - b[1])).total_cmp(&((a[2] - a[0]) * (a[3] - a[1]))));
    out.truncate(4);
    // Some room around the strokes for the labels beside them.
    for b in &mut out {
        b[0] = (b[0] - 15.0).max(0.0);
        b[1] = (b[1] - 15.0).max(0.0);
        b[2] = (b[2] + 15.0).min(page.width);
        b[3] = (b[3] + 15.0).min(page.height);
    }
    out
}

/// Width, height and grey values of a binary PGM (`P5`, 8 bit).
fn parse_pgm(b: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut fields = Vec::new();
    let mut i = 0;
    while fields.len() < 4 && i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        fields.push(String::from_utf8_lossy(&b[start..i]).into_owned());
    }
    if fields.first().map(String::as_str) != Some("P5") {
        return None;
    }
    let w: usize = fields.get(1)?.parse().ok()?;
    let h: usize = fields.get(2)?.parse().ok()?;
    let data = b.get(i + 1..i + 1 + w * h)?.to_vec();
    Some((w, h, data))
}

/// A few dark pixels in a box; a stray one is noise of a scan.
pub(crate) fn has_ink(pdf: &[u8], page: u32, b: [f32; 4]) -> Result<bool, String> {
    const DPI: f32 = 100.0;
    let px = |points: f32| ((points.max(0.0) * DPI / 72.0) as u32).to_string();
    let page = page.to_string();
    let (x, y, w, h) = (px(b[0]), px(b[1]), px(b[2] - b[0]), px(b[3] - b[1]));
    let pgm = crate::pdf::run(
        "pdftoppm",
        &[
            "-gray",
            "-r",
            "100",
            "-f",
            &page,
            "-l",
            &page,
            "-x",
            &x,
            "-y",
            &y,
            "-W",
            &w,
            "-H",
            &h,
            "-singlefile",
            "-",
        ],
        pdf,
    )?;
    let (_, _, data) = parse_pgm(&pgm).ok_or("pdftoppm gave no PGM")?;
    Ok(data.iter().filter(|v| **v < 160).count() >= 5)
}

fn read_crop(pdf: &[u8], n: u32, dpi: u32, [x, y, w, h]: [u32; 4]) -> Result<String, String> {
    let (p, r) = (n.to_string(), dpi.to_string());
    let (xs, ys, ws, hs) = (x.to_string(), y.to_string(), w.to_string(), h.to_string());
    let png = crate::pdf::run(
        "pdftocairo",
        &[
            "-png",
            "-r",
            &r,
            "-f",
            &p,
            "-l",
            &p,
            "-x",
            &xs,
            "-y",
            &ys,
            "-W",
            &ws,
            "-H",
            &hs,
            "-singlefile",
            "-",
            "-",
        ],
        pdf,
    )?;
    // A cut-out drawing is one block of labels; the sparse modes miss its small glyphs.
    let tsv = crate::pdf::run("tesseract", &["stdin", "stdout", "--psm", "6", "tsv"], &png)?;
    Ok(String::from_utf8_lossy(&tsv).into_owned())
}

/// Bump when the stroke removal changes.
const NOLINES_V: u32 = 2;

/// The cut-out as greyscale with the strokes of boxes and leader lines removed, so boxed digits stand
/// alone for OCR: a dark run longer than 6 pt (taller than a pin digit) in a row or a column whose
/// line is at most 1 pt thick. Glyph stems are thicker and stay.
fn read_crop_nolines(
    pdf: &[u8],
    n: u32,
    dpi: u32,
    [x, y, w, h]: [u32; 4],
    psm: &str,
) -> Result<String, String> {
    let (p, r) = (n.to_string(), dpi.to_string());
    let (xs, ys, ws, hs) = (x.to_string(), y.to_string(), w.to_string(), h.to_string());
    let pgm = crate::pdf::run(
        "pdftoppm",
        &[
            "-gray",
            "-r",
            &r,
            "-f",
            &p,
            "-l",
            &p,
            "-x",
            &xs,
            "-y",
            &ys,
            "-W",
            &ws,
            "-H",
            &hs,
            "-singlefile",
            "-",
        ],
        pdf,
    )?;
    let (pw, ph, mut px) = parse_pgm(&pgm).ok_or("pdftoppm gave no PGM")?;
    let pt = dpi as f32 / 72.0;
    remove_strokes(&mut px, pw, ph, (6.0 * pt) as usize, (0.9 * pt) as usize);
    let mut img = format!("P5\n{pw} {ph}\n255\n").into_bytes();
    img.extend_from_slice(&px);
    let tsv = crate::pdf::run("tesseract", &["stdin", "stdout", "--psm", psm, "tsv"], &img)?;
    Ok(String::from_utf8_lossy(&tsv).into_owned())
}

/// Word rows of several TSVs of one image as one: overlapping words keep the most confident read.
fn merge_tsv(tsvs: &[String]) -> String {
    let mut rows: Vec<(f32, [f32; 4], String)> = Vec::new();
    for (i, t) in tsvs.iter().enumerate() {
        for row in t.lines().skip(1) {
            let mut f: Vec<String> = row.split('\t').map(str::to_owned).collect();
            if f.len() < 12 || f[11].trim().is_empty() {
                continue;
            }
            let num = |s: &str| s.trim().parse::<f32>().unwrap_or(-1.0);
            let b = [
                num(&f[6]),
                num(&f[7]),
                num(&f[6]) + num(&f[8]),
                num(&f[7]) + num(&f[9]),
            ];
            // Lines of different reads stay apart.
            f[2] = (num(&f[2]) as u32 + 1000 * i as u32).to_string();
            rows.push((num(&f[10]), b, f.join("\t")));
        }
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let area = |b: &[f32; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let mut kept: Vec<(f32, [f32; 4], String)> = Vec::new();
    for r in rows {
        let clash = kept.iter().any(|k| {
            let i = [
                r.1[0].max(k.1[0]),
                r.1[1].max(k.1[1]),
                r.1[2].min(k.1[2]),
                r.1[3].min(k.1[3]),
            ];
            area(&i) > 0.4 * area(&r.1).min(area(&k.1))
        });
        if !clash {
            kept.push(r);
        }
    }
    // In reading order, so words of a line stay together.
    kept.sort_by(|a, b| {
        a.2.split('\t')
            .nth(2)
            .cmp(&b.2.split('\t').nth(2))
            .then(a.1[0].total_cmp(&b.1[0]))
    });
    let mut out = String::from(
        "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n",
    );
    for (_, _, r) in kept {
        out.push_str(&r);
        out.push('\n');
    }
    out
}

/// Whitens every horizontal or vertical run of dark pixels longer than `long`.
/// Whitens every horizontal or vertical run of dark pixels longer than `long` whose stroke is at most
/// `thin` thick across its middle.
pub(crate) fn remove_strokes(px: &mut [u8], w: usize, h: usize, long: usize, thin: usize) {
    let dark = |v: u8| v < 128;
    let d: Vec<bool> = px.iter().map(|&v| dark(v)).collect();
    let across = |x: usize, y: usize, vertical: bool| {
        // Thickness of the stroke through (x, y), measured across the run's direction.
        let mut n = 1;
        if vertical {
            let mut l = x;
            while l > 0 && d[y * w + l - 1] {
                l -= 1;
                n += 1;
            }
            let mut r = x;
            while r + 1 < w && d[y * w + r + 1] {
                r += 1;
                n += 1;
            }
        } else {
            let mut t = y;
            while t > 0 && d[(t - 1) * w + x] {
                t -= 1;
                n += 1;
            }
            let mut b = y;
            while b + 1 < h && d[(b + 1) * w + x] {
                b += 1;
                n += 1;
            }
        }
        n
    };
    let mut kill = vec![false; w * h];
    for y in 0..h {
        let mut x = 0;
        while x < w {
            if !d[y * w + x] {
                x += 1;
                continue;
            }
            let start = x;
            while x < w && d[y * w + x] {
                x += 1;
            }
            if x - start > long && across((start + x) / 2, y, false) <= thin {
                kill[y * w + start..y * w + x].iter_mut().for_each(|k| *k = true);
            }
        }
    }
    for x in 0..w {
        let mut y = 0;
        while y < h {
            if !d[y * w + x] {
                y += 1;
                continue;
            }
            let start = y;
            while y < h && d[y * w + x] {
                y += 1;
            }
            if y - start > long && across(x, (start + y) / 2, true) <= thin {
                for yy in start..y {
                    kill[yy * w + x] = true;
                }
            }
        }
    }
    for (p, k) in px.iter_mut().zip(kill) {
        if k {
            *p = 255;
        }
    }
}

/// The OCR pages split into their passes (one per resolution): a pass ends where page numbers restart.
pub(crate) fn passes(doc: &PageText) -> Vec<PageText> {
    let mut out: Vec<PageText> = Vec::new();
    for p in &doc.ocr {
        match out.last_mut() {
            Some(t) if t.pages.last().is_some_and(|l| l.number < p.number) => t.pages.push(p.clone()),
            _ => out.push(PageText {
                pages: vec![p.clone()],
                ocr: Vec::new(),
            }),
        }
    }
    out
}

fn read_tsv(pdf: &[u8], n: u32, dpi: u32) -> Result<String, String> {
    let png = crate::pdf::render_page(pdf, n, dpi)?;
    // Sparse text: drawing labels stand alone, not in paragraphs.
    let tsv = crate::pdf::run("tesseract", &["stdin", "stdout", "--psm", "11", "tsv"], &png)?;
    Ok(String::from_utf8_lossy(&tsv).into_owned())
}

/// Tesseract's TSV (`level page block par line word left top width height conf text`) as a page in
/// PDF points, one line per tesseract line, words cleaned of the frame strokes OCR reads as `|` or
/// brackets.
pub(crate) fn parse_tsv(tsv: &str, number: u32, width: f32, height: f32, dpi: u32) -> Page {
    let scale = 72.0 / dpi as f32;
    let mut lines: Vec<((u32, u32, u32), Line)> = Vec::new();
    for row in tsv.lines().skip(1) {
        let f: Vec<&str> = row.split('\t').collect();
        if f.len() < 12 {
            continue;
        }
        let num = |i: usize| f[i].trim().parse::<f32>().unwrap_or(-1.0);
        let Some(text) = clean_word(f[11]) else {
            continue;
        };
        if num(10) < 30.0 {
            continue;
        }
        let key = (num(2) as u32, num(3) as u32, num(4) as u32);
        let (mut l, t, mut w, h) = (num(6), num(7), num(8), num(9));
        // The box covers the stripped strokes too (`|CE`): cut it back by their share of the width.
        let raw: Vec<char> = f[11].trim().chars().collect();
        let frame = |c: &char| FRAME.contains(*c);
        let lead = raw.iter().take_while(|c| frame(c)).count();
        let trail = raw.iter().rev().take_while(|c| frame(c)).count();
        if !raw.is_empty() && lead + trail < raw.len() {
            let per = w / raw.len() as f32;
            l += lead as f32 * per;
            w -= (lead + trail) as f32 * per;
        }
        let word = Word {
            text,
            bbox: [l * scale, t * scale, (l + w) * scale, (t + h) * scale],
        };
        match lines.last_mut() {
            Some((k, line)) if *k == key => {
                line.text.push(' ');
                line.text.push_str(&word.text);
                let b = &mut line.bbox;
                *b = [
                    b[0].min(word.bbox[0]),
                    b[1].min(word.bbox[1]),
                    b[2].max(word.bbox[2]),
                    b[3].max(word.bbox[3]),
                ];
                line.words.push(word);
            }
            _ => lines.push((
                key,
                Line {
                    text: word.text.clone(),
                    bbox: word.bbox,
                    words: vec![word],
                },
            )),
        }
    }
    let mut page = Page {
        number,
        width,
        height,
        lines: lines.into_iter().map(|(_, l)| l).collect(),
    };
    snap_numbers(&mut page);
    page
}

/// Pin numbers in boxes sit a little higher or lower than their label, and OCR boxes the digit only:
/// each number moves to the height of the nearest label beside it, so rows pair them as in vector text.
fn snap_numbers(page: &mut Page) {
    let is_num = |w: &Word| w.text.len() <= 3 && w.text.bytes().all(|b| b.is_ascii_digit());
    let yc = |b: &[f32; 4]| (b[1] + b[3]) / 2.0;
    let labels: Vec<[f32; 4]> = page
        .lines
        .iter()
        .flat_map(|l| l.words.iter())
        .filter(|w| !is_num(w) && w.text.chars().any(char::is_alphabetic))
        .map(|w| w.bbox)
        .collect();
    for line in &mut page.lines {
        for w in &mut line.words {
            if !is_num(w) {
                continue;
            }
            let h = (w.bbox[3] - w.bbox[1]).max(4.0);
            let gap = |b: &[f32; 4]| (b[0] - w.bbox[2]).max(w.bbox[0] - b[2]);
            let best = labels
                .iter()
                .filter(|b| gap(b) <= 30.0 && (yc(b) - yc(&w.bbox)).abs() <= 0.8 * h)
                .min_by(|a, b| gap(a).abs().total_cmp(&gap(b).abs()));
            if let Some(b) = best {
                let dy = yc(b) - yc(&w.bbox);
                w.bbox[1] += dy;
                w.bbox[3] += dy;
            }
        }
    }
}

/// A word without the frame strokes around it (`|CE`, `[1]`, `5]`) and with the usual misreadings of
/// subscripted supply names (`Voc`, `Vpp` for `VCC`, `VDD`) spelled out; none for noise.
fn clean_word(raw: &str) -> Option<String> {
    static SUPPLY: OnceLock<Regex> = OnceLock::new();
    let supply = SUPPLY.get_or_init(|| {
        Regex::new(r"^(?i)V(cc|oc|ec|co|dd|pp|op|oo|ee|ss|bat|in|out)_?$").expect("valid regex")
    });
    let t = raw
        .trim()
        .trim_matches(|c: char| FRAME.contains(c) || c == '.')
        .trim_end_matches(['.', ','])
        .to_owned();
    if t.is_empty() || !t.chars().any(char::is_alphanumeric) {
        return None;
    }
    if let Some(c) = supply.captures(&t) {
        let sub = match c[1].to_lowercase().as_str() {
            "cc" | "oc" | "ec" | "co" => "CC".to_owned(),
            "dd" | "pp" | "op" | "oo" => "DD".to_owned(),
            s => s.to_uppercase(),
        };
        return Some(format!("V{sub}"));
    }
    Some(t)
}

/// Pins from the OCR pages: the drawing logic of the vector text, on the words tesseract read.
pub struct OcrPinout;

impl Extractor for OcrPinout {
    fn name(&self) -> &str {
        "ocr_pinout"
    }
    fn version(&self) -> u32 {
        // The drawings are read by `drawing.rs`, which changes more often than the recognised words: those
        // stay valid (`PAGES_VERSION`).
        OCR_VERSION + 2
    }
    fn cost(&self) -> Cost {
        Cost::Slow
    }
    fn fills(&self, open: &Open) -> bool {
        open.pins
    }
    fn reads_ocr(&self) -> bool {
        true
    }
    fn extract(&self, doc: &PageText, hint: &Hint) -> Result<Extraction, String> {
        if doc.ocr.is_empty() {
            return Ok(Extraction::default());
        }
        let hint = crate::package::trusted(doc, hint);
        let pins = crate::pins::drawn_pins(doc, &hint);
        Ok(crate::confidence::with_pins(pins, |rows| {
            crate::pins::facts(doc, &hint, rows, true)
        }))
    }
}
