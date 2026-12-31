// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
// A measurement prints what it measured.
#![allow(clippy::print_stderr)]
//! Where the board view's time goes on the sensor node (ignored: a measurement, run by hand with
//! `cargo nextest run -p zap_session::editor --run-ignored only --release board_perf`).

use std::path::Path;
use std::time::{Duration, Instant};

use zap_geom::board::measure::Measured as _;
use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::{Apply, ClientMessage, Hello, Request, RequestId, Role, Subscription, ViewKey};
use zap_session::editor::{ClientId, Editor, Input, ProjectFiles};
use zap_session::rights::Authority;

fn read_dir(dir: &Path, prefix: &str, out: &mut Vec<(String, String)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_str().unwrap().to_owned();
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if e.file_type().unwrap().is_dir() {
            if name == "src" || prefix.starts_with("src") {
                read_dir(&e.path(), &rel, out);
            }
        } else if name.ends_with(".zap") || name == "zap.toml" {
            out.push((rel, std::fs::read_to_string(e.path()).unwrap()));
        }
    }
}

fn project(name: &str) -> ProjectFiles {
    // ZAP_PERF_DIR measures another project (a generated one, `cargo bench -p zap --bench phases -- --write`), ZAP_PERF_PART the part.
    let dir = std::env::var("ZAP_PERF_DIR").map_or_else(
        |_| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../examples")
                .join(name)
        },
        std::path::PathBuf::from,
    );
    let mut files = Vec::new();
    read_dir(&dir, "", &mut files);
    ProjectFiles {
        name: name.to_owned(),
        root: "src/main.zap".to_owned(),
        files,
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    }
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

#[test]
#[ignore = "measurement"]
fn board_perf() {
    let mut editor = Editor::open(project("sensor-node")).unwrap();
    let w = ClientId(1);
    editor.handle(Input::Connect(w, Authority::Owner));
    let mut next = 0;
    let mut send = |editor: &mut Editor, request: Request| {
        next += 1;
        editor.handle(Input::Message(
            w,
            ClientMessage {
                id: RequestId(next),
                request,
            },
        ))
    };
    send(&mut editor, Request::Hello(Hello::new("bench", Role::Writer)));
    send(
        &mut editor,
        Request::Subscribe(Subscription::all(vec![ViewKey::Board])),
    );
    let board = editor.scene(&ViewKey::Board).unwrap();
    let part = std::env::var("ZAP_PERF_PART").unwrap_or_else(|_| "c_core".to_owned());
    let object = board.objects.iter().find(|o| o.path == part).unwrap().clone();
    let (mut times, mut settles) = (Vec::new(), Vec::new());
    for i in 1..=10 {
        let t = Instant::now();
        send(
            &mut editor,
            Request::Apply(Apply::new(vec![Operation::SetPlacement {
                instance: ObjectPath::parse(&format!("Main.{part}")),
                x_nm: object.at.x.0 + i * 100_000,
                y_nm: object.at.y.0,
                rot_udeg: object.rotation.0,
                side: if object.bottom { Side::Bottom } else { Side::Top },
                locked: object.locked,
            }])),
        );
        times.push(t.elapsed());
        let t = Instant::now();
        editor.settle();
        settles.push(t.elapsed());
    }
    eprintln!(
        "drag c_core (new place each time): edit {:?}, settle {:?}",
        median(times),
        median(settles)
    );
    let (mut times, mut settles) = (Vec::new(), Vec::new());
    for i in 1..=10 {
        let t = Instant::now();
        send(
            &mut editor,
            Request::Apply(Apply::new(vec![Operation::SetArgument {
                instance: ObjectPath::parse("Main.r_cc1"),
                param: "value".to_owned(),
                value_text: format!("{}kΩ ± 1%", 4 + i),
            }])),
        );
        times.push(t.elapsed());
        let t = Instant::now();
        editor.settle();
        settles.push(t.elapsed());
    }
    eprintln!(
        "value edit r_cc1 (new value each time): edit {:?}, settle {:?}",
        median(times),
        median(settles)
    );

    let mut both = Editor::open(project("sensor-node")).unwrap();
    both.handle(Input::Connect(w, Authority::Owner));
    let mut times = Vec::new();
    let mut bytes = Vec::new();
    for (k, request) in [
        Request::Hello(Hello::new("both", Role::Writer)),
        Request::Subscribe(Subscription::all(vec![ViewKey::root_sheet(), ViewKey::Board])),
    ]
    .into_iter()
    .chain((1..=20).map(|i| {
        Request::Apply(Apply::new(vec![Operation::SetPlacement {
            instance: ObjectPath::parse(&format!("Main.{part}")),
            x_nm: object.at.x.0 + (i % 2) * 100_000,
            y_nm: object.at.y.0,
            rot_udeg: object.rotation.0,
            side: if object.bottom { Side::Bottom } else { Side::Top },
            locked: object.locked,
        }]))
    }))
    .enumerate()
    {
        let t = Instant::now();
        let out = both.handle(Input::Message(
            w,
            ClientMessage {
                id: RequestId(500 + k as u64),
                request,
            },
        ));
        if k >= 2 {
            times.push(t.elapsed());
            let t = Instant::now();
            let n: usize = out
                .iter()
                .map(|o| match o {
                    zap_session::editor::Output::Send(_, m) => serde_json::to_string(m).unwrap().len(),
                    _ => 0,
                })
                .sum();
            bytes.push((n, t.elapsed()));
        }
    }
    eprintln!(
        "back and forth, schematic and board subscribed: edit {:?}",
        median(times)
    );
    eprintln!("  json bytes and encode time per edit: {:?}", &bytes[..4]);
    let mut bare = Editor::open(project("sensor-node")).unwrap();
    bare.handle(Input::Connect(w, Authority::Owner));
    let mut next = 1000;
    let mut times = Vec::new();
    for (k, request) in [
        Request::Hello(Hello::new("bare", Role::Writer)),
        Request::Subscribe(Subscription::all(vec![])),
    ]
    .into_iter()
    .chain((1..=10).map(|i| {
        Request::Apply(Apply::new(vec![Operation::SetArgument {
            instance: ObjectPath::parse("Main.r_cc1"),
            param: "value".to_owned(),
            value_text: format!("{}kΩ ± 1%", 4 + i),
        }]))
    }))
    .enumerate()
    {
        next += 1;
        let t = Instant::now();
        bare.handle(Input::Message(
            w,
            ClientMessage {
                id: RequestId(next),
                request,
            },
        ));
        if k >= 2 {
            times.push(t.elapsed());
        }
    }
    eprintln!("value edit r_cc1 without views: {:?}", median(times));
    let e = editor.elaborated().unwrap();
    let design = &e.design;
    let phase = |name: &str, f: &mut dyn FnMut()| {
        let mut ts = Vec::new();
        for _ in 0..5 {
            let t = Instant::now();
            f();
            ts.push(t.elapsed());
        }
        eprintln!("{name:30} {:?}", median(ts));
    };
    let footprints = zap_geom::board::Footprints::default();
    phase("a new build to its board scene", &mut || {
        let warm = editor.build().unwrap();
        let cold = zap_build::Build::new(warm.files().clone(), warm.root(), warm.options().clone());
        zap_session::editor::views::scene_of(&ViewKey::Board, Some(&cold));
    });
    phase("footprints default", &mut || {
        let _ = zap_geom::board::Footprints::default();
    });
    phase("place_options", &mut || {
        zap_solvers::board::affinity::place_options(design, &e.affinities, &footprints);
    });
    let options = zap_solvers::board::affinity::place_options(design, &e.affinities, &footprints);
    let placements = zap_geom::board::Placements::from_placed(&e.placements);
    phase("solve_layout", &mut || {
        zap_solvers::board::solve_layout(design, &placements, &e.layout, &footprints, None, &options);
    });
    let solved =
        zap_solvers::board::solve_layout(design, &placements, &e.layout, &footprints, None, &options);
    phase("solve_layout warm", &mut || {
        zap_solvers::board::solve_layout(
            design,
            &placements,
            &e.layout,
            &footprints,
            Some(&solved.placements),
            &options,
        );
    });
    let setup = zap_solvers::board::BoardSetup::default();
    let laid = |layout: &zap_model::BoardLayout| {
        zap_solvers::board::layout_design(
            design,
            &e.placements,
            layout,
            &e.affinities,
            &setup,
            &mut zap_solvers::board::LayoutCache::default(),
            &zap_solvers::board::pinned::FromPins::none(),
        )
        .board
    };
    phase("layout_design", &mut || {
        laid(&e.layout);
    });
    let b = laid(&e.layout);
    let mut no_zones = e.layout.clone();
    no_zones.zones.clear();
    let mut bare = no_zones.clone();
    bare.tracks.clear();
    bare.bundles.clear();
    phase("layout_design no tracks/zones", &mut || {
        laid(&bare);
    });
    phase("layout_design no zones", &mut || {
        laid(&no_zones);
    });
    phase("build_scene", &mut || {
        zap_scene::board::build_scene_with(design, &b, &footprints);
    });
    let view = zap_scene::board::build_scene_with(design, &b, &footprints);
    let mut nocopper = b.clone();
    nocopper.copper.clear();
    nocopper.vias.clear();
    phase("build_scene no copper", &mut || {
        zap_scene::board::build_scene_with(design, &nocopper, &footprints);
    });
    phase("key", &mut || {
        zap_geom::board::content::content_key(design);
        zap_geom::board::content::content_key(&e.placements);
        zap_geom::board::content::content_key(&e.layout);
    });
    phase("key design only", &mut || {
        zap_geom::board::content::content_key(design);
    });
    phase("preview_board", &mut || {
        zap_solvers::board::preview_board(design, &e.placements, &e.layout, &setup, &b, &[]);
    });
    let mut scenes = zap_scene::board::SceneCache::default();
    let nets = zap_geom::schematic::DesignNets::new(design);
    let colors = zap_session::editor::views::net_colors(e, &nets);
    zap_scene::board::build_scene_cached(design, &b, &footprints, &colors, &mut scenes);
    phase("build_scene_cached warm", &mut || {
        zap_scene::board::build_scene_cached(design, &b, &footprints, &colors, &mut scenes);
    });
    phase("net colors and table", &mut || {
        let nets = zap_geom::schematic::DesignNets::new(design);
        let colors = zap_session::editor::views::net_colors(e, &nets);
        zap_session::editor::views::net_table(&nets, &colors);
    });
    let build = editor.build().unwrap();
    let shared = zap_session::editor::views::Shared::of(build);
    phase("board_snapshot warm", &mut || {
        zap_session::editor::views::board_snapshot(&ViewKey::Board, build, &b, &mut scenes, &shared);
    });
    phase("copper gaps", &mut || {
        zap_rules::drc::measure::Laid::new(design, &b, &e.layout, &footprints).spots(
            zap_geom::board::measure::Measure::CopperGaps {
                below: zap_geom::layers::fab::JLCPCB_STANDARD_2L.min_clearance,
            },
        );
    });
    phase("copper_joins", &mut || {
        zap_geom::board::joins::copper_joins(design, &b, &footprints);
    });
    phase("pad_copper", &mut || {
        zap_geom::board::zones::pad_copper(design, &b, &footprints);
    });
    phase("clone design", &mut || {
        let _ = design.clone();
    });
    phase("clone board", &mut || {
        let _ = b.clone();
    });
    phase("solve warm from own", &mut || {
        zap_solvers::board::solve_layout(
            design,
            &placements,
            &e.layout,
            &footprints,
            Some(&b.placements),
            &options,
        );
    });
    phase("affinity evaluate", &mut || {
        zap_geom::board::affinity::evaluate(design, &e.affinities, &b.placements, &footprints);
    });
    phase("snapshot new", &mut || {
        zap_protocol::scene::SceneSnapshot::new(ViewKey::Board, &view.scene, Vec::new(), Vec::new());
    });
    let snap = zap_protocol::scene::SceneSnapshot::new(ViewKey::Board, &view.scene, Vec::new(), Vec::new());
    phase("diff equal", &mut || {
        zap_protocol::scene::diff(&snap, &snap);
    });
    phase("netlist", &mut || {
        design.netlist();
    });
    let paths: Vec<_> = design.instances().keys().cloned().collect();
    phase("resolve all footprints", &mut || {
        for p in &paths {
            zap_geom::board::resolve(design, p, &footprints);
        }
    });
}
