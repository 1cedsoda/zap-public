//! A STEP file on the pads of a part ([`zap_protocol::Query::Model`]): which placements fit it. Reading the file and
//! importing it take a CAD kernel and seconds, so the editor makes a [`FitJob`] that the adapter runs elsewhere and hands
//! back as [`crate::editor::Input::Fitted`].

use std::sync::Arc;

use zap_base::num::Nm;
use zap_base::world::ContentHash;
use zap_build::{Build, ModelSource};
use zap_geom::board::Board;
use zap_geom::cad::align::{Aligned, SeatRule, Up, by_pins, by_seating_plane};
use zap_geom::cad::{Model, PlacedModel, Pose};
use zap_geom::footprint::Footprint;
use zap_model::Path;
use zap_protocol::RequestId;
use zap_protocol::query::{ModelInfo, ModelPins, ModelPlacement, ModelShape};

use crate::editor::{ClientId, codes};

/// What there is to find out, to run anywhere.
#[derive(Clone, Debug)]
pub struct FitJob {
    client: ClientId,
    id: RequestId,
    question: ModelQuestion,
    /// The design whose board says where the part is, while nobody has laid that board out.
    unplaced: Option<Arc<Build>>,
}

/// [`zap_protocol::Query::Model`] about one design, without the content of the file.
#[derive(Clone, Debug)]
pub struct ModelQuestion {
    /// The STEP file, project-relative.
    path: String,
    on: Option<Part>,
    with_shape: bool,
    source: Arc<dyn ModelSource>,
}

/// The part the model is for.
#[derive(Clone, Debug)]
struct Part {
    path: Path,
    footprint: Arc<Footprint>,
    /// From the frame of the footprint to that of the board; `None` while the part has no place.
    pose: Option<Pose>,
}

/// The answer of a [`FitJob`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FitDone {
    pub(super) client: ClientId,
    pub(super) id: RequestId,
    /// Else a code and a message for people.
    pub(super) result: Result<Box<ModelInfo>, (String, String)>,
}

// A job is made for one request.
impl PartialEq for FitJob {
    fn eq(&self, other: &FitJob) -> bool {
        (self.client, self.id) == (other.client, other.id) && self.path() == other.path()
    }
}

impl Eq for FitJob {}

impl FitJob {
    pub(super) fn new(
        (client, id): (ClientId, RequestId),
        question: ModelQuestion,
        unplaced: Option<Arc<Build>>,
    ) -> FitJob {
        FitJob {
            client,
            id,
            question,
            unplaced,
        }
    }

    /// The file to read, project-relative.
    pub fn path(&self) -> &str {
        &self.question.path
    }

    /// The answer when the job could not run.
    pub fn failed(&self, code: &str, why: String) -> FitDone {
        self.done(Err((code.to_owned(), why)))
    }

    fn done(&self, result: Result<Box<ModelInfo>, (String, String)>) -> FitDone {
        FitDone {
            client: self.client,
            id: self.id,
            result,
        }
    }

    /// Imports the file, slow the first time, and looks for the placements that fit it. Lays the board out if nobody
    /// has yet.
    pub fn run(&self, step: &[u8]) -> FitDone {
        self.done(match &self.unplaced {
            Some(build) => self.question.clone().on_board(&build.layout().board).answer(step),
            None => self.question.answer(step),
        })
    }
}

impl ModelQuestion {
    /// Asks about the file `path`, and with `on` for the part of `build` that it is the body of. Fails with a code and
    /// a message for people.
    pub fn new(
        build: &Build,
        path: String,
        on: Option<&str>,
        with_shape: bool,
        source: Arc<dyn ModelSource>,
    ) -> Result<ModelQuestion, (&'static str, String)> {
        let design = &build.elaborated().design;
        let part = |name: &str| {
            let path = Path::parse(name).filter(|p| design.is_on_board(p));
            let path =
                path.ok_or_else(|| (codes::UNKNOWN_PATH, format!("the board has no part `{name}`")))?;
            let footprints = &build.setup().footprints;
            Ok(Part {
                footprint: zap_geom::board::footprint::resolve(design, &path, footprints).footprint,
                path,
                pose: None,
            })
        };
        Ok(ModelQuestion {
            path,
            on: on.map(part).transpose()?,
            with_shape,
            source,
        })
    }

    /// The same question with the place of the part on `board`.
    #[must_use]
    pub fn on_board(mut self, board: &Board) -> ModelQuestion {
        if let Some(on) = &mut self.on {
            let place = board.placements.world(&on.path);
            on.pose = place.map(|p| p.pose(board.stackup.thickness()));
        }
        self
    }

    /// The answer for the content of the file, else a code and a message for people.
    pub fn answer(&self, step: &[u8]) -> Result<Box<ModelInfo>, (String, String)> {
        let imported = self.source.import(ContentHash::of(step), step);
        let (source, model) = imported.map_err(|e| {
            (
                e.code().to_owned(),
                format!("`{}`: {e} {}", self.path, e.detail()),
            )
        })?;
        Ok(Box::new(self.info(source, &model)))
    }

    fn info(&self, source: ContentHash, model: &Arc<Model>) -> ModelInfo {
        let fit = self.on.as_ref().and_then(|on| by_pins(model, &on.footprint.pads));
        let sides = Up::ALL.into_iter().filter_map(|up| by_seating_plane(model, up));
        let sides: Vec<Aligned> = sides.collect();
        let (poses, pins) = match (fit, &self.on) {
            (Some(fit), Some(on)) => {
                let pins = ModelPins {
                    footprint: on.footprint.name.clone(),
                    matched: count(fit.matched),
                    pads: count(fit.pads),
                    extra: count(fit.extra),
                };
                let first = std::iter::once(fit.aligned.pose);
                (first.chain(fit.alternatives).collect(), Some(pins))
            }
            // Nothing says which side is up: each one is a choice.
            _ => (sides.iter().map(|a| a.pose).collect::<Vec<Pose>>(), None),
        };
        let seat = |pose: &Pose| {
            let side = sides.iter().find(|a| a.pose.rot[..2] == pose.rot[..2]);
            match side.map(|a| a.seat.rule) {
                Some(SeatRule::Contacts) => "contacts",
                Some(SeatRule::Housing) => "housing",
                _ => "lowest point",
            }
        };
        let part = self.on.as_ref().and_then(|on| on.pose);
        let placements = poses.iter().map(|pose| {
            let bounds = PlacedModel::new(source, Arc::clone(model), *pose).map(|m| m.bounds());
            ModelPlacement {
                at_nm: pose.at.map(|v| v.0),
                rot_udeg: pose.rot.map(|a| a.0),
                size_nm: bounds.map_or([0; 3], |(min, max)| core::array::from_fn(|k| max[k].0 - min[k].0)),
                rests_on: seat(pose).to_owned(),
                on_board: part.map(|part| {
                    let world = pose.then(&part);
                    (world.at.map(|v| v.0), world.rot.map(|a| a.0))
                }),
            }
        });
        ModelInfo {
            path: self.path.clone(),
            parts: count(model.parts.len()),
            triangles: count(model.triangles()),
            units: model.units.clone(),
            notes: model.notes.clone(),
            pins,
            placements: placements.collect(),
            shapes: if self.with_shape {
                shapes(model)
            } else {
                Vec::new()
            },
        }
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn shapes(model: &Model) -> Vec<ModelShape> {
    let micrometres = |v: Nm| i32::try_from(v.0 / 1000).unwrap_or(if v.0 < 0 { i32::MIN } else { i32::MAX });
    let shape = |part: &zap_geom::cad::ModelPart| ModelShape {
        color: part.color,
        positions_um: part.positions.iter().map(|p| p.map(micrometres)).collect(),
        indices: part.indices.clone(),
    };
    model.parts.iter().map(shape).collect()
}
