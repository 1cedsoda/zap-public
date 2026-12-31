//! `zap model`: a STEP file as a part body. Without a project it says what is in the file and which placement puts
//! the plane it rests on onto the board; with `--on` it lays the model onto the pads of a part.

use std::collections::BTreeMap;
use std::io::Write;
use std::time::Duration;

use serde::Serialize;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, math};
use zap_geom::cad::align::{Aligned, SeatRule, by_pins, by_seating_plane};
use zap_geom::cad::{CadError, Pose};
use zap_geom::footprint::Body3d;
use zap_model::Path;
use zap_scene::board::Pick;
use zap_scene::{Camera, Scene};

use crate::cad::{Imported, Importer, Settings};
use crate::cli::Env;
use crate::cli::args::{Common, ModelArgs};
use crate::cli::commands::{open, write_file};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::{MessageFormat, write_all};
use crate::cli::view::{board_scene, render_png};

/// What the command prints with `--json`. Lengths are nanometers, angles microdegrees.
#[derive(Serialize)]
struct Summary<'a> {
    engine: &'a zap_geom::cad::EngineId,
    /// The key the model is cached by.
    source: String,
    units: &'a [String],
    parts: usize,
    triangles: usize,
    planes: usize,
    /// The size of the placed model along the axes of the footprint.
    size: [Nm; 3],
    up: &'static str,
    /// The height of the plane it rests on, along `up` in the file's coordinates.
    seat: Nm,
    rests_on: &'static str,
    pose: Placement,
    #[serde(skip_serializing_if = "Option::is_none")]
    pins: Option<Pins>,
    notes: &'a [String],
}

#[derive(Serialize)]
struct Placement {
    at: [Nm; 3],
    rot: [zap_base::num::Angle; 3],
}

impl From<Pose> for Placement {
    fn from(pose: Pose) -> Placement {
        Placement {
            at: pose.at,
            rot: pose.rot,
        }
    }
}

/// How the model lies on the pads.
#[derive(Serialize)]
struct Pins {
    footprint: String,
    matched: usize,
    pads: usize,
    extra: usize,
    alternatives: Vec<Placement>,
}

pub fn model(args: &ModelArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let path = env.resolve(Some(&args.file));
    let step = std::fs::read(&path).map_err(|e| CliError::at(&path, e))?;
    let mut settings = Settings::from_process();
    if let Some(program) = &args.occt {
        settings.engine = program.clone();
    }
    settings.timeout = Duration::from_secs(args.timeout);
    let part = match &args.on {
        Some(name) => {
            let project = project::open(env, args.project.as_deref())?;
            settings = settings.in_project(&project.dir);
            let Some(part) = Path::parse(name) else {
                return Err(CliError::instance(name.clone()));
            };
            Some((part, project))
        }
        None => None,
    };
    if let Some(dir) = &args.cache {
        settings.cache = Some(env.resolve(Some(dir)));
    }
    let imported = match Importer::new(&settings).import(&step) {
        Ok(imported) => imported,
        Err(e) => return refuse(&e, err),
    };

    let mut pins = None;
    let mut board = None;
    let aligned = match part {
        None => by_seating_plane(&imported.model, args.up),
        Some((part, project)) => {
            let run = open(project, env, None, crate::code::for_build([]))?;
            let e = run.build.elaborated();
            if !e.elaborated {
                let common = Common::for_path(args.project.clone());
                crate::cli::commands::report_beside(
                    &run.analysis().sources,
                    &run.analysis().diagnostics,
                    &common,
                    true,
                    out,
                    err,
                )?;
                return Ok(1);
            }
            if e.design.instance(&part).is_none() {
                return Err(CliError::instance(part.to_string()));
            }
            let footprints = &run.build.setup().footprints;
            let footprint = zap_geom::board::footprint::resolve(&e.design, &part, footprints).footprint;
            let Some(fit) = by_pins(&imported.model, &footprint.pads) else {
                write_all(
                    err,
                    &format!(
                        "error: no pin or contact of the model lies on a pad of `{part}` in any direction\n"
                    ),
                )?;
                return Ok(1);
            };
            let aligned = fit.aligned;
            pins = Some(Pins {
                footprint: footprint.name.clone(),
                matched: fit.matched,
                pads: fit.pads,
                extra: fit.extra,
                alternatives: fit.alternatives.into_iter().map(Placement::from).collect(),
            });
            if args.png.is_some()
                && let Some(placed) = imported.placed(aligned.pose)
            {
                let bodies = BTreeMap::from([(part.clone(), Body3d::imported(placed))]);
                let drawn = run.rebuilt(|options| options.bodies = bodies);
                let labels = drawn.labels(&Default::default()).unwrap_or_default();
                let (scene, _, _) = board_scene(&drawn, &labels);
                board = Some((part, scene));
            }
            Some(aligned)
        }
    };
    let Some(aligned) = aligned else {
        return refuse(&CadError::bad_output("the model has no vertex".to_owned()), err);
    };

    if let Some(file) = &args.mesh {
        let json = serde_json::to_string(&*imported.model).map_err(|e| CliError::json(e))?;
        write_file(&env.cwd.join(file), &json)?;
    }
    if let Some(file) = &args.png {
        let target = env.cwd.join(file);
        let (scene, camera) = match board {
            Some((part, scene)) => {
                let camera = look_at_part(&scene, &part, args.size);
                (scene, camera)
            }
            None => alone(&imported, aligned.pose, args.size),
        };
        render_png(&scene, &camera, args.size, &target)?;
    }
    let summary = summary(&imported, &aligned, pins);
    if args.json {
        let json = serde_json::to_string(&summary).map_err(|e| CliError::json(e))?;
        write_all(out, &format!("{json}\n"))?;
    } else {
        write_all(out, &text(&args.file.display().to_string(), &summary))?;
    }
    Ok(0)
}

fn refuse(e: &CadError, err: &mut dyn Write) -> Result<u8, CliError> {
    write_all(err, &format!("zap: {}: {e} {}\n", e.code(), e.detail()))?;
    Ok(2)
}

fn summary<'a>(imported: &'a Imported, aligned: &Aligned, pins: Option<Pins>) -> Summary<'a> {
    let model = &*imported.model;
    let size = imported.placed(aligned.pose).map_or([Nm::ZERO; 3], |p| {
        let (min, max) = p.bounds();
        core::array::from_fn(|k| Nm(max[k].0 - min[k].0))
    });
    Summary {
        engine: &model.engine,
        source: imported.source.to_string(),
        units: &model.units,
        parts: model.parts.len(),
        triangles: model.triangles(),
        planes: model.planes.len(),
        size,
        up: aligned.up.name(),
        seat: aligned.seat.height,
        rests_on: match aligned.seat.rule {
            SeatRule::Contacts => "contacts",
            SeatRule::Housing => "housing",
            SeatRule::Lowest => "lowest point",
        },
        pose: aligned.pose.into(),
        pins,
        notes: &model.notes,
    }
}

fn text(file: &str, s: &Summary<'_>) -> String {
    let mm = |v: &Nm| format!("{:.3}", v.to_mm_f64());
    let triple = |v: &[Nm; 3], by: &str| v.iter().map(mm).collect::<Vec<_>>().join(by);
    let pose = |p: &Placement| {
        let rot: Vec<String> = p.rot.iter().map(|a| (a.0 / 1_000_000).to_string()).collect();
        format!("at ({}) mm, rot ({}) deg", triple(&p.at, ", "), rot.join(", "))
    };
    let mut lines = vec![
        format!(
            "{file}: {} {}, {} parts, {} triangles, {} planar faces, drawn in {}",
            s.engine.name,
            s.engine.version,
            s.parts,
            s.triangles,
            s.planes,
            if s.units.is_empty() {
                "no stated unit".to_owned()
            } else {
                s.units.join(", ")
            }
        ),
        format!("size      {} mm", triple(&s.size, " x ")),
        format!("rests on  {}, {} up, at {} mm", s.rests_on, s.up, mm(&s.seat)),
        format!("placement {}", pose(&s.pose)),
    ];
    if let Some(pins) = &s.pins {
        lines.push(format!(
            "pads      {} of {} of {} covered, {} contacts beside them",
            pins.matched, pins.pads, pins.footprint, pins.extra
        ));
        lines.extend(pins.alternatives.iter().map(|p| format!("or        {}", pose(p))));
    }
    lines.extend(s.notes.iter().map(|n| format!("note: {n}")));
    lines.push(String::new());
    lines.join("\n")
}

/// The model alone, seen from the front right and above.
fn alone(imported: &Imported, pose: Pose, size: (u32, u32)) -> (Scene, Camera) {
    let Some(placed) = imported.placed(pose) else {
        return (
            Scene::default(),
            Camera::overview(Point2::ORIGIN, Point2::ORIGIN, size.0, size.1, true),
        );
    };
    let (min, max) = placed.bounds();
    let mut camera = Camera::overview(
        Point2::new(min[0], min[1]),
        Point2::new(max[0], max[1]),
        size.0,
        size.1,
        true,
    );
    if let Camera::Orbit(orbit) = &mut camera {
        let side = |k: usize| (max[k].0 - min[k].0) as f64;
        orbit.target[2] = min[2].midpoint(max[2]);
        // The sphere around the box fills a 30° field of view from twice its diameter.
        let diameter = math::sqrt(side(0) * side(0) + side(1) * side(1) + side(2) * side(2));
        orbit.distance = Nm(round_f64_to_i64(diameter * 2.0).unwrap_or(orbit.distance.0));
    }
    (zap_scene::board::model_scene(&placed), camera)
}

/// The board around a part: the box of what is drawn for it, three times as wide.
fn look_at_part(scene: &Scene, part: &Path, size: (u32, u32)) -> Camera {
    let pick = Pick::Instance(part.clone()).id();
    let mut only = scene.clone();
    for layer in only.layers.values_mut() {
        layer.visible = true;
        layer.items.retain(|item| item.pick == Some(pick));
    }
    let (a, b) = only.bounds_2d().or_else(|| scene.bounds_2d()).unwrap_or_default();
    let (w, h) = (b.x.0 - a.x.0, b.y.0 - a.y.0);
    Camera::overview(
        Point2::new(Nm(a.x.0 - w), Nm(a.y.0 - h)),
        Point2::new(Nm(b.x.0 + w), Nm(b.y.0 + h)),
        size.0,
        size.1,
        true,
    )
}

impl Common {
    /// The options of a command that only reads the project at `path`.
    fn for_path(path: Option<std::path::PathBuf>) -> Common {
        Common {
            path,
            context: None,
            message_format: MessageFormat::Human,
            deny_warnings: false,
            trust: Vec::new(),
        }
    }
}
