use zap_base::color::Rgba;
use zap_protocol::{
    ClientMessage, Hello, RequestId, Revision, Role, ServerMessage, Snapshot, Subscription, ViewKey,
};
use zap_scene::{Layer, LayerRole, Scene};

use super::*;
use crate::ConnectionError;

#[derive(Debug, Default)]
struct Sink;

impl Connection for Sink {
    fn send(&mut self, _: ClientMessage) -> Result<(), ConnectionError> {
        Ok(())
    }
}

fn scene(view: ViewKey, layers: &[(u32, &str, LayerRole)]) -> SceneSnapshot {
    let mut scene = Scene::new(Rgba::WHITE);
    for (id, name, role) in layers {
        let layer = Layer::new(*name, role.clone(), Rgba::BLACK, 0);
        scene.layers.insert(LayerId(*id), layer);
    }
    SceneSnapshot::new(view, &scene, Vec::new(), Vec::new())
}

fn sheet() -> ViewKey {
    ViewKey::Schematic { sheet: String::new() }
}

/// A board of two copper layers and silkscreen, and a sheet whose layers have the same ids.
fn client() -> Client<Sink> {
    let mut client = Client::new(Sink);
    client.hello(Hello::new("me", Role::Writer)).unwrap();
    client
        .subscribe(Subscription::all(vec![sheet(), ViewKey::Board]))
        .unwrap();
    let copper = |id, name| (id, name, LayerRole::Copper);
    let board = [copper(1, "L1"), copper(2, "L2"), (3, "Silk.top", LayerRole::Silk)];
    let drawing = [
        (1, "wires", LayerRole::Drawing),
        (2, "fields", LayerRole::Drawing),
    ];
    client.receive(ServerMessage::Snapshot {
        id: RequestId(2),
        snapshot: Snapshot {
            revision: Revision(0),
            files: Some(Vec::new()),
            findings: Some(Vec::new()),
            scenes: vec![
                std::sync::Arc::new(scene(sheet(), &drawing)),
                std::sync::Arc::new(scene(ViewKey::Board, &board)),
            ],
            proposals: Vec::new(),
            checking: false,
        },
    });
    client
}

fn hidden(client: &Client<Sink>, view: &ViewKey) -> Vec<u32> {
    let hidden = client.view.layers.hidden(view);
    hidden.into_iter().flatten().map(|id| id.0).collect()
}

#[test]
fn every_canvas_has_its_own_sets() {
    let mut c = client();
    c.view.layers.hide(&ViewKey::Board, LayerId(3), true);
    c.view.layers.single = true;
    c.layout.layer = CopperSide::Bottom;
    assert!(c.save_layer_set(&ViewKey::Board, " Back "));
    assert_eq!(c.layer_set_shown(&ViewKey::Board), Some("Back"));
    // The sheet has layers of the same ids, none of them hidden.
    assert_eq!(hidden(&c, &sheet()), [0; 0]);
    assert!(!c.show_layer_set(&sheet(), "Back"));
    c.view.layers.hide(&sheet(), LayerId(2), true);
    assert!(c.save_layer_set(&sheet(), "Back"));

    c.view.layers.show_all(&ViewKey::Board);
    c.view.layers.single = false;
    c.layout.layer = CopperSide::Top;
    assert_eq!(c.layer_set_shown(&ViewKey::Board), None);
    assert!(c.show_layer_set(&ViewKey::Board, "Back"));
    assert_eq!(hidden(&c, &ViewKey::Board), [3]);
    assert!(c.view.layers.single);
    assert_eq!(c.layout.layer, CopperSide::Bottom);

    // A set of the sheets leaves the board's mode alone.
    assert!(c.show_layer_set(&sheet(), "Back"));
    assert!(c.view.layers.single);
    assert_eq!(hidden(&c, &sheet()), [2]);
    assert!(c.view.layers.remove(&sheet(), "Back"));
    assert!(!c.view.layers.remove(&sheet(), "Back"));
    assert_eq!(c.view.layers.sets(&ViewKey::Board).len(), 1);
}

#[test]
fn a_set_without_a_name_is_none_and_one_of_the_same_name_is_replaced() {
    let mut c = client();
    assert!(!c.save_layer_set(&ViewKey::Board, "  "));
    assert!(c.save_layer_set(&ViewKey::Board, "All"));
    c.view.layers.hide(&ViewKey::Board, LayerId(1), true);
    assert!(c.save_layer_set(&ViewKey::Board, "All"));
    let [set] = c.view.layers.sets(&ViewKey::Board) else {
        panic!("one set")
    };
    assert_eq!(set.hidden, BTreeSet::from(["L1".to_owned()]));
}

#[test]
fn layers_that_are_gone_do_not_matter() {
    let mut c = client();
    let hidden_names = ["L2", "Silk.bottom"].map(str::to_owned);
    let set = LayerSet {
        name: "Front".to_owned(),
        hidden: hidden_names.into(),
        single: None,
    };
    c.view.layers.put(Canvas::Board, set);
    assert!(c.show_layer_set(&ViewKey::Board, "Front"));
    assert_eq!(hidden(&c, &ViewKey::Board), [2]);
    assert_eq!(c.layer_set_shown(&ViewKey::Board), Some("Front"));
}

#[test]
fn only_the_layers_named_are_shown() {
    let mut c = client();
    let names = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        c.show_only_layers(&ViewKey::Board, &names(&["L1", "L9"])),
        names(&["L9"])
    );
    assert_eq!(hidden(&c, &ViewKey::Board), [0; 0], "nothing changes");
    assert!(c.show_only_layers(&ViewKey::Board, &names(&["L1"])).is_empty());
    assert_eq!(hidden(&c, &ViewKey::Board), [2, 3]);
}
