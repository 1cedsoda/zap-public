//! Several boards in one 3D view (spec section 14.4): each as it is drawn alone, where it stands, with what is beside them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::num::{Angle, Nm, Point2};
use zap_geom::board::{Board, Footprints};
use zap_geom::cad::Pose;
use zap_geom::footprint::Body3d;
use zap_geom::layers::{BoardRole, Stackup, Target};
use zap_geom::mech::FixtureBody;
use zap_geom::sketch::Polygon;
use zap_geom::stack::FoldState;
use zap_model::{Design, Path};

use crate::board::scene::{BACKGROUND, OUTLINE_WIDTH, transform3};
use crate::board::{BoardView, Pick, build_folded_scene, layer_id};
use crate::{
    Cap, HAlign, Item, Layer, LayerRole, MeshId, NetColors, PickId, Polyline, Scene, Source, Text, VAlign,
};

/// A board where it stands.
#[derive(Clone, Copy, Debug)]
pub struct Stand<'a> {
    pub path: &'a Path,
    pub pose: Pose,
    pub design: &'a Design,
    pub board: &'a Board,
    pub footprints: &'a Footprints,
    pub colors: &'a NetColors,
}

/// The bodies of the boards, their bends closed, and of what is `beside` them. The one layer has what each covers seen
/// from above: a view in 2D shows that, and a camera finds the device by it.
pub fn build_device_scene(boards: &[Stand<'_>], beside: &[(&Path, Pose, &Body3d)]) -> BoardView {
    let mut out = BoardView {
        scene: Scene::new(BACKGROUND),
        ..BoardView::default()
    };
    for b in boards {
        // With regions a board is drawn as bodies alone, the silkscreen too.
        let whole = Board {
            regions: b.board.stack(),
            ..b.board.clone()
        };
        let view = build_folded_scene(b.design, &whole, b.footprints, b.colors, &FoldState::Bent);
        out.diagnostics.extend(view.diagnostics.iter().cloned());
        take(&mut out, view, Some(b.path), &b.pose);
    }
    let nothing = Design::new();
    let colors = NetColors::default();
    for (path, pose, body) in beside {
        let board = Board::new(Polygon::new(Vec::new()), Stackup::default());
        let footprints = Footprints {
            fixtures: vec![FixtureBody {
                path: (*path).clone(),
                on: None,
                body: (*body).clone(),
            }],
            ..Footprints::default()
        };
        let view = build_folded_scene(&nothing, &board, &footprints, &colors, &FoldState::Flat);
        take(&mut out, view, None, pose);
    }
    let shown = boards
        .iter()
        .map(|b| b.path)
        .chain(beside.iter().map(|(path, ..)| *path));
    let shown = shown.map(|path| Pick::Instance(path.clone()).id());
    plan(&mut out, &shown.collect());
    out
}

/// Adds the bodies of `view`, moved to `pose`, with the names they have below `at`.
fn take(out: &mut BoardView, view: BoardView, at: Option<&Path>, pose: &Pose) {
    let named = |path: &Path| at.map_or_else(|| path.clone(), |at| at.join(path));
    // What stands for a statement by its number means nothing outside its board.
    let board = || at.cloned().unwrap_or_else(Path::root);
    let pick = |of: &Pick| match of {
        Pick::Instance(path) => Pick::Instance(named(path)),
        Pick::Pad(path) => Pick::Pad(named(path)),
        Pick::Board | Pick::Net(_) | Pick::Affinity(_) => Pick::Instance(board()),
    };
    let source = |of: &Source| match of {
        Source::Instance(path) => Source::Instance(named(path)),
        Source::Pin(path) => Source::Pin(named(path)),
        Source::Track(path) => Source::Track(named(path)),
        _ => Source::Instance(board()),
    };
    let picks: BTreeMap<_, _> = view.picks.iter().map(|(id, of)| (*id, pick(of))).collect();
    let sources: BTreeMap<_, _> = view.sources.iter().map(|(id, of)| (*id, source(of))).collect();
    let mut meshes: BTreeMap<MeshId, MeshId> = BTreeMap::new();
    for mut body in view.scene.bodies {
        let Some(mesh) = view.scene.meshes.get(&body.mesh) else {
            continue;
        };
        body.mesh = *meshes.entry(body.mesh).or_insert_with(|| {
            let mut id = body.mesh;
            while out.scene.meshes.get(&id).is_some_and(|other| other != mesh) {
                id = MeshId(id.0.wrapping_add(1));
            }
            out.scene.meshes.insert(id, Arc::clone(mesh));
            id
        });
        let own = Pose {
            at: body.transform.translation,
            rot: body.transform.rotation,
        };
        body.transform = transform3(own.then(pose));
        body.pick = body.pick.and_then(|id| picks.get(&id)).map(|of| {
            out.picks.insert(of.id(), of.clone());
            of.id()
        });
        body.source = body.source.and_then(|id| sources.get(&id)).map(|of| {
            out.sources.insert(of.id(), of.clone());
            of.id()
        });
        out.scene.bodies.push(body);
    }
}

/// The boxes around the bodies of each thing of `shown` with its name, seen from above, at the height of the lowest one.
fn plan(view: &mut BoardView, shown: &BTreeSet<PickId>) {
    let mut boxes: BTreeMap<_, ([Nm; 3], [Nm; 3])> = BTreeMap::new();
    for body in &view.scene.bodies {
        let (Some(pick), Some((lo, hi))) = (body.pick.filter(|p| shown.contains(p)), view.scene.reach(body))
        else {
            continue;
        };
        let all = boxes.entry(pick).or_insert((lo, hi));
        for k in 0..3 {
            all.0[k] = all.0[k].min(lo[k]);
            all.1[k] = all.1[k].max(hi[k]);
        }
    }
    let Some(id) = layer_id(&Target::Board(BoardRole::Outline)) else {
        return;
    };
    let color = zap_base::color::Rgba::opaque(120, 130, 150);
    let mut layer = Layer::new("outline", LayerRole::Outline, color, 0);
    layer.elevation = boxes.values().map(|(lo, _)| lo[2]).min().unwrap_or(Nm::ZERO);
    // A fortieth of the device can be read when all of it is in sight.
    let span = |k: usize| {
        let low = boxes.values().map(|(lo, _)| lo[k].0).min().unwrap_or(0);
        let high = boxes.values().map(|(_, hi)| hi[k].0).max().unwrap_or(0);
        high.saturating_sub(low)
    };
    let height = Nm((span(0).max(span(1)) / 40).max(200_000));
    let mut names: Vec<Text> = Vec::new();
    let mut items = Vec::new();
    for (pick, (lo, hi)) in &boxes {
        let mut of_thing = vec![Item::new(Polyline {
            points: vec![
                Point2::new(lo[0], lo[1]),
                Point2::new(hi[0], lo[1]),
                Point2::new(hi[0], hi[1]),
                Point2::new(lo[0], hi[1]),
            ],
            width: OUTLINE_WIDTH,
            cap: Cap::Round,
            closed: true,
        })];
        let mut source = None;
        if let Some(Pick::Instance(path)) = view.picks.get(pick) {
            let made = Source::Instance(path.clone());
            source = Some(made.id());
            view.sources.insert(made.id(), made);
            let name = name_in(path.to_string(), (*lo, *hi), height, &names);
            of_thing.push(Item::new(name.clone()));
            names.push(name);
        }
        items.extend(of_thing.into_iter().map(|item| Item {
            pick: Some(*pick),
            source,
            ..item
        }));
    }
    layer.items = items.into();
    view.scene.layers.insert(id, layer);
}

/// `name` in the upper left corner of the box from `lo` to `hi`, below what of `others` is there already.
fn name_in(name: String, (lo, hi): ([Nm; 3], [Nm; 3]), height: Nm, others: &[Text]) -> Text {
    let edge = height.0 / 2;
    let mut text = Text {
        anchor: Point2::new(Nm(lo[0].0 + edge), Nm(hi[1].0 - edge)),
        text: name,
        height,
        rotation: Angle::ZERO,
        h_align: HAlign::Left,
        v_align: VAlign::Top,
        mirrored: false,
        italic: false,
    };
    // Each of the others is passed once at most.
    for _ in others {
        let (x, end, y) = room(&text);
        let line = height.0 * 3 / 2;
        let in_the_way = others.iter().map(room).find(|(other_x, other_end, other_y)| {
            x < *other_end && *other_x < end && (y - other_y).abs() < line
        });
        let Some((_, _, above)) = in_the_way else { break };
        text.anchor.y = Nm(above - line);
    }
    text
}

/// Where a name begins and ends and the top of its line. `height` is that of the capitals: a letter is wider than
/// [`Text::bounds`] takes it for.
fn room(text: &Text) -> (i64, i64, i64) {
    let letters = i64::try_from(text.text.chars().count()).unwrap_or(0);
    let start = text.anchor.x.0;
    (
        start,
        start + text.height.0 * (letters + 1) * 9 / 10,
        text.anchor.y.0,
    )
}
