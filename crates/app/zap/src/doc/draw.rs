//! The drawings of a data set: the scenes of the editor in colors for paper, as SVG.

use std::collections::BTreeMap;

use serde::Serialize;
use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_build::Build;
use zap_build::labels::{Labels, Shown};
use zap_geom::layers::Side;
use zap_model::Path;
use zap_model::schematic::{Mode, Theme};
use zap_scene::board::dimension::DIMENSION_LAYER;
use zap_scene::board::{BoardView, SceneCache, Tool};
use zap_scene::{
    Cap, Item, Items, Layer, LayerId, LayerRole, Polyline, Scene, Shape, Source, SourceId, SvgOptions,
    SvgSource,
};
use zap_session::editor::{provenance, views};

use crate::doc::anchors::Anchors;

/// The family every text of a drawing is set in: the one `zap-typst` brings along.
const FONT: &str = "IBM Plex Sans";
const FONT_WEIGHT: u16 = 600;
const INK: Rgba = Rgba::opaque(40, 40, 40);
const FAINT: Rgba = Rgba::opaque(150, 150, 150);
const MARGIN: Nm = Nm(1_000_000);
/// The line width of a `drawing(..)`, the thin line of technical drawings.
const PEN: Nm = Nm(250_000);

/// An SVG and which statement each place of it comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub svg: String,
    /// Width and height.
    pub size: (Nm, Nm),
    pub marks: Vec<Mark>,
    /// Of the canvas of a module.
    pub anchors: Option<Anchors>,
}

/// One item of a drawing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Mark {
    /// Left, top, right and bottom from the upper left corner of the drawing, in micrometers.
    #[serde(rename = "box")]
    pub area: [i64; 4],
    /// The design path or net.
    pub path: String,
    /// `src/main.zap:41:3`.
    pub src: String,
}

impl Drawing {
    /// The smallest item at a place, given as fractions of the width and height; of equal ones the topmost.
    pub fn at(&self, x: f64, y: f64) -> Option<&Mark> {
        let place = |fraction: f64, length: Nm| (fraction * length.0 as f64 / 1000.0).round() as i64;
        let (x, y) = (place(x, self.size.0), place(y, self.size.1));
        let there = self.marks.iter().rev().filter(|m| {
            let [left, top, right, bottom] = m.area;
            (left..=right).contains(&x) && (top..=bottom).contains(&y)
        });
        there.min_by_key(|m| (m.area[2] - m.area[0]).saturating_mul(m.area[3] - m.area[1]))
    }
}

/// What the sources that `scene` uses are in the design of `build`; `sheet` is the instance whose sheet it draws.
pub(crate) fn sources(
    build: &Build,
    scene: &Scene,
    sources: &BTreeMap<SourceId, Source>,
    sheet: &Path,
) -> BTreeMap<SourceId, SvgSource> {
    let items = scene.layers.values().flat_map(|l| &l.items);
    let used = items.filter_map(|item| item.source).collect();
    let made = provenance::trace(build, sources, &used, sheet).sources(build);
    made.into_iter()
        .map(|item| {
            let (path, src) = (item.path, item.src);
            (SourceId(item.id), SvgSource { path, src })
        })
        .collect()
}

/// `scene` as a drawing; with `frame` it shows that box.
pub(super) fn drawing(
    build: &Build,
    scene: &Scene,
    made_by: &BTreeMap<SourceId, Source>,
    sheet: &Path,
    frame: Option<(Point2, Point2)>,
) -> Drawing {
    let made = sources(build, scene, made_by, sheet);
    let options = SvgOptions {
        margin: MARGIN,
        background: false,
        frame,
    };
    let [x0, y0, width, height] = options.view_box(scene);
    let mut marks = Vec::new();
    for (_, layer) in scene.draw_order() {
        for item in layer.items.iter().filter(|_| layer.visible) {
            let (Some(source), Some((lo, hi))) = (item.source.and_then(|id| made.get(&id)), item.bounds())
            else {
                continue;
            };
            let um = |v: i64| v.div_euclid(1000);
            marks.push(Mark {
                area: [
                    um(lo.x.0 - x0),
                    um(-hi.y.0 - y0),
                    um(hi.x.0 - x0),
                    um(-lo.y.0 - y0),
                ],
                path: source.path.clone(),
                src: source.src.clone(),
            });
        }
    }
    Drawing {
        svg: zap_scene::to_svg_sourced(scene, &options, &|id| made.get(&id).cloned()),
        size: (Nm(width), Nm(height)),
        marks,
        anchors: None,
    }
}

/// The designators printed on the board.
pub(super) fn labels(build: &Build) -> Labels {
    build.labels(&Shown::default()).unwrap_or_default()
}

/// The items of a layer with its cutouts as white areas. In an SVG a cutout is a blurred mask over the whole sheet, and
/// Typst rasterizes a sheet of them for minutes. A cutout fades only the layers below its own, so the areas come first.
fn on_paper(items: Items) -> Vec<Item> {
    let (cutouts, mut others): (Vec<Item>, Vec<Item>) =
        items.into_iter().partition(|item| item.style.cutout.is_some());
    // Those behind labels. Without the blur the halo of a line cuts into the junctions beside it, and that of a text is a
    // white copy of it.
    let areas = cutouts
        .into_iter()
        .filter(|item| matches!(item.shape, Shape::Polygon(_)));
    let mut out: Vec<Item> = areas
        .map(|mut item| {
            item.style.cutout = None;
            item.style.color = Some(Rgba::WHITE);
            item
        })
        .collect();
    out.append(&mut others);
    out
}

/// The canvas of a module, on white and without the grid.
pub(super) fn sheet(build: &Build, sheet: &Path) -> Drawing {
    let labels = labels(build);
    let inside = |block: &Path| build.labelled_arrangement(block, &labels.texts);
    let theme = Theme {
        mode: Mode::Light,
        background: Some(Rgba::WHITE),
    };
    let realizer = zap_session::schematic::Realizer::of(build.elaborated());
    let mut drawn = realizer.draw(sheet, &inside(sheet), &inside, theme);
    drawn.scene.grid = None;
    for layer in drawn.scene.layers.values_mut() {
        layer.items = on_paper(std::mem::take(&mut layer.items)).into();
    }

    drawn.scene.fonts = vec![FONT.to_owned()];
    drawn.scene.font_weight = Some(FONT_WEIGHT);
    let options = SvgOptions {
        margin: MARGIN,
        ..SvgOptions::default()
    };
    let [left, top, ..] = options.view_box(&drawn.scene);
    Drawing {
        anchors: Some(Anchors::of(&drawn, [left, top])),
        ..drawing(build, &drawn.scene, &drawn.sources, sheet, None)
    }
}

/// The board with everything on it, bodies included, as the editor draws it, but without findings and affinities.
pub(super) fn board(build: &Build) -> BoardView {
    let elaborated = build.elaborated();
    let nets = zap_geom::schematic::DesignNets::new(&elaborated.design);
    let colors = views::net_colors(elaborated, &nets);
    let dressed = build.with_models();
    let mut view = zap_scene::board::build_scene_cached(
        &elaborated.design,
        &build.layout().board,
        &dressed.footprints,
        &colors,
        &mut SceneCache::default(),
    );
    view.scene.background = Rgba::WHITE;
    view.scene.fonts = vec![FONT.to_owned()];
    if let Some(ratsnest) = view.scene.layers.get_mut(&zap_scene::board::RATSNEST) {
        ratsnest.visible = false;
    }
    view
}

/// The outline with its holes, the stated dimensions, and the size of the board where none of them says it.
pub(super) fn outline(build: &Build, view: &BoardView) -> Drawing {
    let elaborated = build.elaborated();
    let board = &build.layout().board;
    let mut view = view.clone();
    let scene = &mut view.scene;
    scene.meshes.clear();
    scene.bodies.clear();
    scene.layers.retain(|_, layer| is_on_every_drawing(&layer.role));
    for layer in scene.layers.values_mut() {
        layer.color = match layer.role {
            LayerRole::Outline => INK,
            _ => FAINT,
        };
    }
    let mut dimensions = zap_geom::board::dimension::draw(
        &elaborated.dimensions,
        &elaborated.design,
        &elaborated.layout,
        board,
        &build.setup().footprints,
    );
    dimensions.extend(zap_geom::board::dimension::overall(board, &dimensions));
    zap_scene::board::dimension::draw(&mut view, &dimensions);
    if let Some(layer) = view.scene.layers.get_mut(&DIMENSION_LAYER) {
        layer.color = INK;
    }
    drawing(build, &view.scene, &view.sources, &Path::root(), None)
}

fn is_on_every_drawing(role: &LayerRole) -> bool {
    matches!(
        role,
        LayerRole::Outline | LayerRole::DrillPlated | LayerRole::DrillUnplated
    )
}

/// The layers `shown` of the board on white, with its outline and drills.
pub(super) fn layers(build: &Build, view: &BoardView, shown: &[LayerId]) -> Drawing {
    let mut scene = view.scene.clone();
    scene.meshes.clear();
    scene.bodies.clear();
    for (id, layer) in &mut scene.layers {
        let every = is_on_every_drawing(&layer.role);
        layer.visible = every || shown.contains(id);
        layer.color = match layer.role {
            LayerRole::Outline => INK,
            LayerRole::DrillPlated | LayerRole::DrillUnplated => Rgba::WHITE,
            LayerRole::Silk if shown.len() > 1 => INK,
            // Pale on the dark board of the editor.
            LayerRole::Silk => Rgba::opaque(90, 90, 90),
            LayerRole::Fab => FAINT,
            _ => Rgba::opaque(layer.color.r, layer.color.g, layer.color.b),
        };
        if layer.role == LayerRole::Outline {
            layer.z = i32::MAX;
        }
        if !layer.visible {
            layer.items.clear();
        }
    }
    drawing(build, &scene, &view.sources, &Path::root(), frame(build))
}

/// The box all drawings of the board's layers show: the outline with room for what hangs over its edge.
fn frame(build: &Build) -> Option<(Point2, Point2)> {
    let outline = &build.layout().board.outline.outer;
    let (first, rest) = outline.split_first()?;
    let (mut lo, mut hi) = (*first, *first);
    for p in rest {
        lo = Point2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Point2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    Some((lo, hi))
}

/// Width and height of the board's outline.
pub(super) fn outline_size(build: &Build) -> (Nm, Nm) {
    frame(build).map_or((Nm::ZERO, Nm::ZERO), |(lo, hi)| {
        (Nm(hi.x.0 - lo.x.0), Nm(hi.y.0 - lo.y.0))
    })
}

/// The assembly drawing of one side, mirrored for the bottom.
pub(super) fn assembly(build: &Build, side: Side) -> Drawing {
    let designators = build.designators();
    let view = zap_scene::board::assembly_drawing(
        &build.elaborated().design,
        &build.layout().board,
        &build.setup().footprints,
        (&designators.print, &designators.assembly),
        side,
    );
    drawing(build, &view.scene, &view.sources, &Path::root(), None)
}

/// The curves of a `drawing(..)`, to scale.
pub(super) fn stated(build: &Build, of: &zap_model::DocDrawing) -> Drawing {
    let mut layer = Layer::new(of.name.clone(), LayerRole::Drawing, INK, 0);
    let line = |points: &Vec<Point2>| {
        let closed = points.len() > 2 && points.first() == points.last();
        let count = points.len() - usize::from(closed);
        Item::new(Shape::Polyline(Polyline {
            points: points[..count].to_vec(),
            width: PEN,
            cap: Cap::Round,
            closed,
        }))
    };
    layer.items = of.lines.iter().filter(|l| l.len() > 1).map(line).collect();
    let mut scene = Scene::default();
    scene.layers.insert(LayerId(0), layer);
    drawing(build, &scene, &BTreeMap::new(), &of.instance, None)
}

fn drill_plan(build: &Build) -> (BoardView, Vec<(Tool, usize)>) {
    zap_scene::board::drill_plan(
        &build.elaborated().design,
        &build.layout().board,
        &build.setup().footprints,
        &build.designators().print,
    )
}

/// The drill map; its table is data ([`tools`]).
pub(super) fn drill(build: &Build) -> Drawing {
    let (view, _) = drill_plan(build);
    drawing(build, &view.scene, &view.sources, &Path::root(), None)
}

/// The tools of the drill map with the number of their holes, in the order of their symbols.
pub(super) fn tools(build: &Build) -> Vec<(Tool, usize)> {
    drill_plan(build).1
}

/// The symbol that the drill map has for the tool at `index`.
pub(super) fn drill_symbol(build: &Build, index: usize) -> Drawing {
    let scene = zap_scene::board::drill_symbol(index);
    drawing(build, &scene, &BTreeMap::new(), &Path::root(), None)
}
