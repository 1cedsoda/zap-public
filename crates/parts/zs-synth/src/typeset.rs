//! Typst as a process: one document to PDF, the place of every fact, and the proof that it is there.

use crate::doc::{Doc, FAMILIES};
use crate::label::Spot;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use zs_extract::{PageText, text_pages};

/// The id of a spot that is a whole drawing.
pub const REGION: &str = "region:";
const TEMPLATE: &str = include_str!("../typst/main.typ");
const TRAIN: &str = include_str!("../typst/train.typ");

pub fn run(cmd: &mut Command) -> Result<Vec<u8>, String> {
    let what = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd.output().map_err(|e| format!("{what}: {e}"))?;
    let err = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return Err(format!("{what} exited with {}: {}", out.status, err.trim()));
    }
    // A missing font only warns, and the set would silently differ on this machine.
    if what == "typst" && err.contains("warning:") {
        return Err(format!("typst warns: {}", err.trim()));
    }
    Ok(out.stdout)
}

pub fn versions() -> Result<String, String> {
    let v = run(Command::new("typst").arg("--version"))?;
    let fonts = String::from_utf8_lossy(&run(Command::new("typst").arg("fonts"))?).into_owned();
    for f in FAMILIES {
        if !fonts.lines().any(|l| l.trim() == f) {
            return Err(format!("the font {f} is not installed"));
        }
    }
    Ok(String::from_utf8_lossy(&v).trim().to_owned())
}

pub struct Typeset {
    pub pdf: Vec<u8>,
    pub spots: Vec<Spot>,
    pub marks: Vec<(String, u32)>,
    pub pages: usize,
    /// Facts whose text the PDF's own words confirm; the others stand in pictures and were confirmed in the
    /// text version of the same layout.
    pub proved: usize,
}

struct Figure {
    id: String,
    page: u32,
    bbox: [f64; 4],
}

type Corner = (String, String, u32, f64, f64, String);

fn entry(doc: &Doc) -> &'static str {
    if doc.train { "train.typ" } else { "main.typ" }
}

fn compile(dir: &Path, doc: &Doc) -> Result<Vec<u8>, String> {
    let text = serde_json::to_vec(doc).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("doc.json"), text).map_err(|e| e.to_string())?;
    let pdf = dir.join("out.pdf");
    run(Command::new("typst")
        .args(["compile", "--creation-timestamp", "0", "--jobs", "1"])
        .arg("--root")
        .arg(dir)
        .arg(dir.join(entry(doc)))
        .arg(&pdf))?;
    std::fs::read(&pdf).map_err(|e| e.to_string())
}

fn corners(dir: &Path, entry: &str) -> Result<Vec<Corner>, String> {
    let out = run(Command::new("typst")
        .args(["eval", "query(<f>).map(it => it.value)", "--in"])
        .arg(dir.join(entry))
        .arg("--root")
        .arg(dir))?;
    serde_json::from_slice(&out).map_err(|e| format!("typst eval: {e}"))
}

/// Facts, figures, and the pages that sections name by id.
type Boxes = (Vec<Spot>, Vec<Figure>, Vec<(String, u32)>);

/// Pairs of corners to boxes. Marks have one corner.
fn boxes(all: Vec<Corner>) -> Result<Boxes, String> {
    let (mut spots, mut figures, mut marks) = (Vec::new(), Vec::new(), Vec::new());
    let mut open: Vec<Corner> = Vec::new();
    for c in all {
        if let Some(m) = c.0.strip_prefix("page:") {
            marks.extend(m.split('|').map(|m| (m.to_owned(), c.2)));
            continue;
        }
        if c.1 == "a" {
            open.push(c);
            continue;
        }
        let i = open
            .iter()
            .rposition(|a| a.0 == c.0 && a.2 == c.2)
            .ok_or_else(|| format!("{} ends on a page where it did not begin", c.0))?;
        let a = open.remove(i);
        let bbox = [a.3.min(c.3), a.4.min(c.4), a.3.max(c.3), a.4.max(c.4)];
        match a.0.strip_prefix("fig:") {
            Some(id) => figures.push(Figure {
                id: id.to_owned(),
                page: a.2,
                bbox,
            }),
            None => spots.push(Spot {
                id: a.0,
                page: a.2,
                bbox,
                text: a.5,
                lost: false,
            }),
        }
    }
    if let Some(c) = open.first() {
        return Err(format!("{} has no end", c.0));
    }
    Ok((spots, figures, marks))
}

/// Without spaces, and with full-width forms as the page text reader gives them.
fn squeeze(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c as u32 {
            u @ 0xFF01..=0xFF5E => char::from_u32(u - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// The PDF's own words in the box spell the fact and nothing else. Words of a watermark run across the page and
/// are far higher than a line; they are not part of any fact.
pub fn proves(text: &PageText, s: &Spot) -> Result<(), String> {
    let page = text.pages.get(s.page as usize - 1).ok_or("no such page")?;
    let (w, h) = (f64::from(page.width), f64::from(page.height));
    if s.bbox[0] < 8.0 || s.bbox[1] < 8.0 || s.bbox[2] > w - 8.0 || s.bbox[3] > h - 8.0 {
        return Err(format!("{} runs off page {}: {:?}", s.id, s.page, s.bbox));
    }
    let mut found = String::new();
    let height = s.bbox[3] - s.bbox[1];
    let wide = s.bbox[2] - s.bbox[0];
    for w in page.lines.iter().flat_map(|l| &l.words) {
        let b = w.bbox.map(f64::from);
        if b[3] - b[1] > 40.0 && b[3] - b[1] > height * 1.5 && b[2] - b[0] > wide.min(20.0) {
            continue;
        }
        let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        if cx > s.bbox[0] - 0.5 && cx < s.bbox[2] + 0.5 && cy > s.bbox[1] - 0.5 && cy < s.bbox[3] + 0.5 {
            found.push_str(&w.text);
        }
    }
    // A drawing as a whole states something that no word of it spells.
    if s.id.starts_with(REGION) {
        return Ok(());
    }
    let (found, want) = (squeeze(&found), squeeze(&s.text));
    let sorted = |s: &str| {
        let mut v: Vec<char> = s.chars().collect();
        v.sort_unstable();
        v
    };
    // Words of wrapped, turned or lowered text may come in another order.
    if found == want || sorted(&found) == sorted(&want) {
        return Ok(());
    }
    Err(format!(
        "{} on page {} at {:?}: the PDF has {found:?}, the label {want:?}",
        s.id, s.page, s.bbox
    ))
}

/// Set the document. Figures marked as pictures are set as text first: that gives their facts and the proof; then
/// the same page is set again with the rendered figure in place.
pub fn typeset(dir: &Path, doc: &mut Doc) -> Result<Typeset, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("main.typ"), TEMPLATE).map_err(|e| e.to_string())?;

    std::fs::write(dir.join("train.typ"), TRAIN).map_err(|e| e.to_string())?;
    let watermark = std::mem::take(&mut doc.watermark);
    let pdf = compile(dir, doc)?;
    let (spots, figures, marks) = boxes(corners(dir, entry(doc))?)?;
    let text = text_pages(&pdf)?;
    let bad: Vec<String> = spots.iter().filter_map(|s| proves(&text, s).err()).collect();
    if !bad.is_empty() {
        return Err(format!(
            "{} of {} facts not proved: {}",
            bad.len(),
            spots.len(),
            bad[..bad.len().min(3)].join("; ")
        ));
    }
    let mut out = Typeset {
        proved: spots.len(),
        pages: text.pages.len(),
        pdf,
        spots,
        marks,
    };
    if figures.is_empty() && watermark.is_empty() {
        return Ok(out);
    }
    doc.watermark = watermark;
    let mut pictures = BTreeMap::new();
    for f in &figures {
        let name = format!("{}.png", f.id);
        crop(dir, f, &name)?;
        pictures.insert(f.id.clone(), name);
    }
    doc.images = pictures;
    out.pdf = compile(dir, doc)?;
    let text = text_pages(&out.pdf)?;
    if text.pages.len() != out.pages {
        return Err("the pictures moved the pages".into());
    }
    let inside = |s: &Spot| {
        figures.iter().any(|f| {
            let (x, y) = ((s.bbox[0] + s.bbox[2]) / 2.0, (s.bbox[1] + s.bbox[3]) / 2.0);
            f.page == s.page && x > f.bbox[0] && x < f.bbox[2] && y > f.bbox[1] && y < f.bbox[3]
        })
    };
    out.proved = 0;
    for s in out.spots.iter().filter(|s| !inside(s)) {
        // A watermark's letters share the text layer with the facts below them, as in real sheets.
        match proves(&text, s) {
            Ok(()) => out.proved += 1,
            Err(_) if !doc.watermark.is_empty() => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

const PICTURE_DPI: f64 = 220.0;

fn crop(dir: &Path, f: &Figure, name: &str) -> Result<(), String> {
    let px = |v: f64| (v * PICTURE_DPI / 72.0).round() as i64;
    let [x0, y0, x1, y1] = f.bbox;
    let page = f.page.to_string();
    let pgm = run(Command::new("pdftoppm")
        .args([
            "-gray",
            "-r",
            &PICTURE_DPI.to_string(),
            "-f",
            &page,
            "-l",
            &page,
            "-singlefile",
        ])
        .args(["-x", &px(x0).to_string(), "-y", &px(y0).to_string()])
        .args(["-W", &px(x1 - x0).to_string(), "-H", &px(y1 - y0).to_string()])
        .arg(dir.join("out.pdf")))?;
    let img = crate::scan::Gray::from_pgm(&pgm)?;
    let file = std::fs::File::create(dir.join(name)).map_err(|e| e.to_string())?;
    let mut e = png::Encoder::new(std::io::BufWriter::new(file), img.w as u32, img.h as u32);
    e.set_color(png::ColorType::Grayscale);
    e.set_depth(png::BitDepth::Eight);
    let mut w = e.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&img.px).map_err(|e| e.to_string())
}
