//! SVG: the shapes of a document with groups, `use`, transforms, styles and the view box resolved.
//!
//! Coordinates are those of the outer `viewBox` with y up and its lower left corner at the origin; without a view box they
//! are CSS pixels, a 96th of an inch. Every element with an `id` or an Inkscape label is a layer. Texts, images, gradients
//! (which count as filled), clipping and masks are not drawn; the notes say so.

mod css;
mod data;
mod style;

use std::collections::BTreeMap;

use roxmltree::{Document, Node, ParsingOptions};
use zap_base::num::math;
use zap_geom::drawing::{Affine, Drawing, DrawingError, Ellipse, Format, Layer, Mark, Path, Step, Xy};

use self::css::Sheet;
use self::data::numbers;
use self::style::{Length, Style, Viewport};
use super::{Budget, Notes, text, unreadable};

const INCH: f64 = 25.4e6;
const PIXEL: f64 = INCH / 96.0;
/// Elements inside elements deeper than this, `use` included.
const DEPTH: usize = 256;
const NODES: u32 = 4_000_000;
const XLINK: &str = "http://www.w3.org/1999/xlink";
const INKSCAPE: &str = "http://www.inkscape.org/namespaces/inkscape";

/// Path data as lines through points no farther than `chord` from the curve, each with whether it is closed. A mistake in it
/// ends the drawing there, as in browsers.
pub fn polylines(path: &str, chord: f64) -> Vec<(Vec<Xy>, bool)> {
    let Ok((paths, _)) = data::path(path, &mut Budget::new()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for path in paths {
        let mut points = vec![path.start];
        for step in &path.steps {
            let from = points.last().copied().unwrap_or(path.start);
            if let Step::Arc(arc, _) = step {
                let radius = (arc.u.0.abs() + arc.u.1.abs()).max(arc.v.0.abs() + arc.v.1.abs());
                let turn = math::sqrt(8.0 * chord / radius.max(chord));
                let n = (arc.sweep.abs() / turn).ceil().clamp(1.0, 720.0) as u32;
                let at = |i: u32| arc.at(arc.from + arc.sweep * f64::from(i) / f64::from(n));
                points.extend((1..n).map(at));
            }
            if let Step::Cubic(b, c, d) = step {
                let at = |i: u32| {
                    let t = f64::from(i) / 16.0;
                    let s = 1.0 - t;
                    let mix = |a: f64, b: f64, c: f64, d: f64| {
                        s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d
                    };
                    (mix(from.0, b.0, c.0, d.0), mix(from.1, b.1, c.1, d.1))
                };
                points.extend((1..16).map(at));
            }
            points.push(step.end());
        }
        if path.closed && points.first() != points.last() {
            points.push(path.start);
        }
        out.push((points, path.closed));
    }
    out
}
pub(super) fn is_svg(bytes: &[u8]) -> bool {
    let bytes = bytes
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(bytes)
        .trim_ascii_start();
    // UTF-16 is reported by the reader.
    bytes.starts_with(b"<") || bytes.starts_with(b"\xff\xfe<") || bytes.starts_with(b"\xfe\xff\0<")
}

pub fn read(bytes: &[u8]) -> Result<Drawing, DrawingError> {
    if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff") {
        return Err(unreadable("the file is UTF-16; save it as UTF-8"));
    }
    let source = text(bytes);
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: NODES,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(&source, options)
        .map_err(|e| unreadable(format!("the file is no sound XML: {e}")))?;
    let root = document.root_element();
    if root.tag_name().name() != "svg" {
        let name: String = root.tag_name().name().chars().take(32).collect();
        return Err(unreadable(format!(
            "this is no SVG file; its first element is `{name}`"
        )));
    }

    let mut sheet = Sheet::default();
    let mut ids = BTreeMap::new();
    let mut notes = Notes::default();
    for node in document.descendants().filter(Node::is_element) {
        if node.tag_name().name() == "style" {
            node.children()
                .filter_map(|n| n.text())
                .for_each(|t| sheet.add(t, &mut notes));
        }
        if let Some(id) = node.attribute("id") {
            ids.entry(id).or_insert(node);
        }
    }

    let page = page(&root);
    let (view, place) = (page.view, page.place);
    let mut walk = Walk {
        sheet: &sheet,
        ids: &ids,
        budget: Budget::new(),
        notes: &mut notes,
        layers: Vec::new(),
        numbers: BTreeMap::new(),
        marks: Vec::new(),
        around: Vec::new(),
    };
    let style = Style::default();
    let style = style.under(&root, &sheet, walk.notes);
    walk.children(&root, &style, &place, view, 0)?;
    let (layers, marks) = (walk.layers, walk.marks);
    Ok(Drawing {
        format: Format::Svg,
        unit: Some(page.unit),
        unit_note: page.note,
        layers,
        marks,
        blocks: Vec::new(),
        notes: notes.list(),
        places: Vec::new(),
    })
}

/// A view box: its corner and its size.
fn view_box(node: &Node<'_, '_>) -> Option<[f64; 4]> {
    let found = numbers(node.attribute("viewBox")?);
    let found: [f64; 4] = found.try_into().ok()?;
    (found[2] > 0.0 && found[3] > 0.0).then_some(found)
}

fn is_stretched(node: &Node<'_, '_>) -> bool {
    node.attribute("preserveAspectRatio")
        .is_some_and(|v| v.trim().starts_with("none"))
}

struct Page {
    /// What percentages refer to.
    view: Viewport,
    /// From the document to the drawing.
    place: Affine,
    /// In nanometres.
    unit: f64,
    note: Option<String>,
}

fn page(root: &Node<'_, '_>) -> Page {
    // Absolute lengths in nanometres, so that `width="100mm"` stays exact.
    let absolute = |name: &str| match Length::parse(root.attribute(name)?)? {
        Length::Percent(_) => None,
        length => Some(length.nanometres()).filter(|v| *v > 0.0),
    };
    let (width, height) = (absolute("width"), absolute("height"));
    let Some([x, y, w, h]) = view_box(root) else {
        let view = Viewport {
            width: width.unwrap_or(300.0 * PIXEL) / PIXEL,
            height: height.unwrap_or(150.0 * PIXEL) / PIXEL,
        };
        let bottom = height.map_or(0.0, |h| h / PIXEL);
        let place = Affine::new(1.0, 0.0, 0.0, -1.0, 0.0, bottom);
        return Page {
            view,
            place,
            unit: PIXEL,
            note: None,
        };
    };
    let view = Viewport { width: w, height: h };
    let flip = |sx: f64, sy: f64| Affine::new(sx, 0.0, 0.0, -sy, -x * sx, (y + h) * sy);
    let (across, down) = (width.map(|v| v / w), height.map(|v| v / h));
    let page = |place, unit, note: Option<&str>| Page {
        view,
        place,
        unit,
        note: note.map(str::to_owned),
    };
    match (across, down) {
        (Some(a), Some(b)) if is_stretched(root) && (a - b).abs() > 1e-9 * a => {
            page(flip(1.0, b / a), a, None)
        }
        (Some(a), Some(b)) => page(flip(1.0, 1.0), a.min(b), None),
        (Some(a), None) | (None, Some(a)) => page(flip(1.0, 1.0), a, None),
        (None, None) => {
            let note = "the file names no size; its units are read as pixels of 1/96 inch";
            page(flip(1.0, 1.0), PIXEL, Some(note))
        }
    }
}

struct Walk<'d, 'i> {
    sheet: &'d Sheet,
    ids: &'d BTreeMap<&'d str, Node<'d, 'i>>,
    budget: Budget,
    notes: &'d mut Notes,
    layers: Vec<Layer>,
    numbers: BTreeMap<(String, bool), u32>,
    marks: Vec<Mark>,
    /// The layers around the element at hand.
    around: Vec<u32>,
}

impl<'d, 'i> Walk<'d, 'i> {
    fn children(
        &mut self,
        node: &Node<'d, 'i>,
        style: &Style,
        place: &Affine,
        view: Viewport,
        depth: usize,
    ) -> Result<(), DrawingError> {
        for child in node.children().filter(Node::is_element) {
            self.element(&child, style, place, view, depth)?;
        }
        Ok(())
    }

    /// The number of the layer that an element is; `None` if nobody can name it.
    fn layer(&mut self, node: &Node<'d, 'i>, shown: bool, group: bool) -> Option<u32> {
        let label = node.attribute((INKSCAPE, "label"));
        let name = node.attribute("id").or(label)?;
        // An element that `use` draws again is the same layer, unless it is hidden in one place.
        let key = (name.to_owned(), shown);
        if let Some(found) = self.numbers.get(&key) {
            return Some(*found);
        }
        let new = u32::try_from(self.layers.len()).ok()?;
        self.layers.push(Layer {
            name: name.to_owned(),
            label: label.map(str::to_owned),
            shown,
            group,
        });
        self.numbers.insert(key, new);
        Some(new)
    }

    fn element(
        &mut self,
        node: &Node<'d, 'i>,
        around: &Style,
        place: &Affine,
        view: Viewport,
        depth: usize,
    ) -> Result<(), DrawingError> {
        if depth > DEPTH {
            let what = format!("elements are nested deeper than {DEPTH}, or a `use` contains itself");
            return Err(DrawingError::too_large(what));
        }
        self.budget.take(1)?;
        let name = node.tag_name().name();
        match name {
            "g" | "a" | "switch" | "svg" | "use" | "path" | "rect" | "circle" | "ellipse" | "line"
            | "polyline" | "polygon" => {}
            "text" => {
                self.notes.left_out("texts are left out; turn them into paths");
                return Ok(());
            }
            "image" | "foreignObject" => {
                self.notes.left_out("images are left out");
                return Ok(());
            }
            // Definitions, gradients, descriptions, data of editors.
            _ => return Ok(()),
        }
        let style = around.under(node, self.sheet, self.notes);
        let is_group = matches!(name, "g" | "a" | "switch" | "svg" | "use");
        let layer = self.layer(node, style.displayed, is_group);
        if layer.is_none() && !style.displayed {
            return Ok(());
        }
        for (what, note) in [
            ("clip-path", "clipping is not applied"),
            ("mask", "masks are not applied"),
        ] {
            if style.uses(what) {
                self.notes.add(note);
            }
        }
        let place = match node.attribute("transform") {
            Some(text) => match data::transform(text) {
                Some(own) => own.then(place),
                None => {
                    self.notes.add("a transform cannot be read and is not applied");
                    *place
                }
            },
            None => *place,
        };
        if !place.is_finite() {
            return Err(unreadable("a transform has no finite numbers"));
        }
        self.around.extend(layer);
        let done = self.content(node, name, &style, &place, view, depth);
        if layer.is_some() {
            self.around.pop();
        }
        done
    }

    fn content(
        &mut self,
        node: &Node<'d, 'i>,
        name: &str,
        style: &Style,
        place: &Affine,
        view: Viewport,
        depth: usize,
    ) -> Result<(), DrawingError> {
        let across = |name: &str| view.across(node, name);
        let down = |name: &str| view.down(node, name);
        match name {
            "g" | "a" | "switch" => self.children(node, style, place, view, depth + 1),
            "svg" => {
                let (w, h) = (
                    across("width").unwrap_or(view.width),
                    down("height").unwrap_or(view.height),
                );
                self.viewport(node, (w, h), style, place, depth)
            }
            "use" => {
                let link = node.attribute("href").or_else(|| node.attribute((XLINK, "href")));
                let target = link
                    .and_then(|l| l.trim().strip_prefix('#'))
                    .and_then(|id| self.ids.get(id));
                let Some(target) = target.copied() else {
                    self.notes.add("a `use` names nothing in this file");
                    return Ok(());
                };
                let at = (across("x").unwrap_or(0.0), down("y").unwrap_or(0.0));
                let place = Affine::translate(at.0, at.1).then(place);
                if target.tag_name().name() == "symbol" {
                    let size = (
                        across("width").unwrap_or(view.width),
                        down("height").unwrap_or(view.height),
                    );
                    let style = style.under(&target, self.sheet, self.notes);
                    self.viewport(&target, size, &style, &place, depth)
                } else {
                    self.element(&target, style, &place, view, depth + 1)
                }
            }
            _ => {
                let length = |name: &str, across: bool| {
                    let found = if across {
                        view.across(node, name)
                    } else {
                        view.down(node, name)
                    };
                    found.unwrap_or(0.0)
                };
                let paths = match name {
                    "path" => {
                        let (paths, sound) = data::path(node.attribute("d").unwrap_or(""), &mut self.budget)?;
                        if !sound {
                            self.notes.add("a path is wrong; it is drawn up to there");
                        }
                        paths
                    }
                    "rect" => {
                        let (w, h) = (length("width", true), length("height", false));
                        let (rx, ry) = (across("rx"), down("ry"));
                        let rx_ = rx.or(ry).unwrap_or(0.0).clamp(0.0, (w / 2.0).max(0.0));
                        let ry_ = ry.or(rx).unwrap_or(0.0).clamp(0.0, (h / 2.0).max(0.0));
                        rect((length("x", true), length("y", false)), (w, h), (rx_, ry_))
                    }
                    "circle" => {
                        let r = view.radius(node, "r").unwrap_or(0.0);
                        round((length("cx", true), length("cy", false)), r, r)
                    }
                    "ellipse" => {
                        let (rx, ry) = (across("rx"), down("ry"));
                        let (rx, ry) = (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
                        round((length("cx", true), length("cy", false)), rx, ry)
                    }
                    "line" => {
                        let points = [
                            (length("x1", true), length("y1", false)),
                            (length("x2", true), length("y2", false)),
                        ];
                        Path::lines(&points, false).into_iter().collect()
                    }
                    _ => {
                        let numbers = numbers(node.attribute("points").unwrap_or(""));
                        self.budget.take(numbers.len() / 2)?;
                        let points: Vec<Xy> = numbers.as_chunks().0.iter().map(|&[x, y]| (x, y)).collect();
                        let path = Path::lines(&points, name == "polygon");
                        path.filter(|p| !p.steps.is_empty()).into_iter().collect()
                    }
                };
                self.mark(paths, style, place, name == "line")
            }
        }
    }

    /// The inside of a nested `svg` or a `symbol`: its view box fitted into the size.
    fn viewport(
        &mut self,
        node: &Node<'d, 'i>,
        size: Xy,
        style: &Style,
        place: &Affine,
        depth: usize,
    ) -> Result<(), DrawingError> {
        let at = if node.tag_name().name() == "svg" {
            let view = Viewport {
                width: size.0,
                height: size.1,
            };
            (
                view.across(node, "x").unwrap_or(0.0),
                view.down(node, "y").unwrap_or(0.0),
            )
        } else {
            (0.0, 0.0)
        };
        let own = Affine::translate(at.0, at.1).then(place);
        let Some([x, y, w, h]) = view_box(node) else {
            let view = Viewport {
                width: size.0,
                height: size.1,
            };
            return self.children(node, style, &own, view, depth + 1);
        };
        let (mut sx, mut sy) = (size.0 / w, size.1 / h);
        let mut shift = (0.0, 0.0);
        if !is_stretched(node) {
            let align = node.attribute("preserveAspectRatio").unwrap_or("xMidYMid");
            let one = if align.contains("slice") {
                sx.max(sy)
            } else {
                sx.min(sy)
            };
            let part = |low: &str, high: &str| {
                if align.contains(low) {
                    0.0
                } else if align.contains(high) {
                    1.0
                } else {
                    0.5
                }
            };
            shift = (
                (size.0 - w * one) * part("xMin", "xMax"),
                (size.1 - h * one) * part("YMin", "YMax"),
            );
            (sx, sy) = (one, one);
        }
        let fitted = Affine::new(sx, 0.0, 0.0, sy, shift.0 - x * sx, shift.1 - y * sy).then(&own);
        let view = Viewport { width: w, height: h };
        self.children(node, style, &fitted, view, depth + 1)
    }

    fn mark(
        &mut self,
        paths: Vec<Path>,
        style: &Style,
        place: &Affine,
        is_line: bool,
    ) -> Result<(), DrawingError> {
        if paths.is_empty() || !style.visible {
            return Ok(());
        }
        let pen = style.pen(place.factor());
        if pen.is_some() {
            if style.dashed {
                self.notes.add("dashed lines are drawn without gaps");
            }
            if !place.is_similar() {
                self.notes
                    .add("lines under a transform that is not uniform have their mean width");
            }
        }
        let mark = Mark {
            layers: self.around.clone(),
            paths: paths.iter().map(|p| p.map(place)).collect(),
            fill: style.fill().filter(|_| !is_line),
            pen,
        };
        self.budget.mark(&mark)?;
        self.marks.push(mark);
        Ok(())
    }
}

fn round(center: Xy, rx: f64, ry: f64) -> Vec<Path> {
    if rx <= 0.0 || ry <= 0.0 {
        return Vec::new();
    }
    vec![Path::ellipse(Ellipse {
        center,
        u: (rx, 0.0),
        v: (0.0, ry),
        from: 0.0,
        sweep: core::f64::consts::TAU,
    })]
}

fn rect((x, y): Xy, (w, h): Xy, (rx, ry): Xy) -> Vec<Path> {
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    if rx <= 0.0 || ry <= 0.0 {
        let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        return Path::lines(&corners, true).into_iter().collect();
    }
    let corner = |center: Xy, u: Xy, v: Xy| {
        let arc = Ellipse {
            center,
            u,
            v,
            from: 0.0,
            sweep: core::f64::consts::FRAC_PI_2,
        };
        // The end without the noise of the angle.
        Step::Arc(arc, (center.0 + v.0, center.1 + v.1))
    };
    let (l, r, t, b) = (x + rx, x + w - rx, y + ry, y + h - ry);
    vec![Path {
        start: (l, y),
        steps: vec![
            Step::Line((r, y)),
            corner((r, t), (0.0, -ry), (rx, 0.0)),
            Step::Line((x + w, b)),
            corner((r, b), (rx, 0.0), (0.0, ry)),
            Step::Line((l, y + h)),
            corner((l, b), (0.0, ry), (-rx, 0.0)),
            Step::Line((x, t)),
            corner((l, t), (-rx, 0.0), (0.0, -ry)),
        ],
        closed: true,
    }]
}
