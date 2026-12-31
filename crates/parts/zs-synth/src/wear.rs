//! What paper, scanner and camera do to a page, and which of its characters survive that.

use crate::label::Bbox;
use crate::rng::Rng;
use crate::scan::Gray;
use serde::Serialize;

/// How badly a page was treated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Grade {
    /// An office scanner or a fax. Every character stays legible.
    Office,
    /// A copy of a copy: faded patches, streaks, coarse type. Some characters are lost.
    Poor,
    /// Photographed: perspective, curl, folds, a shadow, stamps. Some characters are lost.
    Photo,
}

/// A photographed sheet; lengths are parts of the page's width or height.
#[derive(Clone, Debug)]
pub struct Lens {
    pub kx: f64,
    pub ky: f64,
    pub zoom: f64,
    pub curl: f64,
    /// Place and lift of the fold across the page and of the one along it.
    pub across: (f64, f64),
    pub along: Option<(f64, f64)>,
}

/// From the flat page to its image.
#[derive(Clone, Debug)]
pub struct Pose {
    pub deg: f64,
    pub lens: Option<Lens>,
}

/// Where a point of the page lands when the page is turned by `deg` around its middle.
fn turned(x: f64, y: f64, w: f64, h: f64, deg: f64) -> (f64, f64) {
    let (s, c) = deg.to_radians().sin_cos();
    let (dx, dy) = (x - w / 2.0, y - h / 2.0);
    (w / 2.0 + dx * c - dy * s, h / 2.0 + dx * s + dy * c)
}

fn lift(at: f64, fold: (f64, f64)) -> f64 {
    fold.1 * (1.0 - (at - fold.0).abs() / 0.15).max(0.0)
}

impl Pose {
    pub fn draw(rng: &mut Rng, deg: f64, grade: Grade) -> Pose {
        let lens = (grade == Grade::Photo).then(|| Lens {
            kx: rng.between(-0.05, 0.05),
            ky: rng.between(-0.07, 0.07),
            zoom: rng.between(1.03, 1.07),
            curl: rng.between(-0.006, 0.006),
            across: (rng.between(-0.2, 0.2), rng.between(-0.003, 0.003)),
            along: rng
                .chance(0.5)
                .then(|| (rng.between(-0.06, 0.06), rng.between(-0.003, 0.003))),
        });
        Pose { deg, lens }
    }

    /// The point of the page seen at (x, y) of the image.
    pub fn back(&self, x: f64, y: f64, w: f64, h: f64) -> (f64, f64) {
        let (x, y) = turned(x, y, w, h, -self.deg);
        let Some(l) = &self.lens else { return (x, y) };
        let (u, v) = (x / w - 0.5, y / h - 0.5);
        let p = l.zoom * (1.0 + l.kx * u + l.ky * v);
        let (mut u, mut v) = (u * p, v * p);
        u += l.curl * (std::f64::consts::PI * (v.clamp(-0.5, 0.5) + 0.5)).sin();
        v += lift(v, l.across);
        if let Some(f) = l.along {
            u += lift(u, f);
        }
        ((u + 0.5) * w, (v + 0.5) * h)
    }

    /// Where a point of the page lands. `back` is close to the identity, so that stepping by the miss converges.
    pub fn forth(&self, x: f64, y: f64, w: f64, h: f64) -> (f64, f64) {
        if self.lens.is_none() {
            return turned(x, y, w, h, self.deg);
        }
        let (mut a, mut b) = (x, y);
        for _ in 0..25 {
            let (px, py) = self.back(a, b, w, h);
            (a, b) = (a + x - px, b + y - py);
        }
        (a, b)
    }

    /// The upright box around a box of the page.
    pub fn bbox(&self, b: Bbox, w: f64, h: f64) -> Bbox {
        let (mx, my) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let of = [b[0], mx, b[2]]
            .into_iter()
            .flat_map(|x| [b[1], my, b[3]].map(|y| (x, y)))
            .map(|(x, y)| self.forth(x, y, w, h))
            .fold(start, |o, (x, y)| {
                [o[0].min(x), o[1].min(y), o[2].max(x), o[3].max(y)]
            });
        [of[0].max(0.0), of[1].max(0.0), of[2].min(w), of[3].min(h)]
    }
}

/// The page in its pose and nothing else done to it; `None` where the image shows what lies under the page.
pub struct Posed {
    pub ink: Gray,
    pub beside: Vec<bool>,
}

pub fn posed(src: &Gray, pose: &Pose) -> Posed {
    let (w, h) = (src.w, src.h);
    let (fw, fh) = (w as f64, h as f64);
    let mut px = vec![255u8; w * h];
    let mut beside = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = pose.back(x as f64, y as f64, fw, fh);
            let i = y * w + x;
            beside[i] = pose.lens.is_some() && (sx < 0.0 || sy < 0.0 || sx >= fw || sy >= fh);
            let (ix, iy) = (sx.floor(), sy.floor());
            let (fx, fy) = (sx - ix, sy - iy);
            let (ix, iy) = (ix as i64, iy as i64);
            let v = (src.at(ix, iy) * (1.0 - fx) + src.at(ix + 1, iy) * fx) * (1.0 - fy)
                + (src.at(ix, iy + 1) * (1.0 - fx) + src.at(ix + 1, iy + 1) * fx) * fy;
            px[i] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
    Posed {
        ink: Gray { w, h, px },
        beside,
    }
}

/// How strongly the ways of wearing act.
#[derive(Clone, Debug)]
pub struct Wear {
    pub grade: Grade,
    pub dpi: f64,
    pub blur: f64,
    pub noise: f64,
    pub shade: f64,
    pub fax: bool,
}

/// A stamp's ink with the place of its corner.
pub struct Stamp<'a> {
    pub ink: &'a Gray,
    pub x: usize,
    pub y: usize,
    pub strength: f64,
}

struct Patch {
    x: f64,
    y: f64,
    rx: f64,
    ry: f64,
    fade: f64,
}

pub fn worn(rng: &mut Rng, page: &Posed, pose: &Pose, r: &Wear, stamps: &[Stamp]) -> Gray {
    let src = &page.ink;
    let (w, h) = (src.w, src.h);
    let (fw, fh) = (w as f64, h as f64);
    let paper = rng.between(236.0, 250.0);
    let ink = rng.between(15.0, 55.0);
    let desk = rng.between(50.0, 120.0);
    let (gx, gy) = (rng.between(-1.0, 1.0), rng.between(-1.0, 1.0));
    let b = r.blur;
    let norm = 1.0 + 4.0 * b * 0.5 + 4.0 * b * 0.2;
    let poor = r.grade == Grade::Poor;
    let patches: Vec<Patch> = (0..if poor { rng.range(2, 4) } else { 0 })
        .map(|_| Patch {
            x: rng.between(0.0, fw),
            y: rng.between(0.0, fh),
            rx: rng.between(0.08, 0.3) * fw,
            ry: rng.between(0.02, 0.09) * fh,
            fade: rng.between(0.5, 0.92),
        })
        .collect();
    let streaks: Vec<(f64, f64)> = (0..if poor { rng.range(1, 3) } else { 0 })
        .map(|_| (rng.between(0.05, 0.95) * fw, rng.between(30.0, 110.0)))
        .collect();
    // The edge of a shadow, such as the photographer's own.
    let shadow = (r.grade == Grade::Photo).then(|| {
        let a = rng.between(0.0, std::f64::consts::TAU);
        (a.cos(), a.sin(), rng.between(-0.2, 0.3), rng.between(25.0, 60.0))
    });
    let crease = 0.9 * r.dpi / 72.0;
    let mut px = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let (ix, iy) = (x as i64, y as i64);
            let at = |ox: i64, oy: i64| src.at(ix + ox, iy + oy);
            let mut v = at(0, 0);
            v += (at(-1, 0) + at(1, 0) + at(0, -1) + at(0, 1)) * b * 0.5;
            v += (at(-1, -1) + at(1, 1) + at(1, -1) + at(-1, 1)) * b * 0.2;
            let mut white = v / norm / 255.0;
            for p in &patches {
                let d = ((x as f64 - p.x) / p.rx).powi(2) + ((y as f64 - p.y) / p.ry).powi(2);
                if d < 1.0 {
                    white += (1.0 - white) * p.fade * (1.0 - d);
                }
            }
            let (u, t) = (x as f64 / fw - 0.5, y as f64 / fh - 0.5);
            let mut light = (r.shade * (u * gx + t * gy)).max(0.0);
            if let Some((a, c, from, dark)) = shadow {
                light += dark * ((u * a + t * c - from) / 0.08).clamp(0.0, 1.0);
            }
            if let Some(l) = &pose.lens {
                let (sx, sy) = pose.back(x as f64, y as f64, fw, fh);
                let folds = [
                    Some((sy - (l.across.0 + 0.5) * fh, l.across.1)),
                    l.along.map(|f| (sx - (f.0 + 0.5) * fw, f.1)),
                ];
                for (d, up) in folds.into_iter().flatten() {
                    // The toner breaks off along a crease, and one side of it lies in the shade.
                    if d.abs() < crease {
                        white += (1.0 - white) * 0.85;
                        light -= 6.0;
                    } else if (d > 0.0) == (up > 0.0) {
                        light += 26.0 * (1.0 - d.abs() / (0.07 * fh)).max(0.0);
                    }
                }
            }
            let mut v = ink + white * (paper - ink) - light;
            for s in stamps {
                if x >= s.x && y >= s.y && x < s.x + s.ink.w && y < s.y + s.ink.h {
                    let k = f64::from(s.ink.px[(y - s.y) * s.ink.w + x - s.x]) / 255.0;
                    v *= 1.0 - (1.0 - k) * s.strength;
                }
            }
            for (sx, dark) in &streaks {
                if (x as f64 - sx).abs() < 0.8 {
                    v -= dark;
                }
            }
            if page.beside[i] {
                v = desk;
            }
            v += rng.gauss() * r.noise * 0.6;
            px[i] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
    if r.fax {
        // Black and white, with the ragged edges and specks of a fax.
        let cut = rng.between(120.0, 165.0);
        for p in &mut px {
            let white = f64::from(*p) + rng.gauss() * 16.0 > cut;
            *p = if white != rng.chance(0.0004) { 255 } else { 0 };
        }
    }
    Gray { w, h, px }
}

/// One piece of ink of the size of a character or less, in pixels; the far edges are not part of it.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

const INK: u8 = 190;

pub fn pieces(clean: &Gray, dpi: f64) -> Vec<Piece> {
    let (w, h) = (clean.w, clean.h);
    let largest = (0.4 * dpi) as usize;
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut open = Vec::new();
    for start in 0..w * h {
        if seen[start] || clean.px[start] >= INK {
            continue;
        }
        seen[start] = true;
        open.push(start);
        let mut p = Piece {
            x0: w,
            y0: h,
            x1: 0,
            y1: 0,
        };
        while let Some(i) = open.pop() {
            let (x, y) = (i % w, i / w);
            (p.x0, p.y0) = (p.x0.min(x), p.y0.min(y));
            (p.x1, p.y1) = (p.x1.max(x + 1), p.y1.max(y + 1));
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let j = ny * w + nx;
                    if !seen[j] && clean.px[j] < INK {
                        seen[j] = true;
                        open.push(j);
                    }
                }
            }
        }
        if p.x1 - p.x0 <= largest && p.y1 - p.y0 <= largest {
            out.push(p);
        }
    }
    out
}

/// How much the worn piece still looks like the clean one: their correlation, 1 for the same picture.
pub fn likeness(clean: &Gray, worn: &Gray, p: &Piece) -> f64 {
    let (mut n, mut a, mut b, mut aa, mut bb, mut ab) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for y in p.y0.saturating_sub(1)..(p.y1 + 1).min(clean.h) {
        for x in p.x0.saturating_sub(1)..(p.x1 + 1).min(clean.w) {
            let i = y * clean.w + x;
            let (u, v) = (f64::from(clean.px[i]), f64::from(worn.px[i]));
            n += 1.0;
            a += u;
            b += v;
            aa += u * u;
            bb += v * v;
            ab += u * v;
        }
    }
    let (va, vb) = (aa - a * a / n, bb - b * b / n);
    if va < 1.0 || vb < 1.0 {
        return 0.0;
    }
    (ab - a * b / n) / (va * vb).sqrt()
}

/// Below this a character is lost: a minus sign or a point is gone, a letter lies under the stroke of a stamp.
pub const LOST: f64 = 0.5;
/// Up to this one an office scan gets its character back, so that nobody has to guess.
pub const SOUND: f64 = 0.62;

/// Put the ink of a piece back.
pub fn restore(clean: &Gray, worn: &mut Gray, p: &Piece, fax: bool) {
    for y in p.y0..p.y1 {
        for x in p.x0..p.x1 {
            let i = y * clean.w + x;
            let c = clean.px[i];
            if fax {
                if c < 170 {
                    worn.px[i] = 0;
                }
            } else {
                let v = 40.0 + f64::from(c) / 255.0 * 190.0;
                if c < 235 {
                    worn.px[i] = worn.px[i].min(v as u8);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Gray {
        let (w, h) = (200, 300);
        let mut px = vec![255u8; w * h];
        for y in 40..60 {
            for x in 150..180 {
                px[y * w + x] = 0;
            }
        }
        Gray { w, h, px }
    }

    #[test]
    fn a_box_follows_the_ink_turned_and_photographed() {
        let mut rng = Rng::new(5);
        for grade in [Grade::Office, Grade::Photo] {
            let pose = Pose::draw(&mut rng, 1.4, grade);
            let g = posed(&square(), &pose).ink;
            let p = Piece {
                x0: (0..200 * 300)
                    .filter(|i| g.px[*i] < 120)
                    .map(|i| i % 200)
                    .min()
                    .unwrap(),
                x1: (0..200 * 300)
                    .filter(|i| g.px[*i] < 120)
                    .map(|i| i % 200)
                    .max()
                    .unwrap()
                    + 1,
                y0: (0..200 * 300)
                    .filter(|i| g.px[*i] < 120)
                    .map(|i| i / 200)
                    .min()
                    .unwrap(),
                y1: (0..200 * 300)
                    .filter(|i| g.px[*i] < 120)
                    .map(|i| i / 200)
                    .max()
                    .unwrap()
                    + 1,
            };
            let b = pose.bbox([150.0, 40.0, 180.0, 60.0], 200.0, 300.0);
            for (got, want) in [p.x0, p.y0, p.x1, p.y1].into_iter().zip(b) {
                assert!((got as f64 - want).abs() < 1.8, "{grade:?} {got} {want}");
            }
        }
    }

    #[test]
    fn a_vanished_minus_is_noticed_and_put_back() {
        let (w, h) = (40, 20);
        let mut px = vec![255u8; w * h];
        for x in 10..16 {
            px[8 * w + x] = 90;
        }
        let clean = Gray { w, h, px };
        let mut worn = Gray {
            w,
            h,
            px: vec![255; w * h],
        };
        let all = pieces(&clean, 100.0);
        assert_eq!(all.len(), 1);
        assert!(likeness(&clean, &worn, &all[0]) < LOST);
        restore(&clean, &mut worn, &all[0], true);
        assert!(likeness(&clean, &worn, &all[0]) > SOUND);
    }
}
