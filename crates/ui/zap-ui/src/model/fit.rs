//! A STEP file tried on a part of the board: which files there are, what a placement is called, and the shape in the
//! 3D scene in place of the part's body until someone takes it.

use std::rc::Rc;

use gpui::SharedString;
use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm};
use zap_protocol::SceneSnapshot;
use zap_protocol::query::{ModelInfo, ModelPlacement};
use zap_protocol::registry::Args;
use zap_scene::{Body, Mesh, MeshId, OrbitCamera, Scene, Transform3};

use super::{orbit, overlay};

/// How many files the picker lists; the search narrows them.
pub const SHOWN: usize = 6;

/// The color of a solid whose file states none.
const PLAIN: Rgba = Rgba::opaque(150, 152, 156);

/// A model on a part, not yet stated in the design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fit {
    /// The design path of the part.
    pub part: String,
    pub info: Rc<ModelInfo>,
    /// Which of the placements is shown.
    pub choice: usize,
}

/// The STEP files among `documents` whose path contains every word of `query`.
pub fn files<'a>(documents: impl IntoIterator<Item = &'a String>, query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    let is_step = |path: &str| path.ends_with(".step") || path.ends_with(".stp");
    let matches = |path: &&String| {
        let path = path.to_lowercase();
        is_step(&path) && query.split_whitespace().all(|word| path.contains(word))
    };
    documents.into_iter().filter(matches).cloned().collect()
}

impl Fit {
    pub fn placement(&self) -> Option<&ModelPlacement> {
        self.info.placements.get(self.choice)
    }

    /// The same model `step` placements further, around the end.
    #[must_use]
    pub fn turned(&self, step: isize) -> Fit {
        let of = isize::try_from(self.info.placements.len())
            .unwrap_or(isize::MAX)
            .max(1);
        let at = isize::try_from(self.choice)
            .unwrap_or(0)
            .saturating_add(step)
            .rem_euclid(of);
        Fit {
            choice: at.unsigned_abs(),
            ..self.clone()
        }
    }

    /// `Placement 1 of 2`.
    pub fn title(&self) -> SharedString {
        let (at, of) = (self.choice.saturating_add(1), self.info.placements.len());
        t!("fit-placement", at = at, of = of)
    }

    /// Why this placement: the pads it meets, what it rests on, its size.
    pub fn reasons(&self) -> Vec<SharedString> {
        let pads = match &self.info.pins {
            Some(pins) if pins.extra > 0 => t!(
                "fit-pins-extra",
                matched = pins.matched,
                pads = pins.pads,
                footprint = pins.footprint.clone(),
                extra = pins.extra
            ),
            Some(pins) => t!(
                "fit-pins",
                matched = pins.matched,
                pads = pins.pads,
                footprint = pins.footprint.clone()
            ),
            None => t!("fit-no-pins"),
        };
        let mut out = vec![pads];
        if let Some(p) = self.placement() {
            let [x, y, z] = p.size_nm.map(mm);
            out.push(t!(
                "fit-seat",
                on = rests_on(&p.rests_on),
                size = format!("{x} × {y} × {z} mm")
            ));
            let [a, b, c] = p.rot_udeg.map(|v| short(v as f64 / 1e6));
            let [x, y, z] = p.at_nm.map(mm);
            out.push(t!(
                "fit-pose",
                turn = format!("{a}°, {b}°, {c}°"),
                at = format!("{x}, {y}, {z} mm")
            ));
        }
        out.extend(self.info.notes.iter().map(|note| crate::i18n::said(note)));
        out
    }

    /// The arguments of `board.set_model` that state the model with this placement.
    pub fn arguments(&self) -> Option<Args> {
        let placement = self.placement()?;
        let triple = |values: [i64; 3]| values.map(millionths).join(" ").into();
        Some(Args::from([
            ("path".to_owned(), self.part.clone().into()),
            ("file".to_owned(), self.info.path.clone().into()),
            ("at".to_owned(), triple(placement.at_nm)),
            ("turn".to_owned(), triple(placement.rot_udeg)),
        ]))
    }

    /// Puts the model into `scene`, the board's, in place of the bodies of the part.
    pub fn show(&self, scene: &mut Scene, snapshot: &SceneSnapshot) {
        let Some((at, rot)) = self.placement().and_then(|p| p.on_board) else {
            return;
        };
        let part = overlay::picks_of(snapshot, std::slice::from_ref(&self.part));
        let mut before = scene.bodies.iter();
        let before = before.find(|b| b.pick.is_some_and(|p| part.contains(&p)));
        let (pick, source) = before.map_or((None, None), |b| (b.pick, b.source));
        scene.bodies.retain(|b| b.pick.is_none_or(|p| !part.contains(&p)));
        let transform = Transform3 {
            translation: at.map(Nm),
            rotation: rot.map(Angle),
        };
        let mut next = scene.meshes.keys().next_back().map_or(0, |id| id.0);
        for shape in &self.info.shapes {
            next = next.saturating_add(1);
            let mm = |v: i32| v as f32 / 1000.0;
            let mesh = Mesh {
                positions: shape.positions_um.iter().map(|p| p.map(mm)).collect(),
                indices: shape.indices.clone(),
                prism: None,
            };
            scene.meshes.insert(MeshId(next), mesh.into());
            scene.bodies.push(Body {
                mesh: MeshId(next),
                transform,
                color: shape.color.map_or(PLAIN, |[r, g, b, a]| Rgba { r, g, b, a }),
                visible: true,
                pick,
                source,
            });
        }
    }

    /// A camera close to the part.
    pub fn camera(&self, scene: &Scene, snapshot: &SceneSnapshot) -> OrbitCamera {
        let mut camera = orbit::fit(scene);
        let around = overlay::extent(scene, snapshot, std::slice::from_ref(&self.part));
        if let (Some((min, max)), Some(p)) = (around, self.placement()) {
            let [x, y, z] = p.size_nm;
            let span = [max.x.0 - min.x.0, max.y.0 - min.y.0, x, y, z]
                .into_iter()
                .max()
                .unwrap_or(0);
            camera.target = [
                Nm(min.x.0 / 2 + max.x.0 / 2),
                Nm(min.y.0 / 2 + max.y.0 / 2),
                Nm(z / 2),
            ];
            camera.distance = Nm(span.max(1_000_000).saturating_mul(3));
        }
        camera
    }
}

/// The server's word for the side of the model that lies on the board.
fn rests_on(word: &str) -> SharedString {
    match word {
        "contacts" => t!("fit-on-contacts"),
        "housing" => t!("fit-on-housing"),
        "lowest point" => t!("fit-on-lowest"),
        other => other.to_owned().into(),
    }
}
/// All six decimals of a value in millionths (nm as mm, µ° as degrees): the command reads back the same value.
fn millionths(value: i64) -> String {
    let (sign, size) = (if value < 0 { "-" } else { "" }, value.unsigned_abs());
    format!("{sign}{}.{:06}", size / 1_000_000, size % 1_000_000)
}
fn mm(nm: i64) -> String {
    short(nm as f64 / 1e6)
}

/// Two decimals at most.
fn short(value: f64) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}
