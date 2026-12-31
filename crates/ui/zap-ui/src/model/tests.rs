use crate::kit::TreeNode;
use crate::theme::Severity;
use zap_base::color::Rgba;
use zap_base::diag::{LineCol, Severity as DiagSeverity};
use zap_base::diag::{Location, Report};
use zap_base::num::{Angle, Nm, Point2};
use zap_client::{Replica, Viewport};
use zap_protocol::scene::{Pick, PickKind, PlacedObject};
use zap_protocol::{
    FileState, MarkState, Participant, ParticipantKind, Presence, Role, SceneSnapshot, ViewKey,
};
use zap_scene::{Circle, Item, Layer, LayerId, LayerRole, PickId, PlanCamera, Scene};

use super::commands::{CommandId, Route, palette, route};
use super::inspector::{Edit, Kind, PlaceField, Section, Value, format_deg, format_mm, inspect};
use super::tree::{dependency_tree, design_tree, file_tree, segments};
use super::*;

const MM: i64 = 1_000_000;

fn report(severity: DiagSeverity, code: &str, file: &str, line: u32, path: Option<&str>) -> Report {
    Report {
        severity,
        code: code.to_owned(),
        message: format!("{code} message"),
        location: Some(Location {
            file: file.to_owned(),
            start: Some(LineCol { line, column: 2 }),
            end: None,
            start_byte: 0,
            end_byte: 0,
        }),
        labels: Vec::new(),
        hints: Vec::new(),
        fixes: Vec::new(),
        path: path.map(str::to_owned),
        trace: Vec::new(),
        args: Vec::new(),
    }
}

fn pick(kind: PickKind, name: &str) -> Pick {
    Pick {
        kind,
        name: name.to_owned(),
    }
}

fn dot(id: u64, x: i64) -> Item {
    Item::new(Circle {
        center: Point2::new(Nm(x * MM), Nm(0)),
        radius: Nm(MM / 2),
    })
    .with_pick(PickId(id))
}

/// A board with `r1` (and its pad `r1.1`) at 0 mm, `u1` at 10 mm, net `VCC` at 20 mm.
fn board() -> SceneSnapshot {
    let mut scene = Scene::new(Rgba::BLACK);
    let mut layer = Layer::new("F.Cu", LayerRole::Copper, Rgba::opaque(200, 120, 40), 1);
    layer.items = vec![dot(1, 0), dot(2, 0), dot(3, 10), dot(4, 20)].into();
    scene.layers.insert(LayerId(1), layer);
    SceneSnapshot::new(
        ViewKey::Board,
        &scene,
        vec![
            (PickId(1), pick(PickKind::Instance, "r1")),
            (PickId(2), pick(PickKind::Pad, "r1.1")),
            (PickId(3), pick(PickKind::Instance, "psu.u1")),
            (PickId(4), pick(PickKind::Net, "VCC")),
        ],
        vec![PlacedObject {
            path: "r1".to_owned(),
            at: Point2::new(Nm(12_700_000), Nm(-3 * MM)),
            rotation: Angle(90_000_000),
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

fn replica() -> Replica {
    let mut replica = Replica::default();
    replica.scenes.insert(ViewKey::Board, board());
    let text = "component Main {\n  let r1 = Resistor(value: 10kΩ ± 1%, package: Chip(I0402))\n  let c = Capacitor(100nF)\n}\n";
    replica.files.insert(
        "src/main.zap".to_owned(),
        FileState {
            path: "src/main.zap".to_owned(),
            text: text.to_owned(),
        },
    );
    replica.findings = vec![
        report(DiagSeverity::Error, "erc.short", "src/main.zap", 1, Some("r1.1")),
        report(DiagSeverity::Warning, "lint.name", "src/main.zap", 2, None),
        report(
            DiagSeverity::Warning,
            "lint.other",
            "src/other.zap",
            0,
            Some("VCC"),
        ),
    ];
    replica
}

/// A file has the sign of its state in Git, a folder the worst of what is in it.
#[test]
fn file_tree_marks_what_changed() {
    let from = "src/old.zap".to_owned();
    let states = [
        ("src/gone.zap", MarkState::Deleted),
        ("src/lib/a.zap", MarkState::Conflicted),
        ("src/new.zap", MarkState::Moved { from }),
        ("srcs.zap", MarkState::Added),
    ];
    let states = states.iter().map(|(p, s)| (*p, s)).collect();
    let paths = [
        "src/gone.zap",
        "src/lib/a.zap",
        "src/new.zap",
        "srcs.zap",
        "zap.toml",
    ];
    let roots = file_tree(paths, &states);
    fn signs(nodes: &[TreeNode], out: &mut Vec<String>) {
        for node in nodes {
            let mark = node.mark.as_ref().map(|m| format!("{} {}", m.sign, m.name));
            out.push(format!("{}: {}", node.label, mark.unwrap_or_default()));
            signs(&node.children, out);
        }
    }
    let mut found = Vec::new();
    signs(&roots, &mut found);
    assert_eq!(
        found,
        [
            "src: ! holds conflicts",
            "lib: ! holds conflicts",
            "a.zap: ! in conflict",
            "gone.zap: D deleted",
            "new.zap: R moved from src/old.zap",
            "srcs.zap: A added",
            "zap.toml: ",
        ]
    );
}
#[test]
fn selections_round_trip_through_row_ids() {
    for selected in [
        Selected::Instance("psu.r[2]".to_owned()),
        Selected::Net("VCC".to_owned()),
        Selected::File("src/main.zap".to_owned()),
    ] {
        assert_eq!(Selected::from_row_id(&selected.row_id()), Some(selected));
    }
    assert_eq!(Selected::from_row_id(tree::INSTANCES_GROUP), None);
    assert_eq!(Selected::from_row_id("dir:src"), None);
}

#[test]
fn within_respects_segment_boundaries() {
    assert!(within("r1", "r1"));
    assert!(within("r1.a", "r1"));
    assert!(within("led[2]", "led"));
    assert!(!within("r10", "r1"));
}

#[test]
fn segments_keep_indices_with_dots_inside() {
    assert_eq!(segments("psu.r[2].a"), vec!["psu", "r[2]", "a"]);
    assert_eq!(segments("x[a.b]"), vec!["x[a.b]"]);
}

#[test]
fn file_tree_lists_folders_first() {
    let paths = ["zap.toml", "src/main.zap", "src/lib/a.zap", "src/b.zap"];
    let roots = file_tree(paths, &Default::default());
    let labels: Vec<&str> = roots.iter().map(|n| n.label.as_ref()).collect();
    assert_eq!(labels, ["src", "zap.toml"]);
    let src = &roots[0];
    let children: Vec<&str> = src.children.iter().map(|n| n.id.as_ref()).collect();
    assert_eq!(children, ["dir:src/lib", "file:src/b.zap", "file:src/main.zap"]);
    assert_eq!(src.children[0].children[0].id.as_ref(), "file:src/lib/a.zap");
}

#[test]
fn the_files_of_dependencies_stand_below_their_names() {
    assert_eq!(dependency_tree(&Default::default()), None);
    let file = |name: &str, path: &str| zap_protocol::DependencyFile {
        name: name.to_owned(),
        path: path.to_owned(),
    };
    let files = [
        ("../blocks/src/load.zap", file("blocks", "src/load.zap")),
        ("../blocks/zap.toml", file("blocks", "zap.toml")),
        ("../common/src/net.zap", file("blocks/common", "src/net.zap")),
    ];
    let files = files.map(|(path, file)| (path.to_owned(), file)).into();
    fn rows(nodes: &[TreeNode], depth: usize, out: &mut Vec<String>) {
        for node in nodes {
            out.push(format!("{}{} = {}", "  ".repeat(depth), node.label, node.id));
            rows(&node.children, depth + 1, out);
        }
    }
    let mut found = Vec::new();
    rows(&[dependency_tree(&files).unwrap()], 0, &mut found);
    assert_eq!(
        found,
        [
            "Dependencies = group:dependencies",
            "  blocks = dependency:blocks",
            "    src = dependency:blocks:src",
            "      load.zap = file:../blocks/src/load.zap",
            "    zap.toml = file:../blocks/zap.toml",
            "  blocks/common = dependency:blocks/common",
            "    src = dependency:blocks/common:src",
            "      net.zap = file:../common/src/net.zap",
        ]
    );
}

#[test]
fn design_tree_builds_the_hierarchy_and_nets() {
    let roots = design_tree(&replica());
    assert_eq!(roots.len(), 2);
    let instances = &roots[0];
    let top: Vec<&str> = instances.children.iter().map(|n| n.id.as_ref()).collect();
    // `psu` is not pickable itself but is the parent of `psu.u1`.
    assert_eq!(top, ["inst:psu", "inst:r1"]);
    assert_eq!(instances.children[0].children[0].id.as_ref(), "inst:psu.u1");
    assert_eq!(instances.detail.as_deref(), Some("2"));
    let nets: Vec<&str> = roots[1].children.iter().map(|n| n.id.as_ref()).collect();
    assert_eq!(nets, ["net:VCC"]);
}

#[test]
fn findings_rows_and_counts() {
    let replica = replica();
    let rows = findings::rows(
        &replica.findings,
        &[("erc.short".to_owned(), "headline".to_owned())].into(),
    );
    assert_eq!(rows[0].severity, Severity::Error);
    assert_eq!(rows[0].headline.as_deref(), Some("headline"));
    assert_eq!(rows[0].location, "src/main.zap:2:3");
    assert_eq!(rows[0].target, Some(("src/main.zap".to_owned(), 1, 2)));
    let counts = findings::counts(&replica.findings);
    assert_eq!((counts.errors, counts.warnings), (1, 2));
    assert_eq!(findings::about(&replica.findings, "r1").len(), 1);
    assert_eq!(findings::in_file(&replica.findings, "src/main.zap").len(), 2);
}

#[test]
fn declaration_values_are_the_standalone_quantities() {
    let text = "  let r: [Resistor; n] = Resistor(value: (v - 1V) / i, tol: 5mA ± 20%, 4.7uF, range: 3V .. 3.6V)\n  let q = 1";
    let d = source::declaration_in("a.zap", text, "r").expect("declared");
    assert_eq!(d.line, 0);
    let values: Vec<(&str, &str)> = d
        .values
        .iter()
        .map(|v| (v.label.as_str(), v.text.as_str()))
        .collect();
    assert_eq!(
        values,
        [("tol", "5mA ± 20%"), ("#1", "4.7uF"), ("range", "3V .. 3.6V")]
    );
    let first = &d.values[0];
    assert_eq!(&text[first.start as usize..first.end as usize], "5mA ± 20%");
    assert!(source::declaration_in("a.zap", text, "s").is_none());
    assert_eq!(source::declared_name("psu.r[3]"), "r");
}

/// Three modules of one file have an `r`, and the panel holds copies of two of them.
#[test]
fn a_declaration_is_that_of_the_module_the_part_stands_in() {
    let text = "board Main(n: Int = 1) title text(\"A {n}\") {\n  let r = Resistor(value: 1kΩ)\n}\nboard Tag() {\n  let r = Resistor(value: 2kΩ)\n}\npanel Array() {\n  let board: {K: module} = of[0]()\n}\n";
    let mut files = replica().files;
    files.get_mut("src/main.zap").unwrap().text = text.to_owned();
    let module = |name: &str, instances: &[&str]| zap_protocol::context::ModuleInfo {
        module: zap_protocol::ModuleName {
            file: "src/main.zap".to_owned(),
            name: name.to_owned(),
        },
        instances: instances.iter().map(|s| (*s).to_owned()).collect(),
    };
    let modules = [
        module("Array", &[""]),
        module("Main", &["board[(0, 0)]", "board[(0, 1)]"]),
        module("Tag", &["board[(1, 0)]", "board[(1, 1)]"]),
    ];
    let find = |path: &str| {
        let found = source::find_declaration(&files, &modules, "src/main.zap", path)?;
        Some((found.line, found.values.first().map(|v| v.text.clone())))
    };
    assert_eq!(find("board[(0, 1)].r"), Some((1, Some("1kΩ".to_owned()))));
    assert_eq!(find("board[(1, 1)].r"), Some((4, Some("2kΩ".to_owned()))));
    assert_eq!(find("board[(1, 1)]"), Some((7, None)));
    // What the project does not declare has no place in it, though something else has its name.
    assert_eq!(find("board[(1, 1)].x"), None);
    assert_eq!(find("board[(1, 1)].r.r"), None);
}

#[test]
fn inspector_of_a_placed_part() {
    let replica = replica();
    let inspector = inspect(
        &replica,
        "src/main.zap",
        &Selected::Instance("r1".to_owned()),
        None,
        &Default::default(),
    );
    assert_eq!(inspector.kind, Kind::Instance);
    let sections: Vec<Section> = inspector.groups.iter().map(|g| g.section).collect();
    let general = Section::General(Kind::Instance);
    assert_eq!(
        sections,
        [
            general,
            Section::Parameters,
            Section::Placement,
            Section::Findings
        ]
    );
    let placement = &inspector.groups[2];
    match &placement.rows[0].value {
        Value::Quantity { text, edit, .. } => {
            assert_eq!(text, "12.7mm");
            assert!(matches!(
                edit,
                Edit::Place {
                    field: PlaceField::X,
                    ..
                }
            ));
        }
        other => panic!("expected a quantity, got {other:?}"),
    }
    let declaration = &inspector.groups[1];
    let value = declaration
        .rows
        .iter()
        .find(|r| r.name.as_deref() == Some("value"))
        .expect("value row");
    match &value.value {
        Value::Quantity {
            text,
            edit: Edit::Source { file, start, end },
            ..
        } => {
            assert_eq!(text, "10kΩ ± 1%");
            assert_eq!(file, "src/main.zap");
            assert_eq!(
                &replica.files["src/main.zap"].text[*start as usize..*end as usize],
                text
            );
        }
        other => panic!("expected a source quantity, got {other:?}"),
    }
}

#[test]
fn inspector_of_files_and_nets() {
    let replica = replica();
    let file = inspect(
        &replica,
        "src/main.zap",
        &Selected::File("src/main.zap".to_owned()),
        None,
        &Default::default(),
    );
    assert_eq!(file.groups[0].rows.len(), 3);
    assert_eq!(file.groups[1].rows.len(), 2);
    let net = inspect(
        &replica,
        "src/main.zap",
        &Selected::Net("VCC".to_owned()),
        None,
        &Default::default(),
    );
    assert_eq!(net.kind, Kind::Net);
    assert_eq!(net.groups.len(), 2);
}

#[test]
fn layers_have_a_word_for_what_they_are() {
    let word = |name: &str| layer_word(name).map(|w| w.to_string());
    assert_eq!(word("Silk.Top").as_deref(), Some("Silkscreen, top"));
    assert_eq!(word("mask_bottom").as_deref(), Some("Solder mask, bottom"));
    assert_eq!(word("Drill.plated").as_deref(), Some("Plated holes"));
    assert_eq!(word("top").as_deref(), Some("Copper, top"));
    assert_eq!(word("L2").as_deref(), Some("Copper"));
    assert_eq!(word("Carbon"), None);
}

#[test]
fn lengths_and_angles_print_readably() {
    assert_eq!(format_mm(Nm(12_700_000)), "12.7mm");
    assert_eq!(format_mm(Nm(-3 * MM)), "-3mm");
    assert_eq!(format_mm(Nm(1)), "0.000001mm");
    assert_eq!(format_deg(90_000_000), "90deg");
    assert_eq!(format_deg(-22_500_000), "-22.5deg");
}

#[test]
fn a_toast_says_how_the_tests_went() {
    use super::findings::tested;
    use zap_protocol::testing::{TestInfo, TestOutcome, TestReport, TestSummary};

    let of = |outcomes: &[TestOutcome]| {
        let tests = outcomes.iter().enumerate().map(|(i, outcome)| TestInfo {
            name: format!("T{i}"),
            subject: "Main".to_owned(),
            location: None,
            outcome: *outcome,
            runs: Vec::new(),
        });
        let tests: Vec<TestInfo> = tests.collect();
        tested(&TestReport {
            summary: TestSummary::of(&tests),
            tests,
            findings: Vec::new(),
        })
    };
    let (passed, failed) = (TestOutcome::Passed, TestOutcome::Failed);
    assert_eq!(of(&[]).0, Severity::Info);
    assert_eq!(
        of(&[passed, passed]),
        (Severity::Success, "Tests passed".into(), "2 passed".into())
    );
    let (severity, _, body) = of(&[passed, failed, TestOutcome::NotRun]);
    assert_eq!(
        (severity, &*body),
        (Severity::Error, "1 passed, 1 failed, 1 not run: T1")
    );
    assert_eq!(of(&[passed, TestOutcome::Undecided]).0, Severity::Warning);
}

#[test]
fn commands_route_by_id() {
    for command in CommandId::ALL {
        assert_eq!(route(command.id()), Some(Route::Command(command)));
    }
    assert_eq!(
        route("open:src/main.zap"),
        Some(Route::Open("src/main.zap".to_owned()))
    );
    assert_eq!(route("open:"), None);
    assert_eq!(route("nope"), None);
    let viewer: Vec<_> = palette(Role::Viewer).into_iter().map(|c| c.id).collect();
    assert!(!viewer.iter().any(|id| id.as_ref() == "edit.undo"));
    let writer: Vec<_> = palette(Role::Writer).into_iter().map(|c| c.id).collect();
    assert!(writer.iter().any(|id| id.as_ref() == "edit.undo"));
    assert!(!writer.iter().any(|id| id.as_ref() == "workspace.palette"));
}

#[test]
fn a_probe_has_its_tip_on_the_longest_line_of_the_net() {
    let mut snapshot = board();
    let net = snapshot.picks.iter().find(|(_, p)| p.kind == PickKind::Net);
    let (pick, name) = net.map(|(id, p)| (*id, p.name.clone())).expect("a net");
    let mut scene = snapshot.to_scene();
    let line = |x: i64| {
        let points = [0, x].map(|x| zap_base::num::Point2::new(zap_base::num::Nm(x), zap_base::num::Nm(0)));
        let line = zap_scene::Polyline {
            points: points.to_vec(),
            width: zap_base::num::Nm(100),
            cap: zap_scene::Cap::Round,
            closed: false,
        };
        let mut item = zap_scene::Item::new(line);
        item.pick = Some(pick);
        item
    };
    let layer = scene.layers.values_mut().find(|l| l.visible).expect("a layer");
    // Longer than the board of the other tests.
    layer.items = vec![line(100_000_000), line(900_000_000)].into();
    snapshot.layers.clear();
    let red = Rgba::opaque(255, 0, 0);
    let nets = [
        (vec!["v3".to_owned(), name], red),
        (vec!["nowhere".to_owned()], red),
    ];
    overlay::probe_tips(&mut scene, &snapshot, nets.into_iter(), Rgba::WHITE);
    let (_, top) = scene.draw_order().pop().expect("a layer");
    let centers = top.items.iter().map(|i| match &i.shape {
        zap_scene::Shape::Circle(c) => (c.center.x.0, i.style.color),
        other => panic!("{other:?}"),
    });
    let expected = [(450_000_000, Some(Rgba::WHITE)), (450_000_000, Some(red))];
    assert_eq!(centers.collect::<Vec<_>>(), expected);
}

#[test]
fn overlay_adds_a_layer_for_marked_objects_only() {
    let snapshot = board();
    let mut scene = snapshot.to_scene();
    let before = scene.layers.len();
    let red = Rgba::opaque(255, 0, 0);
    overlay::apply(
        &mut scene,
        &snapshot,
        &[overlay::Mark {
            names: vec!["r1".to_owned()],
            color: red,
            on_copper: true,
            except: Default::default(),
            sources: Default::default(),
        }],
    );
    assert_eq!(scene.layers.len(), before + 1);
    let (_, top) = scene.draw_order().pop().expect("a layer");
    assert_eq!(top.name, overlay::LAYER_NAME);
    // The instance and its pad.
    assert_eq!(top.items.len(), 2);
    assert!(top.items.iter().all(|i| i.style.color == Some(red)));
    let mut untouched = snapshot.to_scene();
    overlay::apply(
        &mut untouched,
        &snapshot,
        &[overlay::Mark {
            names: vec!["zz".to_owned()],
            color: red,
            on_copper: true,
            except: Default::default(),
            sources: Default::default(),
        }],
    );
    assert_eq!(untouched, snapshot.to_scene());
}

/// What a tool draws is seen over the mark of the net it is drawn on.
#[test]
fn a_mark_lies_below_what_a_tool_draws() {
    let snapshot = board();
    let mut scene = snapshot.to_scene();
    let z = scene.layers.values().map(|l| l.z).max().unwrap();
    let draft = Layer::new("draft", LayerRole::Drawing, Rgba::WHITE, z + 1);
    scene.layers.insert(LayerId(9000), draft);
    let mark = overlay::Mark {
        names: vec!["r1".to_owned()],
        color: Rgba::opaque(255, 0, 0),
        on_copper: true,
        except: Default::default(),
        sources: Default::default(),
    };
    overlay::apply(&mut scene, &snapshot, &[mark]);
    let order: Vec<&str> = scene.draw_order().iter().map(|(_, l)| l.name.as_str()).collect();
    assert_eq!(order[order.len() - 2..], [overlay::LAYER_NAME, "draft"]);
}

/// The sheet inside an open block stays readable when the block is selected.
#[test]
fn a_marked_open_block_is_not_filled() {
    let snapshot = board();
    let mut scene = snapshot.to_scene();
    let (pick, _) = snapshot
        .picks
        .iter()
        .find(|(_, pick)| pick.name == "r1")
        .expect("r1");
    let corners = [(0, 0), (MM, 0), (MM, MM)].map(|(x, y)| Point2::new(Nm(x), Nm(y)));
    let area = zap_scene::Polygon {
        outer: corners.into(),
        holes: Vec::new(),
    };
    let edge = zap_scene::Polyline {
        points: corners.to_vec(),
        width: Nm(MM / 10),
        cap: zap_scene::Cap::Butt,
        closed: true,
    };
    let gray = Rgba::opaque(40, 40, 40);
    let mut layer = Layer::new(zap_scene::schematic::FRAMES, LayerRole::Drawing, gray, 1);
    layer.items = vec![Item::new(area).with_pick(*pick), Item::new(edge).with_pick(*pick)].into();
    scene.layers = [(snapshot.layers[0].id, layer)].into();
    let mark = overlay::Mark {
        names: vec!["r1".to_owned()],
        color: Rgba::opaque(255, 0, 0),
        on_copper: true,
        except: Default::default(),
        sources: Default::default(),
    };
    overlay::apply(&mut scene, &snapshot, &[mark]);
    let (_, top) = scene.draw_order().pop().expect("a layer");
    assert_eq!(top.name, overlay::LAYER_NAME);
    let shapes: Vec<_> = top.items.iter().map(|item| &item.shape).collect();
    assert!(
        matches!(shapes[..], [zap_scene::Shape::Polyline(_)]),
        "{shapes:?}"
    );
}
#[test]
fn a_tried_model_stands_in_for_the_body_of_its_part() {
    use zap_protocol::query::{ModelInfo, ModelPins, ModelPlacement, ModelShape};
    use zap_scene::{Body, Mesh, MeshId, Transform3};
    let documents = ["mech/Case.STEP", "models/usb.step", "zap.toml"].map(str::to_owned);
    assert_eq!(fit::files(&documents, ""), ["mech/Case.STEP", "models/usb.step"]);
    assert_eq!(fit::files(&documents, "case mech"), ["mech/Case.STEP"]);

    let placement = |z: i64| ModelPlacement {
        at_nm: [0, 0, MM],
        rot_udeg: [90 * MM, 0, z],
        size_nm: [2 * MM, 1_250_000, MM],
        rests_on: "contacts".to_owned(),
        on_board: Some(([12 * MM, 0, 2 * MM], [90 * MM, 0, z])),
    };
    let tried = fit::Fit {
        part: "r1".to_owned(),
        info: std::rc::Rc::new(ModelInfo {
            path: "models/usb.step".to_owned(),
            parts: 1,
            triangles: 1,
            units: Vec::new(),
            notes: Vec::new(),
            pins: Some(ModelPins {
                footprint: "Land".to_owned(),
                matched: 2,
                pads: 2,
                extra: 0,
            }),
            placements: vec![placement(0), placement(180 * MM)],
            shapes: vec![ModelShape {
                color: None,
                positions_um: vec![[0, 0, 0], [1500, 0, 0], [0, 1000, 0]],
                indices: vec![0, 1, 2],
            }],
        }),
        choice: 0,
    };
    let next = tried.turned(1);
    assert_eq!(
        (next.choice, next.turned(1).choice, tried.turned(-1).choice),
        (1, 0, 1)
    );
    assert_eq!(next.title(), "Placement 2 of 2");
    assert_eq!(
        next.reasons(),
        [
            "Pins on 2 of 2 pads of Land",
            "Rests on: contacts, 2 × 1.25 × 1 mm",
            "Turned 90°, 0°, 180°, at 0, 0, 1 mm"
        ]
    );

    let snapshot = board();
    let mut scene = snapshot.to_scene();
    scene.meshes.insert(MeshId(7), Mesh::default().into());
    let body = |pick| Body {
        mesh: MeshId(7),
        transform: Transform3::IDENTITY,
        color: Rgba::BLACK,
        visible: true,
        pick: Some(PickId(pick)),
        source: None,
    };
    scene.bodies = vec![body(1), body(3)];
    next.show(&mut scene, &snapshot);
    let [other, shown] = scene.bodies.as_slice() else {
        panic!("{:?}", scene.bodies);
    };
    assert_eq!((other.pick, shown.pick), (Some(PickId(3)), Some(PickId(1))));
    assert_eq!(shown.transform.translation, [Nm(12 * MM), Nm(0), Nm(2 * MM)]);
    assert_eq!(shown.transform.rotation[2], Angle(180 * MM));
    let [_, x, _] = scene.meshes[&shown.mesh].positions[..] else {
        panic!("three corners");
    };
    assert!((x[0] - 1.5).abs() < 1e-6, "in millimeters: {x:?}");
}

#[test]
fn the_design_joins_the_inspector_as_a_tree() {
    use zap_protocol::query::{
        BoundInfo, FieldExplanation, InspectKind, InspectNode, InspectSection, Inspection, SectionKind,
    };
    let r = replica();
    let node =
        |kind, name: &str, path: &str, label: Option<&str>, value: Option<&str>, children| InspectNode {
            kind,
            name: name.to_owned(),
            path: path.to_owned(),
            label: label.map(str::to_owned),
            value: value.map(str::to_owned),
            empty: false,
            children,
        };
    let design = Inspection {
        path: "r1".to_owned(),
        component: Some("Resistor".to_owned()),
        label: Some("Resistor, fixed".to_owned()),
        purposes: Vec::new(),
        limits: Some(zap_protocol::query::LimitsInfo {
            known: "datasheet".to_owned(),
            source: Some("ds page 4".to_owned()),
            open: vec!["a".to_owned()],
        }),
        sections: vec![
            InspectSection {
                kind: SectionKind::Parameters,
                nodes: vec![
                    node(
                        InspectKind::Parameter,
                        "value",
                        "r1.value",
                        Some("Resistance"),
                        Some("10kΩ ± 1%"),
                        Vec::new(),
                    ),
                    node(
                        InspectKind::Parameter,
                        "power",
                        "r1.power",
                        None,
                        Some("0W .. 0.1W"),
                        Vec::new(),
                    ),
                ],
            },
            InspectSection {
                kind: SectionKind::Ports,
                nodes: vec![node(
                    InspectKind::Port,
                    "a",
                    "r1.a",
                    Some("Terminal A"),
                    None,
                    vec![node(
                        InspectKind::Field,
                        "voltage",
                        "r1.a.voltage",
                        Some("Voltage"),
                        Some("3.3V"),
                        Vec::new(),
                    )],
                )],
            },
        ],
    };
    let inspected = |technical| {
        let selected = Selected::Instance("r1".to_owned());
        let mut model = inspect(&r, "src/main.zap", &selected, None, &Default::default());
        inspector::add_inspection(&mut model, &design, technical);
        model
    };
    let model = inspected(false);
    let parameters = &model.group(Section::Parameters).expect("parameters").rows;
    let names: Vec<_> = parameters.iter().map(|r| r.name.as_deref()).collect();
    assert_eq!(names, [Some("value"), Some("power")]);
    assert_eq!(parameters[0].label.as_deref(), Some("Resistance"));
    // Still edits the source, and knows which field to explain.
    assert!(matches!(
        &parameters[0].value,
        Value::Quantity { edit: Edit::Source { .. }, path: Some(path), .. } if path == "r1.value"
    ));
    let order: Vec<Section> = model.groups.iter().map(|g| g.section).collect();
    assert!(order.is_sorted(), "{order:?}");

    let ports = |model: &inspector::Inspector, open: &[&str], why: Option<(&str, &[inspector::Row])>| {
        let open = open.iter().map(|id| (*id).to_owned()).collect();
        let sections = model.lines(&open, why);
        let (_, lines) = sections
            .into_iter()
            .find(|(section, _)| *section == Section::Ports)
            .expect("ports");
        lines
            .iter()
            .map(|l| (l.depth, l.row.said().to_string(), l.open))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ports(&model, &[], None),
        [(0, "a, Terminal A".to_owned(), Some(false))]
    );
    assert_eq!(
        ports(&model, &["ports/a"], None),
        [
            (0, "a, Terminal A".to_owned(), Some(true)),
            (1, "voltage, Voltage".to_owned(), None),
        ]
    );
    assert_eq!(
        ports(&inspected(true), &["ports/a"], None),
        [(0, "a".to_owned(), Some(true)), (1, "voltage".to_owned(), None)],
        "technical names only, the same rows open"
    );

    let why = inspector::derivation(&FieldExplanation {
        path: "r1.a.voltage".to_owned(),
        value: "3.3V".to_owned(),
        top: "voltage".to_owned(),
        bounds: vec![BoundInfo {
            set: "3.3V".to_owned(),
            origin: "stated".to_owned(),
            reason: None,
            location: None,
            source: Some("vcc: Supply(3.3V)".to_owned()),
        }],
        superseded: Vec::new(),
        replacements: Vec::new(),
        prefers: Vec::new(),
        linked: Vec::new(),
    });
    assert!(matches!(&why[0].value, Value::Text(t) if t.contains("Supply(3.3V)")));
    let lines = ports(&model, &["ports/a"], Some(("r1.a.voltage", &why)));
    assert_eq!(
        lines[2],
        (2, "stated".to_owned(), None),
        "under the field it explains"
    );
}
#[test]
fn a_click_on_copper_finds_the_track_under_it() {
    use zap_protocol::query::{LayoutInfo, NodeInfo, TrackInfo};
    let node = |x: i64, y: i64| NodeInfo {
        name: String::new(),
        at: Some((x, y)),
        pad: false,
        via: false,
    };
    let track = |name: &str, net: &str, nodes: Vec<NodeInfo>| TrackInfo {
        name: name.to_owned(),
        net: Some(net.to_owned()),
        width_nm: Some(400_000),
        nodes,
        complete: true,
    };
    let layout = LayoutInfo {
        statements: Vec::new(),
        tracks: vec![
            track(
                "t1",
                "vin",
                vec![node(0, 0), node(10 * MM, 0), node(10 * MM, 10 * MM)],
            ),
            track("t2", "vin", vec![node(0, 5 * MM), node(5 * MM, 5 * MM)]),
            track("t3", "gnd", vec![node(0, MM), node(10 * MM, MM)]),
        ],
        layers: vec!["top".to_owned(), "bottom".to_owned()],
        conflicts: Vec::new(),
    };
    let at = |x: i64, y: i64| Point2::new(Nm(x), Nm(y));
    let find = |net, p| tracks::track_at(&layout, net, p, Nm(10_000));
    assert_eq!(find(Some("vin"), at(5 * MM, 150_000)).as_deref(), Some("t1"));
    assert_eq!(
        find(Some("vin"), at(10 * MM + 100_000, 7 * MM)).as_deref(),
        Some("t1"),
        "second segment"
    );
    assert_eq!(find(Some("vin"), at(2 * MM, 5 * MM)).as_deref(), Some("t2"));
    assert_eq!(
        find(Some("vin"), at(5 * MM, MM)),
        None,
        "gnd's track is not vin's"
    );
    assert_eq!(find(None, at(5 * MM, MM)).as_deref(), Some("t3"));
    assert_eq!(find(Some("vin"), at(5 * MM, 3 * MM)), None);
    let mut scene = Scene::new(Rgba::BLACK);
    assert!(tracks::highlight(&mut scene, &layout, "t1", Rgba::WHITE));
    assert!(!tracks::highlight(&mut scene, &layout, "t9", Rgba::WHITE));
    assert_eq!(scene.layers.len(), 1);
}

#[test]
fn world_points_are_placed_through_the_camera() {
    let camera = PlanCamera::new(Point2::ORIGIN, Nm(100_000));
    let viewport = Viewport {
        width: 200,
        height: 100,
    };
    assert_eq!(
        labels::to_screen(&camera, viewport, Point2::new(Nm(MM), Nm(MM))),
        (110.0, 40.0)
    );
}

#[test]
fn orbit_turns_almost_over_the_poles() {
    let mut camera = orbit::fit(&board().to_scene());
    orbit::orbit(&mut camera, 0.0, 1000.0);
    assert_eq!(camera.elevation, Angle(89_000_000));
    orbit::orbit(&mut camera, 0.0, -1000.0);
    assert_eq!(camera.elevation, Angle(-89_000_000));
    orbit::zoom(&mut camera, 0.0);
    assert_eq!(camera.distance, Nm(MM));
}

#[test]
fn all_of_what_is_high_is_in_sight() {
    let mm = |v: f32| (f64::from(v) * 1e6) as i64;
    let [w, h, z] = [25.0f32, 16.0, 40.0];
    let mut scene = board().to_scene();
    scene.layers.clear();
    let corner = |i: usize| [0, 1, 2].map(|k| if i >> k & 1 == 0 { 0.0 } else { [w, h, z][k] });
    let mesh = zap_scene::Mesh {
        positions: (0..8).map(corner).collect(),
        indices: vec![0, 1, 2],
        prism: None,
    };
    scene.meshes.insert(zap_scene::MeshId(1), mesh.into());
    scene.bodies.push(zap_scene::Body {
        mesh: zap_scene::MeshId(1),
        transform: zap_scene::Transform3::IDENTITY,
        color: Rgba::BLACK,
        visible: true,
        pick: None,
        source: None,
    });
    for side in ["", "top", "bottom", "front", "back", "left", "right"] {
        let camera = orbit::look_from(&scene, side);
        assert_eq!(camera.target.map(|v| v.0), [w, h, z].map(|v| mm(v / 2.0)));
        let (sin, cos) = (camera.azimuth.0 as f64 / 1e6).to_radians().sin_cos();
        let (up, along) = (camera.elevation.0 as f64 / 1e6).to_radians().sin_cos();
        for i in 0..8 {
            let at = corner(i);
            let [x, y, z] = [0, 1, 2].map(|k| mm(at[k]) as f64 - camera.target[k].0 as f64);
            let nearer = x * cos + y * sin;
            let depth = camera.distance.0 as f64 - (nearer * along + z * up);
            let half = depth * 22.5f64.to_radians().tan();
            assert!((y * cos - x * sin).abs() < half, "{side}: corner {i}");
            assert!((z * along - nearer * up).abs() < half, "{side}: corner {i}");
        }
    }
}

#[test]
fn a_section_is_looked_at_from_the_side_that_is_cut_off() {
    let scene = board().to_scene();
    let azimuth = |side: &str, axis: usize| {
        let mut camera = orbit::look_from(&scene, side);
        orbit::face_cut(&mut camera, axis);
        camera.azimuth
    };
    // What lies beyond the cut goes: its face looks along the axis.
    assert_eq!(azimuth("left", 0), azimuth("right", 0));
    assert_eq!(azimuth("front", 1), Angle(90_000_000));
    assert_eq!(azimuth("back", 1), Angle(90_000_000));
    let mut below = orbit::look_from(&scene, "bottom");
    orbit::face_cut(&mut below, 2);
    assert_eq!(below.elevation, Angle(90_000_000));
}

#[test]
fn proposals_say_whose_why_and_what() {
    use zap_protocol::{
        ParticipantId, PropertyChange, Proposal, ProposalId, ProposalReason, Revision, Transaction,
        TransactionState,
    };
    let change = |property: &str, before: Option<&str>, after: Option<&str>| PropertyChange {
        file: "src/main.zap".to_owned(),
        path: "Main.r1".to_owned(),
        property: property.to_owned(),
        before: before.map(str::to_owned),
        after: after.map(str::to_owned),
    };
    let mut r = replica();
    r.proposals = vec![Proposal {
        id: ProposalId(3),
        transaction: Transaction {
            author: ParticipantId::new("claude"),
            base: Revision(1),
            ops: Vec::new(),
            state: TransactionState::Proposed,
            intent: Some("stronger pull-up".to_owned()),
        },
        reason: ProposalReason::Conflict,
        conflicts: Vec::new(),
        changes: vec![
            change("value.arguments.value", Some("value: 10kΩ"), Some("value: 22kΩ")),
            change("", Some("let r1 = Resistor()"), None),
            change("", None, Some(&"x ".repeat(100))),
        ],
    }];
    let rows = crate::model::proposals::proposals(&r);
    assert_eq!(rows[0].title, "claude: stronger pull-up");
    assert_eq!(rows[0].reason, "someone else changed the same first");
    assert_eq!(rows[0].changes[0], "Main.r1 value: 10kΩ → 22kΩ");
    assert_eq!(rows[0].changes[1], "Main.r1: removed");
    assert!(rows[0].changes[2].ends_with('…') && rows[0].changes[2].len() < 80);
    assert_eq!(status::status(&r, None).proposals, 1);
}

#[test]
fn status_counts_and_presence_marks() {
    let mut replica = replica();
    let color = Rgba::opaque(10, 20, 30);
    replica.participants = vec![
        Participant {
            name: "charlie".to_owned(),
            role: Role::Writer,
            kind: ParticipantKind::Human,
            rights: zap_protocol::Rights::of(zap_protocol::Level::Write),
            color,
            presence: Presence::default(),
        },
        Participant {
            name: "agent".to_owned(),
            role: Role::Viewer,
            kind: ParticipantKind::Agent,
            rights: zap_protocol::Rights::of(zap_protocol::Level::Propose),
            color,
            presence: Presence {
                selection: vec!["r1".to_owned()],
                view: Some(ViewKey::Board),
                viewport: None,
                file: None,
            },
        },
    ];
    let s = status::status(&replica, None);
    assert_eq!(s.participants.len(), 2);
    assert!(s.participants[1].agent && !s.participants[0].agent);
    assert_eq!(s.counts.errors, 1);
    let marks = status::presence_marks(&replica, None);
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].names, ["r1"]);
}

#[test]
fn a_participant_says_where_it_is_and_what_it_has_selected() {
    let mut row = status::ParticipantRow {
        name: "ada".to_owned(),
        level: zap_protocol::Level::Write,
        color: Rgba::opaque(1, 2, 3),
        you: false,
        agent: false,
        selection: Vec::new(),
        view: None,
        file: None,
    };
    let label = |row: &status::ParticipantRow| status::place_label(row).map(|l| l.to_string());
    assert_eq!(label(&row), None);
    row.file = Some("src/main.zap".to_owned());
    assert_eq!(label(&row).unwrap(), "src/main.zap");
    row.view = Some(ViewKey::Board);
    row.selection = ["r1", "r2"].map(str::to_owned).to_vec();
    assert_eq!(label(&row).unwrap(), "Board: r1, r2");
    row.view = Some(ViewKey::Schematic {
        sheet: "ldo".to_owned(),
    });
    row.selection = ["a", "b", "c", "d", "e"].map(str::to_owned).to_vec();
    assert_eq!(label(&row).unwrap(), "Schematic, sheet ldo: a, b, c and 2 more");
}

#[test]
fn syntax_classes_cover_keywords_quantities_and_types() {
    let text = "// c\nlet r = Resistor(10kΩ ± 1%)";
    let classes = syntax::classes(text);
    let named: Vec<(&str, &str)> = classes.iter().map(|(r, c)| (&text[r.clone()], *c)).collect();
    for wanted in [
        ("// c", "comment"),
        ("let", "keyword"),
        ("Resistor", "type"),
        ("10kΩ", "quantity"),
        ("±", "operator"),
    ] {
        assert!(named.contains(&wanted), "{wanted:?} in {named:?}");
    }
}

#[test]
fn the_server_refines_the_names_until_they_change() {
    let source = "module Main() {\n  net sw\n  let x = sw\n  let r = Part(1)\n}\n";
    let at = |text: &str, word: &str| text.rfind(word).unwrap();
    let span = |word: &str, class| {
        (
            at(source, word) as u32,
            (at(source, word) + word.len()) as u32,
            class,
        )
    };
    let tokens = zap_protocol::query::SourceTokens {
        classes: vec![
            "net".to_owned(),
            "component".to_owned(),
            "of a newer server".to_owned(),
        ],
        // The last two are wrong on purpose: no class can replace a keyword, an unknown one is left out.
        tokens: vec![span("sw", 0), span("Part", 1), span("let", 1), span("Main", 2)],
    };
    let mut highlights = syntax::Highlights::default();
    highlights.set_text(source);
    let class = |h: &syntax::Highlights, text: &str, word: &str| {
        let start = at(text, word);
        h.classes()
            .iter()
            .find(|(r, _)| *r == (start..start + word.len()))
            .map(|(_, c)| *c)
    };
    assert_eq!(class(&highlights, source, "Part"), Some("type"));
    assert_eq!(class(&highlights, source, "sw"), None);
    highlights.set_names(source, &tokens);
    assert_eq!(class(&highlights, source, "Part"), Some("component"));
    assert_eq!(class(&highlights, source, "sw"), Some("net"));
    assert_eq!(class(&highlights, source, "let"), Some("keyword"));
    assert_eq!(class(&highlights, source, "Main"), Some("module"));

    // Typing in front moves them, typing in one drops it until the next answer.
    let longer = source.replacen("module", "// ±\nmodule", 1);
    highlights.set_text(&longer);
    assert_eq!(class(&highlights, &longer, "Part"), Some("component"));
    let renamed = longer.replace("Part", "Party");
    highlights.set_text(&renamed);
    assert_eq!(class(&highlights, &renamed, "Party"), Some("type"));
    assert_eq!(class(&highlights, &renamed, "sw"), Some("net"));

    // An answer about the server's text reaches a buffer that is ahead of it.
    let ahead = source.replace("Part", "Party");
    highlights.set_text(&ahead);
    highlights.set_names(source, &tokens);
    assert_eq!(class(&highlights, &ahead, "Party"), Some("type"));
    assert_eq!(class(&highlights, &ahead, "sw"), Some("net"));
    assert!(
        highlights
            .classes()
            .windows(2)
            .all(|w| w[0].0.end <= w[1].0.start)
    );
}
#[test]
fn scripts_read_views_selections_and_files() {
    let args = [
        ("view", "3d"),
        ("select", "net:VCC"),
        ("open", "src/main.zap:12"),
        ("panel", "findings,log"),
        ("renderer", "code"),
    ];
    let get = |name: &str| {
        args.iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| (*v).to_owned())
    };
    let script = script::Script::read(get);
    assert_eq!(script.view, Some(CommandId::Toggle3d));
    assert_eq!(script.select, Some(Selected::Net("VCC".to_owned())));
    assert_eq!(script.open, Some(("src/main.zap".to_owned(), Some(11))));
    assert_eq!(script.panels, ["findings", "log"]);
    assert_eq!(script.renderer, Some(zap_base::files::Renderer::Code));
    let plain = script::Script::read(|name| (name == "select").then(|| "psu.r1".to_owned()));
    assert_eq!(plain.select, Some(Selected::Instance("psu.r1".to_owned())));
    assert!(script::Script::read(|_| None).is_empty());
}

fn catalog_entry(path: &str, params: &[(&str, &str, Option<&str>)]) -> zap_protocol::op::CatalogEntry {
    zap_protocol::op::CatalogEntry {
        path: path.to_owned(),
        name: path.rsplit("::").next().unwrap_or(path).to_owned(),
        doc: String::new(),
        params: params
            .iter()
            .map(|(name, ty, default)| zap_protocol::op::CatalogParam {
                name: (*name).to_owned(),
                ty: (*ty).to_owned(),
                default: default.map(str::to_owned),
                doc: String::new(),
            })
            .collect(),
        ports: vec!["a".to_owned(), "b".to_owned()],
    }
}

#[test]
fn insert_finds_parts_and_asks_for_their_parameters() {
    use super::insert::{FieldKind, args, fields, matches};
    let catalog = vec![
        catalog_entry("std::parts::ResistorArray", &[]),
        catalog_entry(
            "std::passive::Resistor",
            &[
                ("symbol", "Symbol", Some("Resistor")),
                ("package", "Package", Some("Unspecified")),
                ("value", "Resistance", None),
            ],
        ),
        catalog_entry("std::passive::Capacitor", &[]),
    ];
    let found: Vec<&str> = matches(&catalog, "resistor")
        .iter()
        .map(|e| e.path.as_str())
        .collect();
    assert_eq!(found, ["std::passive::Resistor", "std::parts::ResistorArray"]);
    assert!(matches(&catalog, "zzz").is_empty());

    let mut regulator = catalog_entry("std::parts::Ap2112k33", &[]);
    regulator.doc = "A 3.3 V, 600 mA LDO regulator.".to_owned();
    let mut chip = catalog_entry("std::parts::Abc", &[]);
    chip.doc = "A microcontroller for 3.3 V with a regulator of its own.".to_owned();
    let doc = [chip, regulator];
    let names = |query| {
        matches(&doc, query)
            .iter()
            .map(|e| e.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names("regulator"),
        ["Ap2112k33", "Abc"],
        "what a part is comes first in its text"
    );
    assert_eq!(names("3.3V ldo"), ["Ap2112k33"]);
    let form = fields(&catalog[1]);
    let names: Vec<&str> = form.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["value", "package"], "open parameters first, no symbol");
    assert!(matches!(form[0].kind, FieldKind::Quantity { unit: "Ω", .. }));
    assert_eq!(form[1].kind, FieldKind::Text);
    assert_eq!(
        args(&form, &["1kΩ".to_owned(), "Unspecified".to_owned()]),
        vec![("value".to_owned(), "1kΩ".to_owned())]
    );
    assert!(args(&form, &[" ".to_owned(), String::new()]).is_empty());
}

#[test]
fn a_finding_offers_the_one_change_it_brings_along() {
    use zap_base::diag::{ReportEdit, ReportFix};
    let mut found = report(
        DiagSeverity::Warning,
        "erc.obligation_implicit",
        "src/main.zap",
        3,
        None,
    );
    let fix = |file: &str| ReportFix {
        message: "add it".to_owned(),
        edits: vec![ReportEdit {
            location: Some(Location {
                file: file.to_owned(),
                start: None,
                end: None,
                start_byte: 7,
                end_byte: 7,
            }),
            replacement: "  purpose(r1, PullUp(sda))\n".to_owned(),
        }],
    };
    let ours = |file: &str| file.starts_with("src/");
    assert_eq!(findings::text_fix(&found, ours), None);
    found.fixes = vec![fix("src/main.zap")];
    let offered = findings::text_fix(&found, ours).unwrap();
    assert_eq!(offered.label, "Write `purpose(r1, PullUp(sda))`");
    assert_eq!(offered.files.len(), 1);
    // Another way to settle it is a choice, and std is nobody's to change here.
    found.fixes.push(fix("src/main.zap"));
    assert_eq!(findings::text_fix(&found, ours), None);
    found.fixes = vec![fix("std/passive.zap")];
    assert_eq!(findings::text_fix(&found, ours), None);
}

#[test]
fn the_form_of_a_real_part_shows_no_code() {
    let params = [
        ("part", "PartId", Some("PartId { mpn: \"AP2112K\" }")),
        ("package", "Package", Some("Sot { pins: 5 }")),
        ("limit", "Current", Some("600mA")),
    ];
    let form = super::insert::fields(&catalog_entry("std::parts::Ap2112k33", &params));
    let names: Vec<&str> = form.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["package", "limit"]);
}

#[test]
fn a_free_name_and_an_argument_come_from_the_source() {
    use zap_protocol::op::{ObjectPath, Operation};
    let resistor = build::catalog_part("Resistor").expect("in the catalog");
    let without = "use std::units::*\nuse std::net::Net\n\ncomponent Main {\n  port vin: Net\n}\n";
    assert_eq!(build::free_name(without, resistor.prefix), "r1");
    let with_r =
        "use std::passive::Resistor\ncomponent Main {\n  let r1 = Resistor()\n  let r10 = Resistor()\n}\n";
    assert_eq!(build::free_name(with_r, "r"), "r2");
    assert_eq!(
        build::set_argument("Main", "r_top", "value", "10kΩ ± 1%"),
        Operation::SetArgument {
            instance: ObjectPath::new(["Main", "r_top"]),
            param: "value".to_owned(),
            value_text: "10kΩ ± 1%".to_owned(),
        }
    );
    assert_eq!(
        build::called_component("let r_top = Resistor()"),
        Some("Resistor")
    );
    assert_eq!(build::called_component("let x = 3"), None);
}
#[test]
fn an_instance_without_its_value_gets_an_argument_field() {
    let mut r = replica();
    let text = "component Main {\n  let r1 = Resistor()\n}\n";
    r.files.insert(
        "src/main.zap".to_owned(),
        FileState {
            path: "src/main.zap".to_owned(),
            text: text.to_owned(),
        },
    );
    let model = inspect(
        &r,
        "src/main.zap",
        &Selected::Instance("r1".to_owned()),
        None,
        &Default::default(),
    );
    let edit = model
        .groups
        .iter()
        .flat_map(|g| g.rows.iter())
        .find_map(|row| match &row.value {
            Value::Quantity {
                edit: e @ Edit::Argument { .. },
                ..
            } => Some(e.clone()),
            _ => None,
        });
    assert_eq!(
        edit,
        Some(Edit::Argument {
            instance: "r1".to_owned(),
            param: "value".to_owned()
        })
    );
}

#[test]
fn edit_to_screen_runs_from_sending_to_the_frame_of_the_reply() {
    use latency::EditClock;
    use zap_protocol::{RequestId, Revision};
    let mut clock = EditClock::default();
    clock.sent(RequestId(1), "place", 10.0);
    clock.sent(RequestId(2), "set_argument", 11.0);
    clock.replied(RequestId(2), None, 12.0);
    assert!(!clock.waiting(), "a refused change has no sample");
    clock.replied(RequestId(1), Some(Revision(4)), 14.0);
    assert!(
        clock.frame(Revision(3), 15.0).is_empty(),
        "a frame of an older revision"
    );
    let done = clock.frame(Revision(4), 18.5);
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].what, "place");
    assert!((done[0].total_ms - 8.5).abs() < 1e-9 && (done[0].reply_ms - 4.0).abs() < 1e-9);
    assert!(clock.frame(Revision(5), 30.0).is_empty());
    let (median, p95, max) = latency::summary(clock.samples()).expect("a sample");
    assert!((median - 8.5).abs() < 1e-9 && (p95 - 8.5).abs() < 1e-9 && (max - 8.5).abs() < 1e-9);
    assert_eq!(latency::summary(&[]), None);
}

#[test]
fn probe_anchors_pick_what_they_name() {
    let scene = board();
    let anchors = probe::anchors(&scene, Nm(1000), &probe::KINDS);
    let names: Vec<&str> = anchors.iter().map(|a| a.name.as_str()).collect();
    // `r1` lies under its own pad everywhere: no point picks it, so it has no anchor.
    assert_eq!(names, ["r1.1", "psu.u1", "VCC"]);
    for anchor in &anchors {
        let picked =
            zap_client::view::pick_at(&scene, anchor.at, Nm(1000), Default::default()).expect("a pick");
        assert_eq!(picked.name, anchor.name);
    }
    let json = probe::frame_json(
        "board",
        3,
        7,
        &findings::Counts {
            errors: 1,
            warnings: 0,
            infos: 0,
            hints: 0,
        },
        &anchors[..1],
        |p| ((p.x.0 / MM) as f32, 2.5),
    );
    assert_eq!(
        json,
        format!(
            "{{\"view\":\"board\",\"revision\":3,\"draws\":7,\"errors\":1,\"warnings\":0,\"anchors\":[{{\"kind\":\"pad\",\"name\":\"r1.1\",\"x\":{:.1},\"y\":2.5,\"wx\":{},\"wy\":{}}}]}}",
            (anchors[0].at.x.0 / MM) as f32,
            anchors[0].at.x.0,
            anchors[0].at.y.0
        )
    );
    assert_eq!(probe::json_string("a\"b\\\n"), "\"a\\\"b\\\\\\u000a\"");
}

#[test]
fn bench_and_probe_options_are_read() {
    let script = script::Script::read(|name| match name {
        "bench" => Some("r_top:12".to_owned()),
        _ => None,
    });
    assert_eq!(script.bench, Some(("r_top".to_owned(), 12)));
    assert_eq!(
        route("insert:Resistor"),
        Some(Route::Insert("Resistor".to_owned()))
    );
    assert_eq!(route("insert:Nope"), None);
    assert_eq!(route("document:fab"), Some(Route::Document("fab".to_owned())));
    assert_eq!(route("document:poem"), None);
    for entry in super::commands::documents() {
        assert!(route(&entry.id).is_some(), "{}", entry.id);
    }
}

#[test]
fn the_saved_workbench_reads_back_and_a_partial_file_keeps_what_it_has() {
    use super::workbench::{SavedLayers, Workbench};
    use crate::kit::{AreaLayout, DockLayout, SavedPane};
    use zap_base::grid::{GridChoice, LengthUnit, ViewGrids};
    use zap_client::Canvas;
    use zap_client::grid::{Grids, Guide, GuideAxis};
    use zap_client::layers::{LayerSet, Layers};
    use zap_client::layout::CopperSide;
    let mut grids = Grids::default();
    let guide = |axis, at, pinned| Guide {
        axis,
        at: Nm(at),
        pinned,
    };
    grids.guides.insert(
        ViewKey::Board,
        vec![
            guide(GuideAxis::X, 5, true),
            guide(GuideAxis::X, 6, false),
            guide(GuideAxis::Y, -7, true),
        ],
    );
    let mut layers = Layers::default();
    let front = LayerSet {
        name: "Front".into(),
        hidden: ["Silk.bottom".to_owned()].into(),
        single: Some(CopperSide::Top),
    };
    let wires = LayerSet {
        name: "Wires".into(),
        hidden: ["fields".to_owned()].into(),
        single: None,
    };
    layers.put(Canvas::Board, front);
    layers.put(Canvas::Schematic, wires);
    let pane = |size: f32| SavedPane {
        size,
        collapsed: false,
    };
    let workbench = Workbench {
        left: DockLayout {
            open: Some(true),
            width: Some(260.0),
            panel: Some("outline".into()),
        },
        right: DockLayout {
            open: Some(false),
            width: Some(300.0),
            panel: Some("findings".into()),
        },
        centre: Some(AreaLayout::Split {
            row: true,
            sizes: vec![pane(400.0), pane(300.0)],
            children: vec![
                AreaLayout::Pane {
                    tabs: vec!["file:src/main.zap".into()],
                    active: None,
                },
                AreaLayout::Pane {
                    tabs: vec!["view:schematic".into(), "view:board".into()],
                    active: Some("view:board".into()),
                },
            ],
        }),
        grids: ViewGrids {
            board: GridChoice {
                snap: Some(Nm(250_000)),
                unit: Some(LengthUnit::Mil),
                ..GridChoice::default()
            },
            ..ViewGrids::default()
        },
        guides: super::workbench::SavedGuide::pinned(&grids),
        layer_sets: SavedLayers::of(&layers),
        technical_names: true,
    };
    let text = workbench.to_json();
    assert_eq!(Workbench::from_json(&text), Some(workbench.clone()));
    let mut kept = Layers::default();
    SavedLayers::restore(&workbench.layer_sets, &mut kept);
    assert_eq!(kept, layers, "a set comes back to its canvas");
    let mut restored = Grids::default();
    super::workbench::SavedGuide::restore(&workbench.guides, &mut restored);
    assert_eq!(
        restored.guides(&ViewKey::Board),
        [guide(GuideAxis::X, 5, true), guide(GuideAxis::Y, -7, true)],
        "only pinned guides are kept"
    );
    assert_eq!(
        workbench.centre.as_ref().map(AreaLayout::tab_ids),
        Some(vec![
            "file:src/main.zap".to_owned(),
            "view:schematic".to_owned(),
            "view:board".to_owned(),
        ])
    );
    let partial = Workbench::from_json(r#"{ "left": { "panel": "search" } }"#).unwrap();
    assert_eq!(partial.left.panel.as_deref(), Some("search"));
    assert_eq!((partial.left.open, partial.left.width), (None, None));
    assert_eq!((partial.right, partial.centre), (DockLayout::default(), None));
    assert_eq!(Workbench::from_json("not json"), None);
}

#[test]
fn every_panel_has_its_id_and_a_command() {
    use super::workbench::PanelId;
    for panel in PanelId::ALL {
        assert_eq!(PanelId::from_id(panel.id()), Some(panel));
        assert!(panel.command().id() == format!("panel.{}", panel.id()));
    }
    assert_eq!(PanelId::from_id("log"), None);
}

#[test]
fn search_finds_lines_and_minds_case_only_when_asked() {
    use super::search::search;
    let files = [("a.zap", "let R1 = x\n  net µ: Vcc\n"), ("b.zap", "// vcc vcc\n")];
    let at = |query: &str, limit| -> Vec<(String, u32, u32)> {
        search(files, query, limit)
            .into_iter()
            .map(|h| (h.file, h.line, h.column))
            .collect()
    };
    assert_eq!(
        at("vcc", 9),
        [("a.zap".to_owned(), 1, 9), ("b.zap".to_owned(), 0, 3)]
    );
    assert_eq!(at("Vcc", 9), [("a.zap".to_owned(), 1, 9)]);
    assert_eq!(at("vcc", 1).len(), 1);
    assert!(at("  ", 9).is_empty());
    assert_eq!(search(files, "net", 9)[0].text, "net µ: Vcc");
}

#[test]
fn copper_is_listed_by_name_and_leads_back_to_it() {
    let names = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
    let entries = super::commands::copper(names(&["d10", "d2"]), names(&["u1.a"]));
    let ids: Vec<&str> = entries.iter().map(|e| e.id.as_ref()).collect();
    assert_eq!(ids, ["copper:net:d2", "copper:net:d10", "copper:pad:u1.a"]);
    let to = |kind, name: &str| {
        Some(Route::Copper {
            kind,
            name: name.to_owned(),
        })
    };
    assert_eq!(route("copper:net:d2"), to("net", "d2"));
    assert_eq!(route("copper:pad:u1.a"), to("pad", "u1.a"));
    assert_eq!(route("copper:part:u1"), None);
}
