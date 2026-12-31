#![allow(clippy::print_stderr)]
//! What one move of the pointer costs while parts are dragged over a board of 5,000 parts and 50,000 segments: the scene,
//! the geometry for the GPU and the picture (ignored: a measurement, run by hand with
//! `cargo gc nextest run -p zap --release --run-ignored only --test it --no-capture drag_perf::`). It needs an adapter;
//! on a machine without a GPU the picture is drawn in software, which is why it is told apart. With `ZAP_PERF_WRITE=<dir>`
//! the project is written there as well.

use std::time::Instant;

use zap_base::num::{Angle, Nm, Point2};
use zap_lang::project::stdlib::embedded;
use zap_protocol::{ClientMessage, Hello, Request, RequestId, Role, Subscription, ViewKey};
use zap_scene::render::{Renderer, Viewport};
use zap_scene::{Camera, OrbitCamera, PlanCamera, Projection};
use zap_session::editor::{ClientId, Editor, Input, ProjectFiles};
use zap_session::rights::Authority;
use zap_test::designs::{Shape, routed};

const MANIFEST: &str =
    "default_context = \"Made\"\n[package]\nname = \"bench\"\nversion = \"0.1.0\"\nmain = \"main.zap\"\n";
/// A fab, whose clearance the drag shows.
const CONTEXT: &str = "use std::fab::JlcpcbStandard2L\nuse ./main::Main\n
context Made {\n  root: Main()\n  target: JlcpcbStandard2L\n}\n";
const MOVES: i64 = 40;

fn open() -> Editor {
    let design = routed(&Shape {
        blocks: 132,
        files: 16,
        channels: 8,
    });
    let mut files = design.files;
    files.push(("zap.toml".to_owned(), MANIFEST.to_owned()));
    files.push(("contexts.zap".to_owned(), CONTEXT.to_owned()));
    // For a look at the board in the running program.
    if let Ok(dir) = std::env::var("ZAP_PERF_WRITE") {
        for (path, text) in &files {
            std::fs::write(std::path::Path::new(&dir).join(path), text).unwrap();
        }
    }
    let mut editor = Editor::open(ProjectFiles {
        name: "bench".to_owned(),
        root: design.root.to_owned(),
        files,
        std: embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    let client = ClientId(1);
    editor.handle(Input::Connect(client, Authority::Owner));
    let requests = [
        Request::Hello(Hello::new("bench", Role::Writer)),
        Request::Subscribe(Subscription::all(vec![ViewKey::Board])),
    ];
    for (id, request) in requests.into_iter().enumerate() {
        let id = RequestId(id as u64 + 1);
        editor.handle(Input::Message(client, ClientMessage { id, request }));
    }
    editor.settle();
    editor
}

/// Milliseconds: the median and the worst.
fn spread(mut all: Vec<f64>) -> String {
    all.sort_by(f64::total_cmp);
    format!(
        "{:>7.2} median {:>7.2} worst",
        all[all.len() / 2],
        all[all.len() - 1]
    )
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1e3
}

/// What a picture is drawn into.
fn picture(renderer: &Renderer, viewport: Viewport) -> wgpu::TextureView {
    let texture = renderer.device().create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: viewport.width,
            height: viewport.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: renderer.format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

#[test]
#[ignore = "measurement; needs a GPU adapter"]
fn drag_perf_of_a_routed_board() {
    let editor = open();
    let snapshot = editor.scene(&ViewKey::Board).unwrap();
    assert!(snapshot.header.clearance.is_some(), "the fab names a clearance");
    let viewport = Viewport::new(1920, 1080);
    let mm = |x: i64, y: i64| Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000));
    // A part beside the tracks, one between them, and a module of three; where they lie follows from the design.
    let parts = [
        ("r_sda", mm(15, 5)),
        ("g60.chan[\"c3\"].r", mm(222, 219)),
        ("g60.chan[\"c3\"]", mm(222, 219)),
    ];
    for (path, center) in parts {
        // The whole board, and 48 mm of it.
        for (view, nm_per_pixel) in [("board", 500_000), ("near", 25_000)] {
            let camera = Camera::Plan(PlanCamera::new(center, Nm(nm_per_pixel)));
            let mut renderer = pollster::block_on(Renderer::headless()).unwrap();
            let mut scene = snapshot.to_scene();
            renderer.prepare(&scene).unwrap();
            let clock = Instant::now();
            let mut preview = snapshot.drag(&mut scene, &[path]);
            let lifted = ms(clock);
            let around = renderer.prepare(&scene).unwrap().items;
            let start = ms(clock);
            assert!(!preview.lifted().is_empty(), "{path} is on the board");
            let [mut moved, mut prepared, mut recorded, mut drawn] = [const { Vec::new() }; 4];
            let target = picture(&renderer, viewport);
            let (mut made, mut numbered) = (0, 0);
            for n in 1..=MOVES {
                let clock = Instant::now();
                preview.move_to(&mut scene, (Nm(n * 125_000), Nm(n * 60_000)));
                moved.push(ms(clock));
                let clock = Instant::now();
                let done = renderer.prepare(&scene).unwrap();
                (made, numbered) = (done.made.max(made), numbered + usize::from(done.is_numbered_anew));
                prepared.push(ms(clock));
                let clock = Instant::now();
                let mut encoder = renderer.device().create_command_encoder(&Default::default());
                renderer
                    .encode_into(&mut encoder, &camera, &target, viewport)
                    .unwrap();
                drop(encoder.finish());
                recorded.push(ms(clock));
                let clock = Instant::now();
                pollster::block_on(renderer.render_image(&camera, viewport)).unwrap();
                drawn.push(ms(clock));
            }
            eprintln!(
                "--- {path}, {view}: start {start:.1} ms, of which lifting {lifted:.1}; {around} items made"
            );
            eprintln!(
                "{} items, {:.1} pairs of copper a move, at most {made} layers made, picks numbered {numbered} times",
                preview.lifted().len(),
                preview.compared() as f64 / MOVES as f64
            );
            eprintln!("move    ms {}", spread(moved));
            eprintln!("prepare ms {}", spread(prepared));
            eprintln!("record  ms {}", spread(recorded));
            eprintln!("picture ms {}", spread(drawn));
        }
    }
}

/// The board in 3D, on a device that takes 256 MB in one buffer: its copper has more.
#[test]
#[ignore = "needs a GPU adapter and the time of a release build"]
fn drag_perf_board_is_drawn_in_3d() {
    let mut scene = open().scene(&ViewKey::Board).unwrap().to_scene();
    // Bodies only, so that what is seen comes from the meshes.
    scene.layers.clear();
    let triangles = |m: &zap_scene::Mesh| m.whole().indices.len() as u64 * 24;
    let largest = scene.meshes.values().map(|m| triangles(m)).max().unwrap();
    let mut renderer = pollster::block_on(Renderer::headless()).unwrap();
    let limit = renderer.device().limits().max_buffer_size;
    eprintln!("largest mesh {largest} bytes, a buffer takes {limit}");
    assert!(largest > limit, "the design shows nothing");
    renderer.prepare(&scene).unwrap();
    let camera = Camera::Orbit(OrbitCamera {
        target: [Nm(222_000_000), Nm(219_000_000), Nm(0)],
        distance: Nm(400_000_000),
        azimuth: Angle::RIGHT,
        elevation: Angle::RIGHT,
        projection: Projection::Orthographic,
    });
    let clock = Instant::now();
    let image = pollster::block_on(renderer.render_image(&camera, Viewport::new(960, 540))).unwrap();
    eprintln!("first picture in 3D {:.0} ms", ms(clock));
    let background = image.pixel(0, 0);
    let drawn = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| Some(**p) != background);
    assert!(drawn.count() > 960 * 540 / 10);
}
