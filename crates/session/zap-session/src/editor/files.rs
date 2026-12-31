//! The scene of a fabrication file ([`zap_protocol::ViewKey::File`]): what a Gerber or drill file draws, whoever
//! wrote it. Read here, not in the client: the readers are part of the compiler side.

use std::collections::BTreeMap;

use zap_base::files::FileKind;
use zap_base::num::Nm;
use zap_base::num::hash::fnv1a64;
use zap_io::gerber::read::{Geometry, Image, ImageObject, read_drill, read_gerber};
use zap_protocol::ViewKey;
use zap_protocol::scene::{Pick, PickKind, SceneSnapshot};
use zap_scene::{Cap, Circle, Item, Layer, LayerId, PickId, Polygon, Polyline, Scene};

/// The scene of the file `path` with `text`, or why there is none.
pub(crate) fn scene(view: &ViewKey, path: &str, root: &str, text: &str) -> Result<SceneSnapshot, String> {
    let image = match FileKind::of(path, root, Some(text)) {
        FileKind::Gerber => read_gerber(text),
        FileKind::Drill => read_drill(text),
        // The name says what it should be; the reader tells what is wrong with it.
        _ => match FileKind::of(path, root, None) {
            FileKind::Gerber => read_gerber(text),
            FileKind::Drill => read_drill(text),
            _ => return Err(format!("`{path}` is neither a Gerber nor a drill file")),
        },
    }
    .map_err(|e| format!("`{path}`: {}", describe(&e)))?;
    Ok(snapshot(view, path, &image))
}

fn describe(error: &zap_io::gerber::read::ReadError) -> String {
    let context: Vec<String> = error
        .entries()
        .iter()
        .map(|e| format!("{} {}", e.key(), e.value()))
        .collect();
    format!("{} {}", error.description(), context.join(", "))
        .trim_end()
        .to_owned()
}

fn snapshot(view: &ViewKey, path: &str, image: &Image) -> SceneSnapshot {
    let (role, color) = zap_scene::board::fab_layer(image.function.as_deref().unwrap_or(""));
    let name = image
        .function
        .clone()
        .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_owned());
    let mut layer = Layer::new(name, role, color, 0);
    let mut picks: BTreeMap<PickId, Pick> = BTreeMap::new();
    for object in &image.objects {
        let pick = pick(object);
        let id = pick.as_ref().map(|p| {
            // The kind is part of the id: a net may be called like the text of a hole.
            let id = PickId(fnv1a64(format!("{:?}:{}", p.kind, p.name).as_bytes()));
            picks.insert(id, p.clone());
            id
        });
        for mut item in items(&object.geometry) {
            item.pick = id;
            layer.items.push(item);
        }
    }
    let mut scene = Scene::new(zap_scene::board::BACKGROUND);
    scene.layers.insert(LayerId(1), layer);
    SceneSnapshot::new(view.clone(), &scene, picks.into_iter().collect(), Vec::new())
}

/// A net picks like in every other view; anything else says what it is.
fn pick(object: &ImageObject) -> Option<Pick> {
    let attrs = &object.attrs;
    if let Some(net) = attrs.net.as_ref().filter(|n| !n.is_empty()) {
        return Some(Pick {
            kind: PickKind::Net,
            name: net.clone(),
        });
    }
    let mut words = Vec::new();
    if let Geometry::Disk { diameter, .. } = &object.geometry {
        words.push(format!("⌀ {} mm", zap_io::gerber::fmt::mm(*diameter)));
    }
    if let Some(component) = &attrs.component {
        words.push(match &attrs.pad {
            Some(pad) => format!("{component} pad {pad}"),
            None => component.clone(),
        });
    }
    words.extend(attrs.function.clone());
    (!words.is_empty()).then(|| Pick {
        kind: PickKind::Affinity,
        name: words.join(" · "),
    })
}

fn items(geometry: &Geometry) -> Vec<Item> {
    match geometry {
        Geometry::Area(shape) => shape
            .polygons()
            .iter()
            .map(|p| {
                Item::new(zap_scene::Shape::Polygon(Polygon {
                    outer: p.outer().shared(),
                    holes: p.holes().iter().map(zap_geom::poly::Contour::shared).collect(),
                }))
            })
            .collect(),
        Geometry::Line { points, width } => vec![Item::new(zap_scene::Shape::Polyline(Polyline {
            points: points.clone(),
            width: *width,
            cap: Cap::Round,
            closed: false,
        }))],
        Geometry::Disk { center, diameter } => vec![Item::new(zap_scene::Shape::Circle(Circle {
            center: *center,
            radius: Nm(diameter.0 / 2),
        }))],
    }
}
