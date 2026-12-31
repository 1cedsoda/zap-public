// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Pictures drawn by another program (`fixtures/drawings/make_pictures.py`) traced in the three modes: measured against
//! their pixels, and against the shapes that were drawn. A pixel is a tenth of a millimetre here.

use std::path::Path;

use zap_base::num::{Angle, Nm, Point2};
use zap_geom::drawing::{DrawingError, Pick, Step, Trace, TraceMode};
use zap_geom::poly::Shape;
use zap_geom::value::Drawn;
use zap_io::raster::trace;

type P = (f64, f64);

const WIDTH: usize = 400;
const HEIGHT: usize = 200;
const PIXEL: f64 = 100_000.0;

const OUTLINE: Trace = Trace {
    width: Nm(40_000_000),
    mode: TraceMode::Outline,
    threshold: 0.5,
    invert: false,
    tolerance: None,
    min_area: 0.0,
};

fn halftone(pitch: i64, smallest: i64, degrees: i64) -> Trace {
    Trace {
        mode: TraceMode::Halftone {
            pitch: Nm(pitch),
            smallest: Nm(smallest),
            angle: Angle(degrees * 1_000_000),
        },
        ..OUTLINE
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/drawings")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn traced(name: &str, how: &Trace) -> Drawn {
    let drawing = trace(&fixture(name), how).unwrap_or_else(|e| panic!("{name}: {}", e.message()));
    drawing.shape(&Pick::default()).unwrap()
}

/// The brightness of the pixels as the `png` crate gives them, by row from the top.
fn pixels(name: &str) -> Vec<u8> {
    let file = std::io::Cursor::new(fixture(name));
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    assert_eq!((info.width as usize, info.height as usize), (WIDTH, HEIGHT));
    assert_eq!(data.len(), WIDTH * HEIGHT, "a byte per pixel");
    data
}

/// The middle of a pixel, y up.
fn middle(index: usize) -> P {
    let (x, y) = (index % WIDTH, index / WIDTH);
    (x as f64 + 0.5, (HEIGHT - y) as f64 - 0.5)
}

fn px(p: &Point2) -> P {
    (p.x.0 as f64 / PIXEL, p.y.0 as f64 / PIXEL)
}

/// The rings of an area, each closed.
fn rings(shape: &Shape) -> Vec<Vec<P>> {
    let ring = |points: &[Point2]| points.iter().chain(points.first()).map(px).collect();
    shape.rings().map(|r| ring(r.points())).collect()
}

fn reference(name: &str) -> Vec<Vec<P>> {
    let text = String::from_utf8(fixture(name)).unwrap();
    let curves = text.split("\n\n").map(|curve| {
        let points = curve.lines().filter_map(|line| line.split_once(' '));
        let points = points.map(|(x, y)| (x.parse().unwrap(), y.parse().unwrap()));
        points.collect::<Vec<P>>()
    });
    curves.filter(|c| !c.is_empty()).collect()
}

fn gap(p: P, lines: &[Vec<P>]) -> f64 {
    let one = |w: &[P]| {
        let ((ax, ay), (bx, by)) = (w[0], w[1]);
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((p.0 - ax) * dx + (p.1 - ay) * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0.0, 1.0);
        (p.0 - ax - t * dx).hypot(p.1 - ay - t * dy)
    };
    let all = lines.iter().flat_map(|l| l.windows(2).map(one));
    all.fold(f64::INFINITY, f64::min)
}

/// The largest distance of a point on `a` from the lines `b`; points are looked at a quarter of a pixel apart.
fn deviation(a: &[Vec<P>], b: &[Vec<P>]) -> f64 {
    let on = a.iter().flat_map(|l| l.windows(2)).flat_map(|w| {
        let ((ax, ay), (bx, by)) = (w[0], w[1]);
        let n = ((bx - ax).hypot(by - ay) * 4.0).ceil().max(1.0) as usize;
        (0..=n).map(move |i| {
            let t = i as f64 / n as f64;
            (ax + t * (bx - ax), ay + t * (by - ay))
        })
    });
    on.map(|p| gap(p, b)).fold(0.0, f64::max)
}

/// Whether a point is inside, by the number of edges to its right.
fn is_inside((x, y): P, rings: &[Vec<P>]) -> bool {
    let crosses = |w: &&[P]| {
        let ((ax, ay), (bx, by)) = (w[0], w[1]);
        (ay > y) != (by > y) && x < ax + (y - ay) / (by - ay) * (bx - ax)
    };
    let edges = rings.iter().flat_map(|r| r.windows(2));
    edges.filter(crosses).count() % 2 == 1
}

/// The largest distance from the edge at which a pixel is on the wrong side of it.
fn wrong_by(rings: &[Vec<P>], pixels: &[u8]) -> f64 {
    let wrong = pixels.iter().enumerate().filter_map(|(i, grey)| {
        let p = middle(i);
        (is_inside(p, rings) != (*grey < 128)).then(|| gap(p, rings))
    });
    wrong.fold(0.0, f64::max)
}

#[test]
fn an_outline_keeps_within_its_tolerance_of_the_picture() {
    let (picture, drawn) = (pixels("logo.png"), reference("logo-picture.ref"));
    let mut sizes = Vec::new();
    // In pixels, the default first.
    for (tolerance, stated) in [(0.5, false), (0.1, true), (1.0, true), (2.0, true)] {
        let how = Trace {
            tolerance: stated.then_some(Nm((tolerance * PIXEL) as i64)),
            ..OUTLINE
        };
        let traced = traced("logo.png", &how);
        let shape = traced.painted().unwrap().shape().unwrap();
        let ours = rings(&shape);
        assert_eq!(ours.len(), drawn.len(), "every shape and hole, at {tolerance}");
        let wrong = wrong_by(&ours, &picture);
        assert!(wrong <= tolerance, "{wrong} at {tolerance}");
        // The edge in the picture itself is less than a pixel from what was drawn, most at the points of the bolt.
        let (there, back) = (deviation(&drawn, &ours), deviation(&ours, &drawn));
        assert!(there <= tolerance + 1.0, "{there} at {tolerance}");
        assert!(back <= tolerance + 0.5, "{back} at {tolerance}");
        // The area of the outlines is the same whichever way it is asked for.
        assert_eq!(traced.closed().unwrap().shape().unwrap(), shape);
        sizes.push(ours.iter().map(Vec::len).sum::<usize>());
    }
    assert!(sizes[0] < 300, "{sizes:?}");
}

#[test]
fn a_photograph_or_a_white_logo_gives_the_same_outline() {
    let drawn = reference("logo-picture.ref");
    let white = Trace {
        invert: true,
        ..OUTLINE
    };
    // The last is held on its side: narrower than high in the file.
    for (name, how) in [
        ("logo.jpg", OUTLINE),
        ("logo-white.png", white),
        ("logo-turned.jpg", OUTLINE),
    ] {
        let ours = rings(&traced(name, &how).painted().unwrap().shape().unwrap());
        assert_eq!(ours.len(), drawn.len(), "{name}");
        let (there, back) = (deviation(&drawn, &ours), deviation(&ours, &drawn));
        assert!(there <= 1.5 && back <= 1.0, "{name}: {there} {back}");
    }
}

#[test]
fn a_centre_line_keeps_a_pixel_more_and_knows_its_width() {
    let drawn = reference("strokes.ref");
    let how = Trace {
        mode: TraceMode::Centerline,
        ..OUTLINE
    };
    let drawing = trace(&fixture("strokes.png"), &how).unwrap();
    let ours = drawing.marks.iter().map(|mark| {
        let path = &mark.paths[0];
        let mut points = vec![path.start];
        points.extend(path.steps.iter().map(Step::end));
        points.extend(path.closed.then_some(path.start));
        (points, mark.pen.unwrap().width)
    });
    let ours: Vec<(Vec<P>, f64)> = ours.collect();
    let lines: Vec<Vec<P>> = ours.iter().map(|(line, _)| line.clone()).collect();
    let (there, back) = (deviation(&drawn, &lines), deviation(&lines, &drawn));
    assert!(back <= 2.0, "{back}");
    // The middle of a stroke cuts its corners by up to half its width; the widest with one is five pixels wide.
    assert!(there <= 3.0, "{there}");
    // The widths that were drawn, each by its line.
    for (line, width) in drawn.iter().zip([9.0, 6.0, 5.0, 3.0, 8.0, 4.0]) {
        let line = std::slice::from_ref(line);
        // Where two meet, the end of one is pulled towards the other.
        let is_on = |l: &[P]| l.iter().filter(|p| gap(**p, line) < 1.5).count() * 2 > l.len();
        let near = ours.iter().filter(|(l, _)| is_on(l));
        let widths: Vec<f64> = near.map(|(_, w)| *w).collect();
        let is_close = |w: &f64| (w - width).abs() <= 1.0;
        assert!(widths.iter().any(is_close), "{width}: {widths:?}");
    }
    // Drawn with these widths it is the picture again.
    let painted = traced("strokes.png", &how).painted().unwrap().shape().unwrap();
    let wrong = wrong_by(&rings(&painted), &pixels("strokes.png"));
    assert!(wrong <= 2.5, "{wrong}");
}

#[test]
fn a_halftone_is_as_dark_as_the_picture() {
    use std::f64::consts::PI;
    let (pitch, smallest) = (4.0, 0.5);
    let how = halftone((pitch * PIXEL) as i64, (smallest * PIXEL) as i64, 45);
    let picture = pixels("photo.png");
    let shape = traced("photo.png", &how).painted().unwrap().shape().unwrap();
    let dots = rings(&shape).into_iter().map(|ring| {
        let n = (ring.len() - 1) as f64;
        let sum = |of: fn(&P) -> f64| ring[1..].iter().map(of).sum::<f64>() / n;
        let twice = ring.windows(2).map(|w| w[0].0 * w[1].1 - w[0].1 * w[1].0);
        ((sum(|p| p.0), sum(|p| p.1)), twice.sum::<f64>() / 2.0)
    });
    let dots: Vec<(P, f64)> = dots.collect();
    assert!(dots.len() > 4000, "{}", dots.len());
    // Black is a dot that leaves the smallest gap to the next.
    let largest = PI / 4.0 * (pitch - smallest) * (pitch - smallest);
    let black = largest / (pitch * pitch);
    let mut worst: f64 = 0.0;
    let field = 40;
    for left in (0..WIDTH).step_by(field) {
        for bottom in (0..HEIGHT).step_by(field) {
            let inside = |(x, y): P| {
                let (l, b, f) = (left as f64, bottom as f64, field as f64);
                (l..l + f).contains(&x) && (b..b + f).contains(&y)
            };
            let ink = dots.iter().filter(|(c, _)| inside(*c)).map(|(_, a)| a);
            let grey = picture.iter().enumerate().filter(|(i, _)| inside(middle(*i)));
            let dark = grey.map(|(_, g)| f64::from(255 - g) / 255.0);
            let area = (field * field) as f64;
            worst = worst.max((ink.sum::<f64>() - dark.sum::<f64>() * black).abs() / area);
        }
    }
    assert!(worst < 0.04, "{worst}");
    let least = PI / 4.0 * smallest * smallest;
    let is_made = |area: f64| area > least * 0.98 && area <= largest * 1.001;
    assert!(dots.iter().all(|(_, area)| is_made(*area)));
}

/// FNV-1a over every coordinate.
fn digest(name: &str, how: &Trace) -> String {
    let drawn = traced(name, how);
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for curve in drawn.curves() {
        for p in curve.flatten().unwrap() {
            for byte in p.x.0.to_le_bytes().into_iter().chain(p.y.0.to_le_bytes()) {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    format!("{hash:016x}")
}

#[test]
fn the_curves_are_the_same_on_every_machine() {
    let centerline = Trace {
        mode: TraceMode::Centerline,
        ..OUTLINE
    };
    let got = [
        digest("logo.png", &OUTLINE),
        digest("logo.jpg", &OUTLINE),
        digest("strokes.png", &centerline),
        digest("logo.jpg", &halftone(500_000, 160_000, 30)),
    ];
    let want = [
        "719ac397b9a69bdf",
        "703021b0e76f71ea",
        "8ae84925ca033080",
        "fa6591c0561f100c",
    ];
    assert_eq!(got, want);
}

#[test]
fn a_damaged_picture_is_an_error_and_no_fault() {
    let say = |e: DrawingError| e.message();
    for name in ["logo.png", "logo.jpg", "logo-turned.jpg"] {
        let whole = fixture(name);
        for cut in [3, 8, 30, 200, whole.len() / 2] {
            let _ = trace(&whole[..cut], &OUTLINE);
        }
        // Bytes changed all over the file.
        let mut state = 1u64;
        for _ in 0..40 {
            let mut bytes = whole.clone();
            for _ in 0..4 {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let at = (state >> 33) as usize % bytes.len();
                bytes[at] = (state >> 24) as u8;
            }
            let _ = trace(&bytes, &OUTLINE);
        }
    }
    let said = |bytes: &[u8], how: &Trace| trace(bytes, how).map_err(say).unwrap_err();
    assert_eq!(said(b"GIF89a", &OUTLINE), "this is neither a PNG nor a JPEG file");
    let logo = fixture("logo.png");
    let blank = Trace {
        threshold: 0.0,
        ..OUTLINE
    };
    assert_eq!(
        said(&logo, &blank),
        "nothing in the picture is darker than the threshold"
    );
    assert_eq!(
        said(&logo, &halftone(10_000, 5_000, 0)),
        "the halftone has more than 50000 dots; make its pitch larger"
    );
}
