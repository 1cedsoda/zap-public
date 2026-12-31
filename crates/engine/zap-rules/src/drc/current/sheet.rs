//! The areas of a net on one layer as a sheet of resistance.
//!
//! The copper is drawn on a fine raster, which decides what hangs together: slots and spokes stay as wide as they are to
//! a pixel. The equations are over coarser cells. Each piece of copper inside a cell is a node of its own, so copper on
//! both sides of a slot is never one, however wide the cells are. Between two nodes the resistance is that of the copper
//! column by column from the middle of the one to the middle of the other.
//!
//! Pads, barrels and the ends of tracks are *terminals*: places of one potential that are cut out of the sheet.

use std::collections::BTreeMap;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, math};
use zap_geom::poly::{Rect, Shape};

use crate::drc::work;

/// Pixels are this wide where the area is small, and never wider than the second: gaps in the copper of one net are.
const FINE: (i64, i64) = (50_000, 100_000);
const MOST_PIXELS: f64 = 4e6;
const MOST_CELLS: f64 = 2e4;
/// Pixels along the side of a cell at least.
const LEAST_SIDE: usize = 4;
const NONE: u32 = 0;
const COPPER: u32 = 1;
/// The labels from here on are terminals.
const FIRST: u32 = 2;

/// Places that turned out to be one.
pub type Joints = Vec<(usize, usize)>;

pub struct Sheet {
    origin: Point2,
    /// The side of a pixel.
    fine: i64,
    /// Pixels along the side of a cell.
    side: usize,
    size: (usize, usize),
    pixels: Vec<u32>,
    /// The node of each terminal.
    terminals: Vec<usize>,
}

/// A border between two nodes, on a line of the raster.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub nodes: (usize, usize),
    /// Current goes along x through it.
    pub along_x: bool,
    /// The line, and the pixels on it from the first to the one after the last.
    pub line: usize,
    pub pixels: (usize, usize),
    /// Both sides are copper of the sheet and no terminal.
    pub inside: bool,
}

/// The nodes and conductances of a sheet.
pub struct Cells {
    /// The number of the first node; one for each place in `cells`.
    pub first: usize,
    /// The middle of each node's copper, and its cell.
    pub middles: Vec<Point2>,
    pub cells: Vec<Rect>,
    pub faces: Vec<Face>,
    /// In squares: divided by the resistance of a square they are conductances. One for each face.
    pub squares: Vec<f64>,
    /// The copper around each terminal: the terminal, the node beside it, and how long their border is in pixels.
    pub contacts: Vec<(usize, usize, usize, f64)>,
    /// Terminals that lie side by side.
    pub joints: Joints,
}

/// The copper of a node inside its cell.
#[derive(Default)]
struct Blob {
    count: usize,
    sum: (usize, usize),
}

/// The blobs of a sheet, with how many pixels each has in each column and row of its cell.
struct Blobs {
    side: usize,
    all: Vec<Blob>,
    columns: Vec<u16>,
    rows: Vec<u16>,
}

impl Blobs {
    fn begin(&mut self) {
        self.all.push(Blob::default());
        self.columns.resize(self.all.len() * self.side, 0);
        self.rows.resize(self.all.len() * self.side, 0);
    }

    /// Notes a pixel of the last blob, by its place in the cell.
    fn add(&mut self, x: usize, y: usize) {
        let at = (self.all.len() - 1) * self.side;
        if let Some(blob) = self.all.last_mut() {
            blob.count += 1;
            blob.sum.0 += x;
            blob.sum.1 += y;
        }
        self.columns[at + x] += 1;
        self.rows[at + y] += 1;
    }

    /// Of a cell that is copper all over.
    fn add_all(&mut self, (w, h): (usize, usize)) {
        let at = (self.all.len() - 1) * self.side;
        if let Some(blob) = self.all.last_mut() {
            blob.count = w * h;
            blob.sum = (h * (w * (w - 1) / 2), w * (h * (h - 1) / 2));
        }
        let count = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        self.columns[at..at + w].fill(count(h));
        self.rows[at..at + h].fill(count(w));
    }
}

impl Sheet {
    /// The sheet of `areas` with room for what else lies in `bounds`.
    pub fn new(areas: &[&Shape], bounds: Rect) -> Sheet {
        let (w, h) = (bounds.max.x.0 - bounds.min.x.0, bounds.max.y.0 - bounds.min.y.0);
        let wanted = math::sqrt(w as f64 * h as f64 / MOST_PIXELS);
        let fine = round_f64_to_i64(wanted).unwrap_or(FINE.1).clamp(FINE.0, FINE.1);
        let count = |length: i64| usize::try_from(length / fine + 3).unwrap_or(1);
        let size = (count(w), count(h));
        let side = math::sqrt(size.0 as f64 * size.1 as f64 / MOST_CELLS).ceil();
        let side = round_f64_to_i64(side).and_then(|s| usize::try_from(s).ok());
        let mut sheet = Sheet {
            origin: Point2::new(Nm(bounds.min.x.0 - fine), Nm(bounds.min.y.0 - fine)),
            fine,
            side: side.unwrap_or(LEAST_SIDE).max(LEAST_SIDE),
            size,
            pixels: vec![NONE; size.0 * size.1],
            terminals: Vec::new(),
        };
        for area in areas {
            sheet.each_pixel(area, |pixel| *pixel = COPPER);
        }
        sheet
    }

    /// The width of a pixel: what widths and places of the sheet are known to.
    pub fn grain(&self) -> Nm {
        Nm(self.fine)
    }

    /// Pixels along the side of a cell, and so between two lines with faces.
    pub fn side(&self) -> usize {
        self.side
    }

    fn each_pixel(&mut self, shape: &Shape, mut paint: impl FnMut(&mut u32)) {
        let fine = self.fine as f64;
        let Some(bbox) = shape.bbox() else { return };
        let of_row = |y: Nm| row((y.0 - self.origin.y.0) as f64 / fine).min(self.size.1);
        let (first, last) = (of_row(bbox.min.y), of_row(bbox.max.y));
        let mut crossings: Vec<Vec<f64>> = vec![Vec::new(); last - first];
        let local = |p: &Point2| {
            (
                (p.x.0 - self.origin.x.0) as f64 / fine,
                (p.y.0 - self.origin.y.0) as f64 / fine,
            )
        };
        for ring in shape.rings() {
            let points = ring.points();
            for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
                let (a, b) = (local(a), local(b));
                let (low, high) = if a.1 < b.1 { (a, b) } else { (b, a) };
                // The rows whose middle lies between the two ends.
                let (from, to) = (row(low.1).max(first), row(high.1).min(last));
                for y in from..to {
                    let t = (y as f64 + 0.5 - low.1) / (high.1 - low.1);
                    crossings[y - first].push(low.0 + (high.0 - low.0) * t);
                }
            }
        }
        let mut painted = 0;
        for (y, row_of) in crossings.iter_mut().enumerate() {
            row_of.sort_by(f64::total_cmp);
            for [from, to] in row_of.as_chunks::<2>().0 {
                let (from, to) = (row(*from), row(*to).min(self.size.0));
                if from < to {
                    painted += to - from;
                    let start = (first + y) * self.size.0;
                    self.pixels[start + from..start + to]
                        .iter_mut()
                        .for_each(&mut paint);
                }
            }
        }
        work::pixels(painted);
    }

    fn pixel(&self, p: Point2) -> Option<usize> {
        let place = |v: i64| usize::try_from(v.div_euclid(self.fine)).ok();
        let (x, y) = (place(p.x.0 - self.origin.x.0)?, place(p.y.0 - self.origin.y.0)?);
        (x < self.size.0 && y < self.size.1).then_some(y * self.size.0 + x)
    }

    /// Whether the areas cover a point, to a pixel.
    pub fn covers(&self, p: Point2) -> bool {
        self.pixel(p).is_some_and(|i| self.pixels[i] != NONE)
    }

    /// Copper beside the areas that belongs to them, such as the ring of a via at their edge.
    pub fn add(&mut self, shape: &Shape) {
        self.each_pixel(shape, |pixel| *pixel = (*pixel).max(COPPER));
    }

    fn terminal(&mut self, node: usize) -> u32 {
        self.terminals.push(node);
        FIRST + u32::try_from(self.terminals.len() - 1).unwrap_or(u32::MAX - FIRST)
    }

    /// Makes `shape` one place, also where it is beside the areas.
    pub fn stamp(&mut self, shape: &Shape, node: usize, joints: &mut Joints) {
        let label = self.terminal(node);
        let terminals = std::mem::take(&mut self.terminals);
        let mut hit = false;
        self.each_pixel(shape, |pixel| {
            hit = true;
            join(pixel, label, node, &terminals, joints);
        });
        self.terminals = terminals;
        if !hit && let Some(b) = shape.bbox() {
            self.dot(b.min.midpoint(b.max), label, node, joints);
        }
    }

    /// Makes the copper within `radius` of a point one place. What is no copper stays none.
    pub fn stamp_disc(&mut self, at: Point2, radius: Nm, node: usize, joints: &mut Joints) {
        let label = self.terminal(node);
        let terminals = std::mem::take(&mut self.terminals);
        let reach = radius.0 / self.fine + 1;
        let square = i128::from(radius.0) * i128::from(radius.0);
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let (x, y) = (dx * self.fine, dy * self.fine);
                if i128::from(x) * i128::from(x) + i128::from(y) * i128::from(y) > square {
                    continue;
                }
                let p = Point2::new(Nm(at.x.0 + x), Nm(at.y.0 + y));
                if let Some(i) = self.pixel(p).filter(|i| self.pixels[*i] != NONE) {
                    join(&mut self.pixels[i], label, node, &terminals, joints);
                }
            }
        }
        self.terminals = terminals;
        self.dot(at, label, node, joints);
    }

    fn dot(&mut self, at: Point2, label: u32, node: usize, joints: &mut Joints) {
        if let Some(i) = self.pixel(at) {
            let mut pixel = self.pixels[i];
            join(&mut pixel, label, node, &self.terminals, joints);
            self.pixels[i] = pixel;
        }
    }

    fn corner(&self, x: usize, y: usize) -> Point2 {
        let at = |o: Nm, n: usize| Nm(o.0 + i64::try_from(n).unwrap_or(0) * self.fine);
        Point2::new(at(self.origin.x, x), at(self.origin.y, y))
    }

    /// The box of a stretch of a line of the raster.
    pub fn stretch(&self, along_x: bool, line: usize, (from, to): (usize, usize)) -> Rect {
        let (min, max) = if along_x {
            (self.corner(line, from), self.corner(line, to))
        } else {
            (self.corner(from, line), self.corner(to, line))
        };
        Rect { min, max }
    }

    /// The sheet as nodes, numbered from `first`, and what is between them.
    pub fn cells(&self, first: usize) -> Cells {
        let (nx, ny) = self.size;
        let side = self.side;
        // The node of each pixel, one more than its number; zero where there is none.
        let mut node = vec![0_u32; self.pixels.len()];
        let mut blobs = Blobs {
            side,
            all: Vec::new(),
            columns: Vec::new(),
            rows: Vec::new(),
        };
        let mut with_terminals: Vec<(usize, usize)> = Vec::new();
        let mut out = Cells {
            first,
            middles: Vec::new(),
            cells: Vec::new(),
            faces: Vec::new(),
            squares: Vec::new(),
            contacts: Vec::new(),
            joints: Vec::new(),
        };
        let mut stack = Vec::new();
        let mut looked_at = self.pixels.len();
        for (cy, cx) in (0..ny.div_ceil(side)).flat_map(|cy| (0..nx.div_ceil(side)).map(move |cx| (cy, cx))) {
            let (x0, y0) = (cx * side, cy * side);
            let (x1, y1) = ((x0 + side).min(nx), (y0 + side).min(ny));
            let rows = || (y0..y1).map(|y| y * nx + x0..y * nx + x1);
            let (mut least, mut most) = (u32::MAX, NONE);
            for pixel in rows().flat_map(|row| &self.pixels[row]) {
                (least, most) = (least.min(*pixel), most.max(*pixel));
            }
            if most == NONE {
                continue;
            }
            if most >= FIRST {
                with_terminals.push((x0, y0));
            }
            for (y, x) in (y0..y1).flat_map(|y| (x0..x1).map(move |x| (y, x))) {
                if self.pixels[y * nx + x] != COPPER || node[y * nx + x] != 0 {
                    continue;
                }
                blobs.begin();
                let number = u32::try_from(blobs.all.len()).unwrap_or(u32::MAX);
                if (least, most) == (COPPER, COPPER) {
                    rows().for_each(|row| node[row].fill(number));
                    blobs.add_all((x1 - x0, y1 - y0));
                } else {
                    node[y * nx + x] = number;
                    stack.push((x, y));
                }
                while let Some((x, y)) = stack.pop() {
                    looked_at += 1;
                    blobs.add(x - x0, y - y0);
                    let mut visit = |x: usize, y: usize| {
                        let i = y * nx + x;
                        if self.pixels[i] == COPPER && node[i] == 0 {
                            node[i] = number;
                            stack.push((x, y));
                        }
                    };
                    if x > x0 {
                        visit(x - 1, y);
                    }
                    if x + 1 < x1 {
                        visit(x + 1, y);
                    }
                    if y > y0 {
                        visit(x, y - 1);
                    }
                    if y + 1 < y1 {
                        visit(x, y + 1);
                    }
                }
                if let Some(blob) = blobs.all.last() {
                    let middle = (x0 + blob.sum.0 / blob.count, y0 + blob.sum.1 / blob.count);
                    out.middles.push(self.corner(middle.0, middle.1));
                }
                out.cells.push(Rect {
                    min: self.corner(x0, y0),
                    max: self.corner(x1, y1),
                });
            }
        }
        work::pixels(looked_at);
        // What borders on what: the pixels on both sides of each line between cells, and around the terminals in a cell.
        let place = |i: usize| match (self.pixels[i], node[i]) {
            (NONE, _) => None,
            (COPPER, n) => Some((first + n as usize - 1, true)),
            (label, _) => Some((self.terminals[(label - FIRST) as usize], false)),
        };
        let mut around: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut line = |along_x: bool, line: usize, length: usize, at: &dyn Fn(usize) -> (usize, usize)| {
            let mut open: Option<Face> = None;
            for p in 0..=length {
                let here = (p < length).then(|| at(p)).and_then(|(i, j)| {
                    let ((a, a_in), (b, b_in)) = (place(i)?, place(j)?);
                    if a != b && !a_in && !b_in && out.joints.last() != Some(&(a, b)) {
                        out.joints.push((a, b));
                    }
                    (a != b && (a_in || b_in)).then_some(((a, b), a_in && b_in))
                });
                if let Some(face) = open.filter(|f| here.is_none_or(|(nodes, _)| nodes != f.nodes)) {
                    let ((a, b), length) = (face.nodes, face.pixels.1 - face.pixels.0);
                    if face.inside {
                        out.squares.push(squares(&blobs, first, &face));
                        out.faces.push(face);
                    } else {
                        let terminal = if a >= first && a < first + blobs.all.len() {
                            (b, a)
                        } else {
                            (a, b)
                        };
                        *around.entry(terminal).or_default() += length;
                    }
                    open = None;
                }
                if let Some((nodes, inside)) = here {
                    let face = open.get_or_insert(Face {
                        nodes,
                        along_x,
                        line,
                        pixels: (p, p),
                        inside,
                    });
                    face.pixels.1 = p + 1;
                }
            }
        };
        for x in (side..nx).step_by(side) {
            line(true, x, ny, &|y| (y * nx + x - 1, y * nx + x));
        }
        for y in (side..ny).step_by(side) {
            line(false, y, nx, &|x| ((y - 1) * nx + x, y * nx + x));
        }
        for (x0, y0) in with_terminals {
            let (x1, y1) = ((x0 + side).min(nx), (y0 + side).min(ny));
            let beside = (y0..y1).flat_map(|y| (x0 + 1..x1).map(move |x| (y * nx + x - 1, y * nx + x)));
            let below = (y0 + 1..y1).flat_map(|y| (x0..x1).map(move |x| ((y - 1) * nx + x, y * nx + x)));
            for (i, j) in beside
                .chain(below)
                .filter(|(i, j)| self.pixels[*i] != self.pixels[*j])
            {
                let (Some((a, a_in)), Some((b, b_in))) = (place(i), place(j)) else {
                    continue;
                };
                match (a_in, b_in) {
                    _ if a == b => {}
                    (true, _) => *around.entry((b, a)).or_default() += 1,
                    (_, true) => *around.entry((a, b)).or_default() += 1,
                    _ if out.joints.last() != Some(&(a, b)) => out.joints.push((a, b)),
                    _ => {}
                }
            }
        }
        for ((terminal, beside), length) in around {
            // The copper of the node lies as deep behind the border as it is large.
            let depth = (blobs.all[beside - first].count as f64 / length as f64 / 2.0).max(0.5);
            out.contacts
                .push((terminal, beside, length, length as f64 / depth));
        }
        out
    }
}

/// The first pixel whose middle is at or beyond a place.
fn row(v: f64) -> usize {
    round_f64_to_i64((v - 0.5).ceil())
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(0)
}

fn join(pixel: &mut u32, label: u32, node: usize, terminals: &[usize], joints: &mut Joints) {
    if *pixel >= FIRST && *pixel != label {
        let other = terminals[(*pixel - FIRST) as usize];
        if other != node && joints.last() != Some(&(other, node)) {
            joints.push((other, node));
        }
        return;
    }
    *pixel = label;
}

/// The conductance through a face from the middle of one node to that of the other.
fn squares(blobs: &Blobs, first: usize, face: &Face) -> f64 {
    let side = blobs.side;
    let open = (face.pixels.1 - face.pixels.0) as f64;
    let half = |node: usize, before: bool| {
        let blob = &blobs.all[node - first];
        let own = (node - first) * side..(node - first + 1) * side;
        let (counts, sum) = if face.along_x {
            (&blobs.columns[own], blob.sum.0)
        } else {
            (&blobs.rows[own], blob.sum.1)
        };
        // From the border on: the column beside it first.
        let middle = sum as f64 / blob.count as f64 + 0.5;
        let last = (face.line - 1) % side;
        let far = if before { last as f64 + 1.0 } else { 0.0 };
        let depth = (far - middle).abs();
        let mut resistance = 0.0;
        let mut done = 0.0;
        let mut step = 0;
        while done < depth && step < side {
            let column = if before { last.saturating_sub(step) } else { step };
            let share = (depth - done).min(1.0);
            // Behind a narrow opening the current spreads by 45 degrees to each side.
            let width = f64::from(counts[column]).min(open + 2.0 * (done + 0.5));
            if width > 0.0 {
                resistance += share / width;
            }
            done += share;
            step += 1;
        }
        resistance
    };
    1.0 / (half(face.nodes.0, true) + half(face.nodes.1, false)).max(1e-6)
}
