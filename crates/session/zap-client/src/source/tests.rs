use std::cell::RefCell;
use std::rc::Rc;

use zap_base::color::Rgba;
use zap_protocol::scene::{Pick, PickKind};
use zap_protocol::{Answer, ClientMessage, Reply, Request, ServerMessage, Snapshot};
use zap_scene::{Circle, Item, Layer, LayerId, LayerRole, Scene, Source};

use super::*;
use crate::Event;

fn id(name: &str) -> SourceId {
    Source::Net(name.to_owned()).id()
}

/// `r1` with its pin on a wire: circles at 0 and 50 µm.
fn scene() -> SceneSnapshot {
    let circle = |x: i64, name: &str, pick: u64| {
        let shape = Circle {
            center: Point2::new(Nm(x), Nm(0)),
            radius: Nm(1_000),
        };
        Item::new(shape).with_pick(PickId(pick)).with_source(id(name))
    };
    let mut layer = Layer::new("parts", LayerRole::Fab, Rgba::BLACK, 1);
    layer.items = vec![circle(0, "r1", 1), circle(50_000, "vcc", 2)].into();
    let mut scene = Scene::new(Rgba::WHITE);
    scene.layers.insert(LayerId(1), layer);
    let pick = |id, kind, name: &str| {
        let name = name.to_owned();
        (PickId(id), Pick { kind, name })
    };
    let picks = vec![pick(1, PickKind::Instance, "r1"), pick(2, PickKind::Net, "vcc")];
    SceneSnapshot::new(ViewKey::Board, &scene, picks, Vec::new())
}

#[test]
fn a_point_leads_to_what_made_the_item() {
    let scene = scene();
    let made = |x| {
        let point = Point2::new(Nm(x), Nm(0));
        source_at(&scene, point, Nm(10), Shown::default())
    };
    assert_eq!(made(0), Some(id("r1")));
    assert_eq!(made(50_000), Some(id("vcc")));
    assert_eq!(made(25_000), None);
}

#[test]
fn a_pixel_leads_to_the_source_of_its_body_or_of_its_pick() {
    let scene = scene();
    let made = |pick, source| source_of_hit(&scene, PickId(pick), source);
    assert_eq!(made(1, None), Some(id("r1")));
    assert_eq!(made(1, Some(id("vcc"))), Some(id("vcc")));
    assert_eq!(made(3, None), None);
}

#[derive(Clone, Default)]
struct Wire(Rc<RefCell<Vec<ClientMessage>>>);

impl Connection for Wire {
    fn send(&mut self, message: ClientMessage) -> Result<(), ConnectionError> {
        self.0.borrow_mut().push(message);
        Ok(())
    }
}

/// The questions about the cursor sent since the last call: the request and the byte.
fn asked(wire: &Wire) -> Vec<(RequestId, u32)> {
    let sent = std::mem::take(&mut *wire.0.borrow_mut());
    let bytes = sent.iter().filter_map(|m| match &m.request {
        Request::Query(Query::MadeBy {
            sheet: None, byte, ..
        }) => Some((m.id, *byte)),
        _ => None,
    });
    bytes.collect()
}

fn at(byte: u32) -> Option<CodeCursor> {
    let file = "main.zap".to_owned();
    Some(CodeCursor { file, byte })
}

fn answer(id: RequestId, made: &[SourceId]) -> ServerMessage {
    let answer = Box::new(Answer {
        revision: Revision(1),
        current: true,
        result: QueryResult::MadeBy(made.iter().map(|id| id.0).collect()),
    });
    ServerMessage::Answer { id, answer }
}

fn client() -> (Client<Wire>, Wire) {
    let wire = Wire::default();
    let mut client = Client::new(wire.clone());
    client.receive(ServerMessage::Snapshot {
        id: RequestId(0),
        snapshot: Snapshot {
            revision: Revision(1),
            files: None,
            findings: None,
            proposals: Vec::new(),
            checking: false,
            scenes: vec![std::sync::Arc::new(scene())],
        },
    });
    (client, wire)
}

#[test]
fn the_cursor_lights_what_the_server_says_one_question_at_a_time() {
    let (mut client, wire) = client();
    client.refresh_stated().unwrap();
    assert_eq!(asked(&wire), [], "no cursor, no question");

    client.view.code = at(10);
    client.refresh_stated().unwrap();
    client.view.code = at(11);
    client.refresh_stated().unwrap();
    client.view.code = at(12);
    client.refresh_stated().unwrap();
    let [(first, 10)] = asked(&wire)[..] else {
        panic!("one question")
    };
    assert_eq!(client.receive(answer(first, &[id("r1")])), [Event::Lit]);
    assert_eq!(client.view.stated[&ViewKey::Board], [id("r1")].into());

    // Only the last place is asked for, and the same items are no news.
    let [(second, 12)] = asked(&wire)[..] else {
        panic!("the last place")
    };
    assert_eq!(client.receive(answer(second, &[id("r1")])), []);
    client.refresh_stated().unwrap();
    assert_eq!(asked(&wire), [], "all is known");
}

#[test]
fn a_cursor_that_left_lights_nothing_and_a_refusal_is_not_repeated() {
    let (mut client, wire) = client();
    client.view.code = at(10);
    client.refresh_stated().unwrap();
    let [(first, _)] = asked(&wire)[..] else {
        panic!("one question")
    };
    assert!(client.view.forget_code());
    assert_eq!(client.receive(answer(first, &[id("r1")])), []);
    assert!(client.view.stated.is_empty());

    client.view.code = at(10);
    client.refresh_stated().unwrap();
    let [(again, 10)] = asked(&wire)[..] else {
        panic!("the same place again")
    };
    let reply = Reply::Failed {
        code: "session.unknown_view".to_owned(),
        message: String::new(),
        findings: Vec::new(),
    };
    assert_eq!(client.receive(ServerMessage::Reply { id: again, reply }), []);
    client.refresh_stated().unwrap();
    assert_eq!(asked(&wire), []);
}
