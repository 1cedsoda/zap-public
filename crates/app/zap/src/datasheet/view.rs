//! The facts of a draft beside their pages, as one HTML file for a person: each fact with what the checks say of it, and
//! its page with the place marked. It loads nothing and runs no script but its own, which only scrolls.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use base64::Engine as _;
use zap_build::datasheet::check::{Document as _, Level, Report};
use zap_build::datasheet::confirm::Confirmations;
use zap_build::datasheet::facts::Draft;

use super::pdf::PdfDocument;

/// Pixels of a page across.
const WIDTH: u32 = 1400;

const STYLE: &str = "
body{margin:0;display:grid;grid-template-columns:minmax(320px,38%) 1fr;height:100vh;font:14px/1.45 system-ui,sans-serif;color:#1d1d1f}
main,aside{overflow:auto;padding:16px}
aside{background:#eceef1}
h1{font-size:18px;margin:0 0 4px}
.fact{border:1px solid #d5d8dd;border-left:4px solid #9aa0a8;border-radius:6px;padding:8px 10px;margin:10px 0;cursor:pointer}
.fact.error{border-left-color:#c62828}.fact.look{border-left-color:#b26a00}.fact.done{border-left-color:#2e7d32}
.fact:focus-visible,.fact.on{outline:2px solid #1a66d6;outline-offset:1px}
code{font:12px/1.5 ui-monospace,monospace;white-space:pre-wrap;overflow-wrap:anywhere}
.state{font-size:12px;color:#555}ul{margin:6px 0 0;padding-left:18px}
.page{position:relative;margin:0 auto 18px;max-width:1000px}.page img{width:100%;display:block;background:#fff}
.mark{position:absolute;border:2px solid #1a66d6;background:#1a66d61f;border-radius:2px}.mark.on{border-color:#c62828;background:#c6282833}
";

const SCRIPT: &str = "
const show=f=>{document.querySelectorAll('.on').forEach(e=>e.classList.remove('on'));f.classList.add('on');
const m=document.querySelectorAll('.mark[data-fact=\"'+f.dataset.fact+'\"]');m.forEach(e=>e.classList.add('on'));
const t=m[0]||document.getElementById('page'+f.dataset.page);if(t)t.scrollIntoView({block:'center'})};
document.querySelectorAll('.fact').forEach(f=>{f.onclick=()=>show(f);f.onkeydown=e=>{if(e.key==='Enter')show(f)}});
";

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The page for `draft` as HTML.
pub fn html(draft: &Draft, document: &PdfDocument, report: &Report, confirmed: &Confirmations) -> String {
    let mut out = String::new();
    let title = escaped(&draft.component);
    let _ = write!(
        out,
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>{title}</title><style>{STYLE}</style><main><h1>{title}</h1>\
         <div class=\"state\">{} · {} of {} facts confirmed · <code>zap datasheet confirm {title}</code></div>",
        escaped(&draft.mpn),
        draft.facts.len() - confirmed.open(draft).len(),
        draft.facts.len()
    );
    let whole: Vec<_> = report.findings.iter().filter(|f| f.fact.is_none()).collect();
    if !whole.is_empty() {
        out.push_str("<ul>");
        for finding in whole {
            let _ = write!(
                out,
                "<li>{}: {}</li>",
                finding.level.name(),
                escaped(&finding.message)
            );
        }
        out.push_str("</ul>");
    }
    for (index, fact) in draft.facts.iter().enumerate() {
        let findings: Vec<_> = report.findings.iter().filter(|f| f.fact == Some(index)).collect();
        let entry = confirmed.of(draft, fact);
        let class = match findings.iter().map(|f| f.level).min() {
            Some(Level::Error) => "error",
            Some(Level::Look) => "look",
            None if entry.is_some() => "done",
            None => "",
        };
        let page = fact.references.first().map_or(0, |r| r.page);
        let state = match entry {
            Some(entry) => format!("confirmed by {} on {}", escaped(&entry.by), escaped(&entry.on)),
            None => "not confirmed".to_owned(),
        };
        let _ = write!(
            out,
            "<div class=\"fact {class}\" tabindex=\"0\" data-fact=\"{index}\" data-page=\"{page}\"><code>{}</code>\
             <div class=\"state\">{}{state}</div>",
            escaped(&fact.text),
            if page == 0 {
                "no page · ".to_owned()
            } else {
                format!("page {page} · ")
            }
        );
        if !findings.is_empty() {
            out.push_str("<ul>");
            for finding in findings {
                let _ = write!(
                    out,
                    "<li>{}: {}</li>",
                    finding.level.name(),
                    escaped(&finding.message)
                );
            }
            out.push_str("</ul>");
        }
        out.push_str("</div>");
    }
    out.push_str("</main><aside>");
    let pages: BTreeSet<u32> = draft
        .facts
        .iter()
        .flat_map(|f| &f.references)
        .map(|r| r.page)
        .collect();
    let mut marks: BTreeMap<u32, Vec<_>> = BTreeMap::new();
    for mark in &report.marks {
        marks.entry(mark.page).or_default().push(mark);
    }
    for number in pages {
        let (Some(picture), Some(page)) = (document.picture(number, WIDTH), document.page(number)) else {
            continue;
        };
        let _ = write!(
            out,
            "<div class=\"page\" id=\"page{number}\"><img alt=\"page {number}\" src=\"data:image/png;base64,{}\">",
            base64::engine::general_purpose::STANDARD.encode(picture)
        );
        for mark in marks.get(&number).into_iter().flatten() {
            let part = |x: f32, of: f32| 100.0 * x / of.max(1.0);
            let _ = write!(
                out,
                "<div class=\"mark\" data-fact=\"{}\" style=\"left:{:.2}%;top:{:.2}%;width:{:.2}%;height:{:.2}%\"></div>",
                mark.fact,
                part(mark.at.x0 - 2.0, page.width),
                part(mark.at.y0 - 2.0, page.height),
                part(mark.at.x1 - mark.at.x0 + 4.0, page.width),
                part(mark.at.y1 - mark.at.y0 + 4.0, page.height)
            );
        }
        out.push_str("</div>");
    }
    let _ = write!(out, "</aside><script>{SCRIPT}</script></html>");
    out
}
