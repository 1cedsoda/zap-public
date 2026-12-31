//! The texts of a board: those on the silkscreen are drawn, those on the layers for notes and assembly are notes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use zap_base::num::{Nm, Point2};
use zap_geom::board::{text_size, text_strokes};

use super::land::pt;
use super::{Lifter, bounds};
use crate::altium::pcb::{Purpose, Text};
use crate::altium::record::Units;
use crate::kicad::lift::{Lettering, On};
use crate::kicad::pcb::rotate;
use crate::kicad::sch::Pt;
use crate::kicad::units::kicad_mm;

/// Texts whose upper edges are this near stand in one line, in parts of their height.
const LINE: i64 = 2;

/// The name in `.Layer_Name` or `'.Designator'`: Altium fills it in when it draws the layer.
fn filled_in(text: &str) -> Option<&str> {
    let name = text.trim_matches('\'').strip_prefix('.')?;
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        .then_some(name)
}

/// How high a capital letter is: that of a common font is two thirds of its line.
fn capital(text: &Text) -> Nm {
    let height = Units(text.height).nm();
    Nm(if text.is_font { height.0 * 2 / 3 } else { height.0 })
}

/// The width of a stroke, which a font does not say: an eighth of a capital letter.
fn pen(text: &Text) -> i64 {
    let pen = if text.is_font {
        capital(text).0 / 8
    } else {
        Units(text.pen).nm().0
    };
    pen.max(1_000)
}

/// The strokes of a text. It begins at its place, which is its lower left corner, and is turned around it; a mirrored one
/// runs the other way.
fn strokes(text: &Text) -> Vec<Vec<Pt>> {
    let height = capital(text);
    let said = text.text.trim_end();
    let (w, h) = text_size(said, height);
    let from = pt(text.at);
    let place = |p: &Point2| {
        let (x, y) = (p.x.0 + w.0 / 2, p.y.0 + h.0 / 2);
        let (x, y) = rotate((if text.mirrored { -x } else { x }, -y), text.angle);
        Pt {
            x: from.x + x,
            y: from.y + y,
        }
    };
    let strokes = text_strokes(said, Point2::ORIGIN, height, false, false);
    strokes.iter().map(|s| s.iter().map(place).collect()).collect()
}

/// A drawing of `texts` in millimeters, and where its lower left corner is.
fn drawing(texts: &[&Text]) -> Option<(String, Pt)> {
    let drawn: Vec<(Vec<Vec<Pt>>, i64)> = texts.iter().map(|t| (strokes(t), pen(t))).collect();
    let wide = drawn.iter().map(|(_, pen)| *pen).max()?;
    let all: Vec<Pt> = drawn
        .iter()
        .flat_map(|(s, _)| s.iter().flatten().copied())
        .collect();
    let (a, b) = bounds(&all)?;
    let (a, b) = (
        Pt {
            x: a.x - wide,
            y: a.y - wide,
        },
        Pt {
            x: b.x + wide,
            y: b.y + wide,
        },
    );
    let mm = |v: i64| kicad_mm(Nm(v));
    let (w, h) = (mm(b.x - a.x), mm(b.y - a.y));
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"{} {} {w} {h}\">\n\
         <g fill=\"none\" stroke=\"black\" stroke-linecap=\"round\" stroke-linejoin=\"round\">\n",
        mm(a.x),
        mm(a.y)
    );
    for (text, pen) in &drawn {
        let mut path = String::new();
        for stroke in text {
            let mut word = 'M';
            for p in stroke {
                let _ = write!(path, "{word}{} {}", mm(p.x), mm(p.y));
                word = 'L';
            }
            // A dot is a line, too.
            if stroke.len() == 1 {
                path.push_str("h0.001");
            }
        }
        if !path.is_empty() {
            let _ = writeln!(out, "<path stroke-width=\"{}\" d=\"{path}\"/>", mm(*pen));
        }
    }
    out.push_str("</g>\n</svg>\n");
    Some((out, Pt { x: a.x, y: b.y }))
}

impl Lifter<'_> {
    pub(super) fn texts(&mut self) {
        let board = self.board;
        let mut silk: [Vec<&Text>; 2] = [Vec::new(), Vec::new()];
        let mut notes: BTreeMap<u8, Vec<&Text>> = BTreeMap::new();
        let mut on_copper = BTreeSet::new();
        let mut open = BTreeSet::new();
        let mut others = 0;
        for text in &board.texts {
            let said = text.text.trim();
            if text.is_designator || text.is_comment || said.is_empty() {
                continue;
            }
            let layer = text.common.layer;
            if let Some(name) = filled_in(said) {
                // The assembly drawing and the silkscreen here name every part by themselves.
                if !["Designator", "Comment"]
                    .iter()
                    .any(|n| name.eq_ignore_ascii_case(n))
                {
                    open.insert(said);
                }
            } else if let 33 | 34 = layer {
                silk[usize::from(layer == 34)].push(text);
            } else if self.position(layer).is_some() {
                on_copper.insert(said);
            } else if let Some(Purpose::Notes | Purpose::Assembly { .. }) = board.purposes.get(&layer) {
                notes.entry(layer).or_default().push(text);
            } else {
                others += 1;
            }
        }
        for (texts, side) in silk.iter().zip(["top", "bottom"]) {
            let Some((drawing, at)) = drawing(texts) else {
                continue;
            };
            let path = format!("assets/silk_{side}.svg");
            self.more.files.push((path.clone(), drawing));
            let said: BTreeSet<&str> = texts.iter().map(|t| t.text.trim()).collect();
            self.more.letterings.push(Lettering {
                on: On::Silk {
                    bottom: side == "bottom",
                },
                path: format!("/{path}"),
                at,
                texts: said.into_iter().map(str::to_owned).collect(),
            });
        }
        for texts in notes.into_values() {
            self.more.notes.push(page(texts));
        }
        for (said, what) in [
            (on_copper, "texts on copper are not drawn"),
            (open, "texts that Altium fills in are not drawn"),
        ] {
            if !said.is_empty() {
                let said: Vec<String> = said
                    .iter()
                    .map(|t| format!("`{}`", t.replace(['\n', '\r'], " ")))
                    .collect();
                self.lose("board.text", format!("{what}: {}", said.join(", ")));
            }
        }
        self.count(
            "board.mechanical_text",
            others,
            "texts on layers that are neither for notes nor for the assembly are not imported",
        );
    }
}

/// The texts of a layer as a person reads them: from the top, and in a line from the left. A text of Zap has no lines, so
/// a stroke stands between them.
fn page(mut texts: Vec<&Text>) -> String {
    texts.sort_by_key(|t| (std::cmp::Reverse(t.at.y), t.at.x));
    let mut lines: Vec<Vec<&Text>> = Vec::new();
    for text in texts {
        match lines.last_mut() {
            Some(line) if line.first().is_some_and(|f| f.at.y - text.at.y < f.height / LINE) => {
                line.push(text)
            }
            _ => lines.push(vec![text]),
        }
    }
    let lines = lines.into_iter().map(|mut line| {
        line.sort_by_key(|t| t.at.x);
        let words: Vec<&str> = line.iter().map(|t| t.text.trim()).collect();
        words.join(" ")
    });
    lines.collect::<Vec<_>>().join(" / ")
}
