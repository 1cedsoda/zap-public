use zap_base::num::Point2;
use zap_protocol::scene::{NetTable, Pick, SceneNet};
use zap_scene::{Cap, Polyline};

use super::*;

const RED: Rgba = Rgba::opaque(200, 52, 52);
const BLUE: Rgba = Rgba::opaque(77, 127, 196);
const SIG: Rgba = Rgba::opaque(12, 133, 99);

fn line(pick: u64) -> Item {
    Item::new(Polyline {
        points: vec![Point2::ORIGIN, Point2::new(Nm(1_000_000), Nm(0))],
        width: Nm(200_000),
        cap: Cap::Round,
        closed: false,
    })
    .with_pick(PickId(pick))
}

/// `sig` (1) and `other` (2) on the top and the bottom copper.
fn board() -> SceneSnapshot {
    let mut scene = Scene::new(Rgba::BLACK);
    for (id, name, color, z) in [(1001, "bottom", BLUE, 10), (1000, "top", RED, 20)] {
        let mut layer = Layer::new(name, LayerRole::Copper, color, z);
        layer.items = vec![line(1), line(2)].into();
        scene.layers.insert(LayerId(id), layer);
    }
    let net = |name: &str, color: Rgba| SceneNet {
        name: name.to_owned(),
        color,
        pins: Vec::new(),
        names: Vec::new(),
    };
    let pick = |name: &str| Pick {
        kind: PickKind::Net,
        name: name.to_owned(),
    };
    SceneSnapshot::new(
        ViewKey::Board,
        &scene,
        vec![(PickId(1), pick("sig")), (PickId(2), pick("other"))],
        Vec::new(),
    )
    .with_nets(NetTable {
        nets: vec![net("other", Rgba::opaque(112, 72, 232)), net("sig", SIG)],
        blocks: Vec::new(),
    })
}

fn shown(mode: BoardMode, side: CopperSide, focus: Option<&FocusTarget>, selected: &[&str]) -> Scene {
    let snapshot = board();
    let selection = selected.iter().map(|s| (*s).to_owned()).collect();
    let mut scene = snapshot.to_scene();
    apply(
        &mut scene,
        &snapshot,
        &Look {
            mode,
            side,
            single: false,
            focus,
            selection: &selection,
            solid: false,
        },
    );
    scene
}

fn colors(scene: &Scene, layer: u32) -> Vec<Option<Rgba>> {
    scene.layers[&LayerId(layer)]
        .items
        .iter()
        .map(|i| i.style.color)
        .collect()
}

#[test]
fn by_layer_nothing_is_recolored() {
    assert_eq!(
        shown(BoardMode::Layers, CopperSide::Top, None, &["sig"]).layers[&LayerId(1001)].items,
        board().to_scene().layers[&LayerId(1001)].items
    );
}

#[test]
fn by_net_the_front_layer_is_solid_and_the_others_hollow() {
    let scene = shown(BoardMode::Nets, CopperSide::Bottom, None, &[]);
    let sig = NetColors::on_board(SIG);
    assert_eq!(colors(&scene, 1001)[0], Some(sig));
    assert_eq!(scene.layers[&LayerId(1001)].items.len(), 2);
    // Outline and inside of each track.
    assert_eq!(scene.layers[&LayerId(1000)].items.len(), 4);
    assert_eq!(colors(&scene, 1000)[0], Some(sig));
    assert_ne!(colors(&scene, 1000)[1], Some(sig));
    // The bottom is worked on, so it is drawn last.
    assert_eq!(scene.draw_order().last().unwrap().0, LayerId(1001));
}

#[test]
fn mixed_colors_selected_and_focused_nets_only() {
    let sig = Some(NetColors::on_board(SIG));
    let selected = shown(BoardMode::Mixed, CopperSide::Top, None, &["sig"]);
    assert_eq!(colors(&selected, 1000), [sig, None]);
    let target = FocusTarget::Net("sig".to_owned());
    let focused = shown(BoardMode::Mixed, CopperSide::Top, Some(&target), &[]);
    let (_, top) = focused.draw_order().pop().unwrap();
    assert_eq!(top.name, FOCUS_LAYER);
    assert_eq!(top.items.len(), 2);
    assert!(top.items.iter().all(|i| i.style.color == sig));
}

#[test]
fn a_focus_dims_the_layers_and_keeps_their_items() {
    let target = FocusTarget::Net("sig".to_owned());
    let plain = shown(BoardMode::Layers, CopperSide::Top, None, &[]);
    let scene = shown(BoardMode::Layers, CopperSide::Top, Some(&target), &[]);
    for id in [LayerId(1000), LayerId(1001)] {
        assert_eq!(scene.layers[&id].dim, DIM);
        assert_eq!(scene.layers[&id].items, plain.layers[&id].items);
    }
    let (_, top) = scene.draw_order().pop().unwrap();
    assert_eq!(top.dim, 0);
    // By layer, what is lit keeps its layer's color.
    let lit: Vec<_> = top.items.iter().map(|i| i.style.color).collect();
    assert_eq!(lit, [Some(BLUE), Some(RED)]);
    // Nothing of the focus is on this view: it stays as it is.
    let elsewhere = FocusTarget::Net("zz".to_owned());
    assert_eq!(
        shown(BoardMode::Layers, CopperSide::Top, Some(&elsewhere), &[]),
        plain
    );
}

#[test]
fn a_lit_area_lets_the_board_through() {
    let mut scene = board().to_scene();
    let corner = |x, y| Point2::new(Nm(x), Nm(y));
    let mut area = Item::new(zap_scene::Polygon {
        outer: vec![corner(0, 0), corner(9, 0), corner(9, 9)].into(),
        holes: Vec::new(),
    })
    .with_pick(PickId(1));
    area.style.color = Some(RED.with_alpha(110));
    scene.layers.get_mut(&LayerId(1000)).unwrap().items.push(area);
    let old = board();
    let snapshot = SceneSnapshot::new(
        ViewKey::Board,
        &scene,
        old.picks.iter().map(|(id, p)| (*id, p.clone())).collect(),
        Vec::new(),
    )
    .with_nets(old.nets);
    let marks = Layer::new(CONSTRAINTS_LAYER, LayerRole::Drawing, SIG, 30);
    let draft = Layer::new("draft", LayerRole::Drawing, SIG, 31);
    scene.layers.insert(LayerId(2000), marks);
    scene.layers.insert(LayerId(2001), draft);
    let target = FocusTarget::Net("sig".to_owned());
    apply(
        &mut scene,
        &snapshot,
        &Look {
            mode: BoardMode::Layers,
            side: CopperSide::Top,
            single: false,
            focus: Some(&target),
            selection: &BTreeSet::new(),
            solid: false,
        },
    );
    let focus = scene.layers.values().find(|l| l.name == FOCUS_LAYER).unwrap();
    // The area and its edge lie under the tracks.
    let alphas: Vec<_> = focus.items.iter().map(|i| i.style.color.unwrap().a).collect();
    assert_eq!(alphas, [LIT_AREA_ALPHA, 255, 255, 255]);
    assert!(matches!(
        focus.items.iter().nth(1).unwrap().style.fill,
        Fill::Outline { .. }
    ));
    // Marks of layout statements fade below the focus; a draft stays bright above it.
    assert_eq!(scene.layers[&LayerId(2000)].dim, DIM);
    assert!(scene.layers[&LayerId(2000)].z < focus.z);
    assert_eq!(scene.layers[&LayerId(2001)].dim, 0);
    assert!(scene.layers[&LayerId(2001)].z > focus.z);
}
#[test]
fn a_single_layer_is_bright_and_in_front_and_the_others_are_dim() {
    let mut scene = board().to_scene();
    let role = |role: LayerRole, z| Layer::new("l", role, SIG, z);
    scene.layers.insert(LayerId(1100), role(LayerRole::Silk, 40));
    scene.layers.insert(LayerId(1101), role(LayerRole::Outline, 50));
    let snapshot = SceneSnapshot::new(ViewKey::Board, &scene, Vec::new(), Vec::new());
    // What a tool draws is no layer of the board.
    scene.layers.insert(LayerId(2000), role(LayerRole::Drawing, 60));
    let selection = BTreeSet::new();
    let mut look = Look {
        mode: BoardMode::Layers,
        side: CopperSide::Bottom,
        single: true,
        focus: None,
        selection: &selection,
        solid: false,
    };
    let plain = scene.clone();
    apply(&mut scene, &snapshot, &look);
    let dim: Vec<(u32, bool)> = scene.layers.iter().map(|(id, l)| (id.0, l.dim > 0)).collect();
    assert_eq!(
        dim,
        [
            (1000, true),
            (1001, false),
            (1100, true),
            (1101, false),
            (2000, false)
        ]
    );
    let order: Vec<u32> = scene.draw_order().iter().map(|(id, _)| id.0).collect();
    assert_eq!(order, [1000, 1100, 1001, 1101, 2000]);
    // The model in 3D has no layer to show alone.
    look.solid = true;
    let mut scene = plain;
    apply(&mut scene, &snapshot, &look);
    assert!(scene.layers.values().all(|l| l.dim == 0));
}

#[test]
fn a_dimmed_layer_is_not_taken_hold_of() {
    let old = board();
    let mut scene = old.to_scene();
    // Nothing is on the bottom.
    scene.layers.get_mut(&LayerId(1001)).unwrap().items = Vec::new().into();
    let picks = old.picks.iter().map(|(id, p)| (*id, p.clone())).collect();
    let snapshot = SceneSnapshot::new(ViewKey::Board, &scene, picks, Vec::new());
    let is_picked = |front, single| {
        let shown = crate::view::Shown {
            front: Some(LayerId(front)),
            single,
            hidden: None,
        };
        crate::view::pick_at(&snapshot, Point2::ORIGIN, Nm(1), shown).is_some()
    };
    assert!(is_picked(1000, true));
    assert!(is_picked(1001, false));
    assert!(!is_picked(1001, true));
    let mut view = crate::ViewState::default();
    view.layers.single = true;
    assert!(view.shown(&ViewKey::Board, None).single);
    let sheet = ViewKey::Schematic { sheet: String::new() };
    assert!(!view.shown(&sheet, None).single, "the sheet has no copper");
}
