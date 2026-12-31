//! The poppler tools, run over pipes, and the parser of `pdftotext -bbox-layout` XHTML.

use crate::{Line, Page, PageText, Word, layout};
use regex::Regex;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

pub(crate) fn tool(name: &str) -> String {
    let p = format!("/usr/bin/{name}");
    if std::path::Path::new(&p).exists() {
        p
    } else {
        name.to_owned()
    }
}

pub(crate) fn run(name: &str, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let bin = tool(name);
    let mut child = Command::new(&bin)
        .args(args)
        // Tesseract's own threads only contend when several documents are read at once.
        .env("OMP_THREAD_LIMIT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{bin}: {e}"))?;
    let mut stdin = child.stdin.take().ok_or_else(|| format!("{bin}: no stdin"))?;
    let data = input.to_vec();
    // Written from a thread: the tool can fill its stdout pipe before it has read all of stdin.
    let writer = std::thread::spawn(move || stdin.write_all(&data));
    let out = child.wait_with_output().map_err(|e| format!("{bin}: {e}"))?;
    let _ = writer.join();
    if !out.status.success() {
        return Err(format!(
            "{bin} exited with {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

pub(crate) fn pages(pdf: &[u8]) -> Result<PageText, String> {
    let out = run("pdftotext", &["-bbox-layout", "-enc", "UTF-8", "-", "-"], pdf)?;
    parse_bbox(&String::from_utf8_lossy(&out))
}

pub(crate) fn render_page(pdf: &[u8], page: u32, dpi: u32) -> Result<Vec<u8>, String> {
    if page == 0 {
        return Err("pages are 1-based".into());
    }
    let (p, r) = (page.to_string(), dpi.max(1).to_string());
    // pdftoppm treats the output root `-` as a file name for PNG (poppler 26.07); pdftocairo writes
    // a single page to stdout.
    let png = run(
        "pdftocairo",
        &["-png", "-r", &r, "-f", &p, "-l", &p, "-singlefile", "-", "-"],
        pdf,
    )?;
    if png.is_empty() {
        return Err(format!("page {page} was not rendered"));
    }
    Ok(png)
}

pub(crate) fn render_region(pdf: &[u8], page: u32, b: [f32; 4], dpi: u32) -> Result<Vec<u8>, String> {
    if page == 0 || !(b[0] < b[2] && b[1] < b[3]) {
        return Err(format!("no region: page {page}, box {b:?}"));
    }
    let px = |points: f32| ((points * dpi.max(1) as f32 / 72.0).round() as i64).to_string();
    let (p, r) = (page.to_string(), dpi.max(1).to_string());
    let (x, y, w, h) = (px(b[0]), px(b[1]), px(b[2] - b[0]), px(b[3] - b[1]));
    let png = run(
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
            &x,
            "-y",
            &y,
            "-W",
            &w,
            "-H",
            &h,
            "-singlefile",
            "-",
            "-",
        ],
        pdf,
    )?;
    if png.is_empty() {
        return Err(format!("page {page} was not rendered"));
    }
    Ok(png)
}

fn num(s: &str) -> Result<f32, String> {
    s.trim()
        .parse::<f32>()
        .map_err(|e| format!("bad coordinate {s:?}: {e}"))
}

/// Word text without control characters and with the Symbol font's private-use code points
/// (`U+F0B0` for `°`) as the characters they draw.
fn clean(s: &str) -> String {
    s.chars()
        .filter_map(|c| {
            let u = c as u32;
            if (0xF020..=0xF0FF).contains(&u) {
                return Some(match u - 0xF000 {
                    0x20 => ' ',
                    0x2D => '−',
                    0x57 => 'Ω',
                    0x6D => 'μ',
                    0x71 => 'θ',
                    0xA3 => '≤',
                    0xB0 => '°',
                    0xB1 => '±',
                    0xB3 => '≥',
                    0xB4 => '×',
                    0xBE => '—',
                    x => char::from_u32(x).unwrap_or(c),
                });
            }
            // Full-width forms (`－40～＋150`) as ASCII.
            if (0xFF01..=0xFF5E).contains(&u) {
                return char::from_u32(u - 0xFEE0);
            }
            (!c.is_control()).then_some(c)
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if let Some(j) = tail.find(';')
            && j <= 10
        {
            let ent = &tail[1..j];
            let ch = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => ent
                    .strip_prefix("#x")
                    .or_else(|| ent.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()))
                    .and_then(char::from_u32),
            };
            if let Some(ch) = ch {
                out.push(ch);
                rest = &tail[j + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

fn flush(doc: &mut PageText, line: &mut Option<Line>) {
    if let Some(mut l) = line.take() {
        l.text = layout::join(&l.words);
        if let Some(p) = doc.pages.last_mut()
            && !l.words.is_empty()
        {
            p.lines.push(l);
        }
    }
}

/// Parse the XHTML of `pdftotext -bbox-layout`: pages with their size, lines and words with boxes.
pub fn parse_bbox(xhtml: &str) -> Result<PageText, String> {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let re = TAG.get_or_init(|| {
        Regex::new(concat!(
            r#"<page\s+width="([^"]*)"\s+height="([^"]*)""#,
            r#"|<line\s+xMin="([^"]*)"\s+yMin="([^"]*)"\s+xMax="([^"]*)"\s+yMax="([^"]*)""#,
            r#"|<word\s+xMin="([^"]*)"\s+yMin="([^"]*)"\s+xMax="([^"]*)"\s+yMax="([^"]*)"[^>]*>([^<]*)</word>"#,
            r"|</line>",
        ))
        .expect("valid regex")
    });
    let mut doc = PageText::default();
    let mut line: Option<Line> = None;
    for c in re.captures_iter(xhtml) {
        if c.get(1).is_some() {
            flush(&mut doc, &mut line);
            let number = doc.pages.len() as u32 + 1;
            doc.pages.push(Page {
                number,
                width: num(&c[1])?,
                height: num(&c[2])?,
                lines: Vec::new(),
            });
        } else if c.get(3).is_some() {
            flush(&mut doc, &mut line);
            line = Some(Line {
                text: String::new(),
                bbox: [num(&c[3])?, num(&c[4])?, num(&c[5])?, num(&c[6])?],
                words: Vec::new(),
            });
        } else if c.get(7).is_some() {
            let word = Word {
                text: clean(&unescape(&c[11])),
                bbox: [num(&c[7])?, num(&c[8])?, num(&c[9])?, num(&c[10])?],
            };
            if let Some(l) = line.as_mut() {
                l.words.push(word);
            } else {
                line = Some(Line {
                    text: String::new(),
                    bbox: word.bbox,
                    words: vec![word],
                });
            }
        } else {
            flush(&mut doc, &mut line);
        }
    }
    flush(&mut doc, &mut line);
    if doc.pages.is_empty() {
        return Err("pdftotext output has no pages".into());
    }
    Ok(doc)
}
