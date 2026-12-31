use crate::drawing::{DrawingLayer, DrawnLine};
use crate::op::{ObjectPath, Operation, Side};
use zap_base::color::Rgba;
use zap_base::diag::{Location, Report, Severity};
use zap_base::num::{Nm, Point2};
use zap_scene::{Circle, Item, Layer, LayerId, LayerRole, PickId, Scene};

use super::*;
use crate::command::View;
use crate::scene::{Pick, PickKind, PlacedObject};

fn report() -> Report {
    Report {
        severity: Severity::Warning,
        code: "connect.unmatched".to_owned(),
        message: "`u1.spare` is not connected".to_owned(),
        location: Some(Location {
            file: "src/main.zap".to_owned(),
            start: None,
            end: None,
            start_byte: 3,
            end_byte: 9,
        }),
        labels: Vec::new(),
        hints: vec!["connect it or mark it".to_owned()],
        fixes: Vec::new(),
        path: Some("u1.spare".to_owned()),
        trace: Vec::new(),
        args: Vec::new(),
    }
}

fn snapshot() -> SceneSnapshot {
    let mut scene = Scene::new(Rgba::WHITE);
    let mut layer = Layer::new("F.Cu", LayerRole::Copper, Rgba::BLACK, 3);
    layer.items.push(
        Item::new(Circle {
            center: Point2 { x: Nm(1), y: Nm(2) },
            radius: Nm(3),
        })
        .with_pick(PickId(42)),
    );
    scene.layers.insert(LayerId(1), layer);
    SceneSnapshot::new(
        ViewKey::Board,
        &scene,
        vec![(
            PickId(42),
            Pick {
                kind: PickKind::Instance,
                name: "r1".to_owned(),
            },
        )],
        vec![PlacedObject {
            path: "r1".to_owned(),
            at: Point2::ORIGIN,
            rotation: zap_base::num::Angle::RIGHT,
            automatic: false,
            bottom: false,
            locked: false,
            mirror: false,
            designator: None,
            assembly_designator: None,
            print_designator: None,
            place_as: None,
            aside: Point2::ORIGIN,
            open: false,
        }],
    )
}

fn proposal() -> Proposal {
    Proposal {
        id: ProposalId(3),
        transaction: Transaction {
            author: ParticipantId::disk(),
            base: Revision(2),
            ops: vec![
                TransactionOp::Operation(Operation::RemoveInstance {
                    instance: ObjectPath::parse("Main.r1"),
                }),
                TransactionOp::EditText(FileChange {
                    path: "a.zap".to_owned(),
                    change: Change::Delete,
                }),
            ],
            state: TransactionState::Proposed,
            intent: Some("drop r1".to_owned()),
        },
        reason: ProposalReason::Conflict,
        conflicts: vec![PropertyConflict {
            file: "src/main.zap".to_owned(),
            path: "Main.r1".to_owned(),
            property: "value".to_owned(),
            base: Some("1".to_owned()),
            current: Some("2".to_owned()),
            proposed: None,
        }],
        changes: vec![PropertyChange {
            file: "src/main.zap".to_owned(),
            path: "Main.r1".to_owned(),
            property: String::new(),
            before: Some("let r1 = R(2)".to_owned()),
            after: None,
        }],
    }
}

fn client_messages() -> Vec<ClientMessage> {
    let requests = vec![
        Request::Hello(Hello::new("charlie", Role::Writer)),
        Request::Hello(Hello::agent("claude")),
        Request::Subscribe(Subscription::all(vec![ViewKey::root_sheet(), ViewKey::Board])),
        Request::EditText(EditText {
            live: true,
            propose: false,
            dry_run: false,
            intent: None,
            base: Revision(3),
            files: vec![
                FileChange {
                    path: "src/main.zap".to_owned(),
                    change: Change::Edit {
                        edits: vec![TextRange {
                            start: 1,
                            end: 4,
                            insert: "10kΩ".to_owned(),
                        }],
                    },
                },
                FileChange {
                    path: "src/new.zap".to_owned(),
                    change: Change::Create {
                        text: "x\n".to_owned(),
                    },
                },
                FileChange {
                    path: "src/old.zap".to_owned(),
                    change: Change::Delete,
                },
            ],
        }),
        Request::Apply(Apply {
            base: Some(Revision(2)),
            propose: true,
            intent: Some("place r1".to_owned()),
            ops: vec![
                Operation::SetPlacement {
                    instance: ObjectPath::parse("Main.r1"),
                    x_nm: 1_000_000,
                    y_nm: -2,
                    rot_udeg: 90_000_000,
                    side: Side::Bottom,
                    locked: true,
                },
                Operation::Connect {
                    a: "r1.a".to_owned(),
                    b: "gnd".to_owned(),
                    in_component: Some("Main".to_owned()),
                },
            ],
            dry_run: true,
        }),
        Request::Undo,
        Request::Solids,
        Request::Redo,
        Request::Accept {
            proposal: ProposalId(3),
        },
        Request::Reject {
            proposal: ProposalId(4),
        },
        Request::Presence(Presence {
            selection: vec!["r1".to_owned()],
            view: Some(ViewKey::Board),
            viewport: Some((Point2::ORIGIN, Point2 { x: Nm(5), y: Nm(6) })),
            file: Some("src/main.zap".to_owned()),
        }),
        Request::Query(Query::Instances { prefix: None }),
        Request::Query(Query::Nets {
            prefix: Some("ldo".to_owned()),
        }),
        Request::Query(Query::Fields { prefix: None }),
        Request::Query(Query::Explain {
            path: "r1.value".to_owned(),
        }),
        Request::Query(Query::Inspect {
            path: "r1".to_owned(),
            language: Some("zh".to_owned()),
        }),
        Request::Query(Query::Headlines {
            codes: vec!["field.empty".to_owned()],
            language: "zh".to_owned(),
        }),
        Request::Query(Query::Obligations),
        Request::Query(Query::Netlist),
        Request::Query(Query::Provenance {
            sheet: Some(String::new()),
            item: Some("18446744073709551615".to_owned()),
            name: None,
        }),
        Request::Query(Query::MadeBy {
            sheet: None,
            file: "src/main.zap".to_owned(),
            byte: 41,
        }),
        Request::Query(Query::Sources { sheet: None }),
        Request::AddFile {
            path: "assets/logo.svg".to_owned(),
            data: FileData(vec![0, 159, 255]),
        },
        Request::Exchange(crate::Exchange {
            name: "board.idx".to_owned(),
            data: Some(FileData(b"<x/>".to_vec())),
        }),
        Request::Exchange(crate::Exchange {
            name: "mech/case.idx".to_owned(),
            data: None,
        }),
        Request::AddDocument {
            template: "review".to_owned(),
        },
        Request::Solve {
            of: crate::order::Solvable::Parts,
            fresh: true,
        },
        Request::FetchOffers,
        Request::Export { with_errors: true },
        Request::AddPart {
            source: "kicad".to_owned(),
            id: "Regulator_Linear:AP2112K-3.3".to_owned(),
        },
        Request::Query(Query::DocumentPlace {
            path: "docs/review.typ".to_owned(),
            page: 1,
            x_um: 105_000,
            y_um: 20_000,
        }),
        Request::Query(Query::Drawing {
            path: None,
            data: Some(FileData(b"<svg/>".to_vec())),
            layer: Some("Badge".to_owned()),
            block: None,
            unit_nm: None,
            fit_width_nm: Some(12_000_000),
            fit_height_nm: Some(6_000_000),
            width_nm: None,
            trace: Some("halftone".to_owned()),
            threshold: Some(40),
            invert: Some(true),
            tolerance_nm: None,
            min_area_um2: None,
            pitch_nm: Some(500_000),
            smallest_nm: Some(160_000),
            angle: Some(30),
        }),
    ];
    requests
        .into_iter()
        .enumerate()
        .map(|(i, request)| ClientMessage {
            id: RequestId(i as u64),
            request,
        })
        .collect()
}

fn participant() -> Participant {
    Participant {
        name: "charlie".to_owned(),
        role: Role::Writer,
        kind: ParticipantKind::Human,
        color: Rgba::opaque(1, 2, 3),
        presence: Presence::default(),
        rights: Rights {
            level: Level::Propose,
            paths: Some(["src/power".to_owned()].into()),
            groups: Some([OpGroup::Facts].into()),
            expires: Some(1_800_000_000),
        },
    }
}

fn answers() -> Vec<ServerMessage> {
    use crate::query::{
        BoundInfo, FieldExplanation, FieldInfo, InspectKind, InspectNode, InspectSection, Inspection,
        InstanceInfo, LimitsInfo, NetInfo, ObligationInfo, SectionKind,
    };
    let location = report().location;
    let results = vec![
        QueryResult::Instances(vec![InstanceInfo {
            path: "r1".to_owned(),
            component: "Resistor".to_owned(),
            params: [("value".to_owned(), "10kΩ ± 1%".to_owned())]
                .into_iter()
                .collect(),
            location: location.clone(),
        }]),
        QueryResult::Nets(vec![NetInfo {
            name: "gnd".to_owned(),
            pins: vec!["r1.b".to_owned()],
            meanings: vec!["Return".to_owned()],
        }]),
        QueryResult::Fields(vec![FieldInfo {
            path: "r1.value".to_owned(),
            value: "10kΩ ± 1%".to_owned(),
            empty: false,
        }]),
        QueryResult::Inspect(Box::new(Inspection {
            path: "r1".to_owned(),
            component: Some("Resistor".to_owned()),
            label: Some("电阻器".to_owned()),
            purposes: Vec::new(),
            limits: Some(LimitsInfo {
                known: "datasheet".to_owned(),
                source: Some("ds page 4".to_owned()),
                open: Vec::new(),
            }),
            sections: vec![InspectSection {
                kind: SectionKind::Parameters,
                nodes: vec![InspectNode {
                    kind: InspectKind::Parameter,
                    name: "value".to_owned(),
                    path: "r1.value".to_owned(),
                    label: None,
                    value: Some("10kΩ ± 1%".to_owned()),
                    empty: false,
                    children: Vec::new(),
                }],
            }],
        })),
        QueryResult::Headlines([("field.empty".to_owned(), "没有可用的值".to_owned())].into()),
        QueryResult::Explain(Box::new(FieldExplanation {
            path: "r1.value".to_owned(),
            value: "10kΩ ± 1%".to_owned(),
            top: "any".to_owned(),
            bounds: vec![BoundInfo {
                set: "10kΩ ± 1%".to_owned(),
                origin: "stated".to_owned(),
                reason: None,
                location: location.clone(),
                source: Some("10kΩ ± 1%".to_owned()),
            }],
            superseded: Vec::new(),
            replacements: Vec::new(),
            prefers: Vec::new(),
            linked: Vec::new(),
        })),
        QueryResult::Obligations(vec![ObligationInfo {
            net: "sda".to_owned(),
            meaning: "OpenDrain".to_owned(),
            requirement: "pull_up".to_owned(),
            location,
        }]),
        QueryResult::Netlist("gnd: r1.b\n".to_owned()),
        QueryResult::Drawing(Box::new(DrawingInfo {
            format: "svg".to_owned(),
            unit: "0.2646mm".to_owned(),
            layers: vec![DrawingLayer {
                name: "g1".to_owned(),
                label: Some("Badge".to_owned()),
                shown: true,
                group: true,
            }],
            max: (2, 1),
            lines: vec![DrawnLine {
                points: vec![(0, 0), (2, 1)],
                closed: false,
            }],
            painted: vec![vec![vec![(0, 0), (2, 0), (2, 1)]]],
            not_closed: Some("a gap".to_owned()),
            ..DrawingInfo::default()
        })),
    ];
    results
        .into_iter()
        .enumerate()
        .map(|(i, result)| ServerMessage::Answer {
            id: RequestId(i as u64),
            answer: Box::new(Answer {
                revision: Revision(1),
                current: i % 2 == 0,
                result,
            }),
        })
        .collect()
}

fn solids() -> scene::Solids {
    let mesh = zap_scene::Mesh {
        positions: vec![[0.0, 0.5, -1.0]; 3],
        indices: vec![0, 1, 2],
        prism: None,
    };
    let body = zap_scene::Body {
        mesh: zap_scene::MeshId(5),
        transform: zap_scene::Transform3::IDENTITY,
        color: Rgba::WHITE,
        visible: true,
        pick: Some(PickId(42)),
        source: None,
    };
    scene::Solids {
        view: ViewKey::Board,
        meshes: vec![(zap_scene::MeshId(5), mesh.into())],
        bodies: vec![body],
    }
}

fn server_messages() -> Vec<ServerMessage> {
    let snap = snapshot();
    let mut moved = snap.clone();
    if let Some(object) = moved.objects.first_mut() {
        object.at = Point2 { x: Nm(7), y: Nm(7) };
    }
    let delta = scene::diff(&snap, &moved).unwrap();
    let mut agent = participant();
    agent.kind = ParticipantKind::Agent;
    let mut out = vec![
        ServerMessage::Welcome {
            id: RequestId(0),
            info: Box::new(SessionInfo {
                protocol: PROTOCOL_VERSION,
                project: "sensor-node".to_owned(),
                root: "src/main.zap".to_owned(),
                root_component: "Main".to_owned(),
                you: participant(),
                revision: Revision(2),
                participants: vec![participant()],
                grids: zap_base::grid::ViewGrids::default(),
            }),
        },
        ServerMessage::Snapshot {
            id: RequestId(1),
            snapshot: Snapshot {
                revision: Revision(2),
                files: Some(vec![FileState {
                    path: "src/main.zap".to_owned(),
                    text: "module Main() {}\n".to_owned(),
                }]),
                findings: Some(vec![report()]),
                scenes: vec![std::sync::Arc::new(snap)],
                proposals: vec![proposal()],
                checking: false,
            },
        },
        ServerMessage::Solids {
            id: RequestId(1),
            solids: vec![std::sync::Arc::new(solids())],
        },
        ServerMessage::Reply {
            id: RequestId(2),
            reply: Reply::Done {
                revision: Revision(3),
                findings: vec![report()],
                written: Vec::new(),
                notes: vec![report()],
            },
        },
        ServerMessage::Reply {
            id: RequestId(3),
            reply: Reply::Failed {
                code: "session.read_only".to_owned(),
                message: "viewers cannot write".to_owned(),
                findings: Vec::new(),
            },
        },
        ServerMessage::Delta(Delta {
            base: Revision(2),
            revision: Revision(3),
            cause: Cause::Operation {
                by: "charlie".to_owned(),
                names: vec!["place".to_owned()],
            },
            files: vec![FileDelta {
                path: "src/main.pcb.zap".to_owned(),
                change: Change::Create { text: "x".to_owned() },
            }],
            findings: Some(Vec::new()),
            scenes: vec![delta],
            proposals: None,
            checking: false,
        }),
        ServerMessage::Delta(Delta {
            base: Revision(3),
            revision: Revision(4),
            cause: Cause::Proposals,
            files: Vec::new(),
            findings: None,
            scenes: Vec::new(),
            proposals: Some(vec![proposal()]),
            checking: false,
        }),
        ServerMessage::Delta(Delta {
            base: Revision(4),
            revision: Revision(4),
            cause: Cause::Date,
            files: Vec::new(),
            findings: Some(Vec::new()),
            scenes: Vec::new(),
            proposals: None,
            checking: false,
        }),
        ServerMessage::Reply {
            id: RequestId(4),
            reply: Reply::Proposed {
                revision: Revision(4),
                proposal: ProposalId(3),
                notes: Vec::new(),
            },
        },
        ServerMessage::Participants {
            participants: vec![participant(), agent],
        },
        ServerMessage::Opened {
            id: RequestId(4),
            file: FileState {
                path: "zap.lock".to_owned(),
                text: "version = 1\n".to_owned(),
            },
        },
        ServerMessage::Documents {
            documents: vec![
                DocumentInfo {
                    read_only: false,
                    path: "zap.lock".to_owned(),
                    bytes: 12,
                    dependency: None,
                },
                DocumentInfo {
                    read_only: true,
                    path: "../blocks/src/load.zap".to_owned(),
                    bytes: 7,
                    dependency: Some(DependencyFile {
                        name: "blocks".to_owned(),
                        path: "src/load.zap".to_owned(),
                    }),
                },
            ],
        },
        ServerMessage::Vcs {
            state: Box::new(VcsState {
                branch: Some("main".to_owned()),
                commit: None,
                files: vec![
                    FileMark {
                        path: "src/a.zap".to_owned(),
                        state: MarkState::Moved {
                            from: "src/b.zap".to_owned(),
                        },
                    },
                    FileMark {
                        path: "src/main.zap".to_owned(),
                        state: MarkState::Conflicted,
                    },
                ],
                merge: Some(OpenMerge {
                    id: MergeId(u64::MAX),
                    conflicts: vec![MergeConflict {
                        file: "src/main.zap".to_owned(),
                        path: "Main.r1".to_owned(),
                        property: "value.arguments.package".to_owned(),
                        base: None,
                        ours: Some("Chip".to_owned()),
                        theirs: Some("Melf".to_owned()),
                        both: false,
                    }],
                    files: vec!["src/main.zap".to_owned()],
                    others: vec!["logo.png".to_owned()],
                }),
            }),
        },
        ServerMessage::Vcs {
            state: Box::new(VcsState::default()),
        },
        ServerMessage::Contexts {
            state: Box::new(ContextList {
                contexts: vec!["Default".to_owned(), "Proto".to_owned()],
                context: Some("Proto".to_owned()),
                designators: crate::DesignatorChoice {
                    role: crate::DesignatorRole::Assembly,
                    context: Some("Series".to_owned()),
                    place: Some("board[(0, 1)]".to_owned()),
                },
                designator_places: vec!["board[(0, 0)]".to_owned(), "board[(0, 1)]".to_owned()],
                renumbers: true,
                order: crate::order::OrderInfo {
                    fab: Some("JlcpcbStandard2L".to_owned()),
                    quantity: vec![5],
                    assembled: true,
                    by_hand: vec!["j1".to_owned()],
                    staged: true,
                    own_stages: false,
                },
                chosen: true,
                module: None,
                campaigns: vec![crate::context::CampaignInfo {
                    name: "spring".to_owned(),
                    contexts: vec!["Proto".to_owned()],
                }],
                modules: vec![crate::context::ModuleInfo {
                    module: ModuleName {
                        file: "src/bar.zap".to_owned(),
                        name: "Bar".to_owned(),
                    },
                    instances: vec!["bar".to_owned()],
                }],
            }),
        },
        ServerMessage::Fault {
            code: "protocol.json".to_owned(),
            message: "expected value".to_owned(),
        },
    ];
    out.extend(answers());
    out
}

#[test]
fn every_client_message_round_trips() {
    for message in client_messages() {
        let text = encode(&message).unwrap();
        assert_eq!(decode_client(&text).unwrap(), message, "{text}");
    }
}

#[test]
fn every_server_message_round_trips() {
    for message in server_messages() {
        let text = encode(&message).unwrap();
        assert_eq!(decode_server(&text).unwrap(), message, "{text}");
    }
}

#[test]
fn a_packed_message_is_the_message() {
    for mut message in server_messages() {
        let whole = message.clone();
        let mut parts = Vec::new();
        match &mut message {
            ServerMessage::Snapshot { snapshot, .. } => {
                let scenes = std::mem::take(&mut snapshot.scenes);
                parts.extend(scenes.iter().map(|scene| packed::stream(&**scene).unwrap()));
            }
            ServerMessage::Solids { solids, .. } => {
                let solids = std::mem::take(solids);
                parts.extend(solids.iter().map(|solids| packed::stream(&**solids).unwrap()));
            }
            _ => {
                let text = encode(&message).unwrap();
                assert_eq!(
                    packed::decode(&packed::deflate(text.as_bytes()).unwrap()).unwrap(),
                    whole
                );
            }
        }
        let mut frame = packed::stream(&message).unwrap();
        frame.extend(parts.concat());
        let mut pieces = packed::Pieces::default();
        assert!(frame.chunks(7).all(|piece| pieces.take(piece).is_none()));
        assert_eq!(pieces.take(b"").unwrap().unwrap(), whole);
        assert_eq!(packed::decode(&frame).unwrap(), whole);
        assert!(packed::decode(&frame[..frame.len() - 5]).is_err());
    }
    assert!(packed::decode(b"").is_err());
    assert!(packed::decode(b"{}").is_err());
}
/// The wire form of a version is a contract with clients in other languages: a change here is a protocol
/// change and bumps `PROTOCOL_VERSION`.
#[test]
fn wire_form_of_version_22() {
    let hello = ClientMessage {
        id: RequestId(1),
        request: Request::Hello(Hello::new("agent", Role::Viewer)),
    };
    assert_eq!(
        encode(&hello).unwrap(),
        r#"{"id":1,"request":{"type":"hello","protocol":22,"name":"agent","role":"viewer","project":null}}"#
    );
    let edit = ClientMessage {
        id: RequestId(2),
        request: Request::EditText(EditText::new(
            Revision(5),
            vec![FileChange {
                path: "a.zap".to_owned(),
                change: Change::Edit {
                    edits: vec![TextRange {
                        start: 0,
                        end: 1,
                        insert: "b".to_owned(),
                    }],
                },
            }],
        )),
    };
    assert_eq!(
        encode(&edit).unwrap(),
        r#"{"id":2,"request":{"type":"edit_text","base":5,"files":[{"path":"a.zap","change":{"kind":"edit","edits":[{"start":0,"end":1,"insert":"b"}]}}]}}"#
    );
    let undo = ClientMessage {
        id: RequestId(3),
        request: Request::Undo,
    };
    assert_eq!(encode(&undo).unwrap(), r#"{"id":3,"request":{"type":"undo"}}"#);
    let query = ClientMessage {
        id: RequestId(4),
        request: Request::Query(Query::Explain {
            path: "r1.value".to_owned(),
        }),
    };
    assert_eq!(
        encode(&query).unwrap(),
        r#"{"id":4,"request":{"type":"query","kind":"explain","path":"r1.value"}}"#
    );
    let open = ClientMessage {
        id: RequestId(6),
        request: Request::Open {
            path: "zap.lock".to_owned(),
        },
    };
    assert_eq!(
        encode(&open).unwrap(),
        r#"{"id":6,"request":{"type":"open","path":"zap.lock"}}"#
    );
    let resolve = ClientMessage {
        id: RequestId(7),
        request: Request::Resolve {
            merge: MergeId(9),
            choices: vec![
                MergeChoice::Both,
                MergeChoice::Text {
                    text: "4.7kΩ".to_owned(),
                },
            ],
        },
    };
    assert_eq!(
        encode(&resolve).unwrap(),
        r#"{"id":7,"request":{"type":"resolve","merge":9,"choices":[{"kind":"both"},{"kind":"text","text":"4.7kΩ"}]}}"#
    );
    assert_eq!(decode_client(&encode(&resolve).unwrap()).unwrap(), resolve);
    let trust = ClientMessage {
        id: RequestId(8),
        request: Request::Trust {
            modules: vec!["ab".repeat(32)],
            scope: TrustScope::Personal,
        },
    };
    let text = encode(&trust).unwrap();
    assert_eq!(
        text,
        format!(
            r#"{{"id":8,"request":{{"type":"trust","modules":["{}"],"scope":"personal"}}}}"#,
            "ab".repeat(32)
        )
    );
    assert_eq!(decode_client(&text).unwrap(), trust);
    let agent = ClientMessage {
        id: RequestId(5),
        request: Request::Hello(Hello::agent("claude")),
    };
    assert_eq!(
        encode(&agent).unwrap(),
        r#"{"id":5,"request":{"type":"hello","protocol":22,"name":"claude","role":"writer","project":null,"kind":"agent"}}"#
    );
}

#[test]
fn optional_fields_may_be_left_out() {
    let message = decode_client(r#"{"id":4,"request":{"type":"subscribe","findings":true}}"#).unwrap();
    assert_eq!(
        message.request,
        Request::Subscribe(Subscription {
            files: false,
            findings: true,
            views: Vec::new(),
        })
    );
    let hello =
        decode_client(r#"{"id":5,"request":{"type":"hello","protocol":22,"name":"a","role":"writer"}}"#)
            .unwrap();
    assert_eq!(hello.request, Request::Hello(Hello::new("a", Role::Writer)));
}

#[test]
fn garbage_is_an_error_with_a_code() {
    let error = decode_client("{not json").unwrap_err();
    assert_eq!(error.code(), "protocol.json");
}

#[test]
fn a_canvas_key_means_one_command_in_every_view() {
    for view in View::ALL {
        let mut taken = std::collections::BTreeMap::new();
        for command in CommandId::ALL {
            let spec = command.spec();
            if let (Some(key), true) = (spec.canvas_key, spec.scope.covers(view)) {
                let other = taken.insert(key, spec.id);
                assert_eq!(other, None, "`{key}` in {view:?} is also {}", spec.id);
            }
        }
    }
}

#[test]
fn a_command_refuses_a_word_or_length_it_does_not_know() {
    let read = |id: &str, name: &str, value: &str| {
        let given = [(name.to_owned(), serde_json::Value::from(value))].into();
        CommandId::read(id, &given).map_err(|e| e.message().to_owned())
    };
    assert!(read("board.via_size", "kind", "blind").is_ok());
    let refused = read("board.via_size", "kind", "deep").unwrap_err();
    assert_eq!(refused, "`kind` is one of through, blind, buried, micro");
    assert!(read("view.grid_step", "step", "50 mil").is_ok());
    assert!(read("view.grid_step", "step", "2.54").is_err());
}
