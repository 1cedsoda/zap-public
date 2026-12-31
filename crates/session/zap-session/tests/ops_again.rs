// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! An operation starts from the build that the editor has. That is speed and nothing else: the edits, the findings and the
//! refusals are those of a project that nobody built before; and what the operation does not touch is not made again.

use std::sync::Arc;

use zap_base::diag::Diagnostic;
use zap_base::world::{Root, World};
use zap_build::{Build, BuildOptions};
use zap_lang::incr;
use zap_lang::project::stdlib::embedded;
use zap_protocol::op::{Axis, Compare, LayoutStatement, ObjectPath, Operation, Side};
use zap_protocol::{Apply, ClientMessage, Hello, Reply, Request, RequestId, Role, ServerMessage};
use zap_session::editor::{ClientId, Editor, Input, Output, ProjectFiles};
use zap_session::ops::{Project, check};
use zap_session::rights::Authority;
use zap_test::designs::{Shape, blocks};
use zap_test::{CASE_PATH, discover};

use crate::designs;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % n.max(1)
    }

    fn of<'a>(&mut self, all: &'a [String]) -> &'a str {
        all.get(self.below(all.len())).map_or("nothing", String::as_str)
    }

    fn place(&mut self) -> (i64, i64) {
        let mut at = || i64::try_from(self.below(400)).unwrap() * 100_000 - 20_000_000;
        (at(), at())
    }
}

/// The build of what the files of `project` are, made from `before`.
fn built(project: &Project, before: Option<&Build>) -> Arc<Build> {
    let root = project.world().resolve(&Root::Project, project.root()).unwrap();
    let mut options = BuildOptions::default();
    options.links.clone_from(project.links());
    let build = Build::new(Arc::new(project.world().clone()), root, options);
    let build = match before {
        Some(before) => build.after(before),
        None => build,
    };
    build.elaborated();
    Arc::new(build)
}

/// An operation on something the design has; many of them are refused, which has to be the same, too.
fn operation(random: &mut Random, build: &Build) -> Operation {
    let design = &build.elaborated().design;
    let instances: Vec<String> = design
        .instances()
        .keys()
        .filter(|p| !p.is_root())
        .map(ToString::to_string)
        .collect();
    let pins: Vec<String> = design
        .netlist()
        .nets()
        .iter()
        .flat_map(|n| &n.pins)
        .map(ToString::to_string)
        .collect();
    let path = ObjectPath::parse(random.of(&instances));
    let (x_nm, y_nm) = random.place();
    let side = if random.below(3) == 0 {
        Side::Bottom
    } else {
        Side::Top
    };
    let rot_udeg = i64::try_from(random.below(4)).unwrap() * 90_000_000;
    let layout = |statement| Operation::SetLayout {
        in_component: None,
        replace: None,
        statement,
    };
    match random.below(14) {
        0 | 1 => Operation::SetPlacement {
            instance: path,
            x_nm,
            y_nm,
            rot_udeg,
            side,
            locked: false,
        },
        2 => Operation::OverridePlacement {
            path,
            x_nm,
            y_nm,
            rot_udeg,
            side,
            locked: true,
        },
        3 => Operation::SetSymbolPlacement {
            instance: path,
            x_nm,
            y_nm,
            rot_udeg: Some(rot_udeg),
            mirror: false,
        },
        4 | 5 => Operation::SetArgument {
            instance: path,
            param: "value".to_owned(),
            value_text: format!("{}kΩ", 1 + random.below(90)),
        },
        6 => Operation::AddOverride {
            path,
            field: "fitted".to_owned(),
            value_text: "false".to_owned(),
        },
        7 => Operation::RemoveInstance { instance: path },
        8 => Operation::RenameDeclaration {
            path,
            new_name: format!("fresh{}", random.below(9)),
        },
        9 => Operation::AddInstance {
            component: "std::passive::Resistor".to_owned(),
            name: format!("new{}", random.below(9)),
            args: vec![("value".to_owned(), "1kΩ".to_owned())],
            in_component: None,
        },
        10 => Operation::Connect {
            a: random.of(&pins).to_owned(),
            b: random.of(&pins).to_owned(),
            in_component: None,
        },
        11 => Operation::AddNote {
            anchor: path,
            text: "look here".to_owned(),
        },
        12 => layout(LayoutStatement::Align {
            axis: Axis::X,
            anchors: vec![random.of(&instances).to_owned(), random.of(&instances).to_owned()],
        }),
        _ => layout(LayoutStatement::Dist {
            axis: None,
            a: random.of(&instances).to_owned(),
            b: random.of(&instances).to_owned(),
            compare: Compare::AtMost,
            value_nm: 8_000_000,
        }),
    }
}

/// Runs `steps` operations one after the other, each on a project without a build and on one with; how many were written.
fn compare(name: &str, start: Project, steps: usize, random: &mut Random) -> usize {
    let mut project = start;
    let mut build = built(&project, None);
    let mut written = 0;
    for step in 0..steps {
        let op = operation(random, &build);
        let mut warm = project.clone();
        // That of the state now, or as after a text that no operation wrote the one before it.
        warm.set_built(Some(Arc::clone(&build)));
        let (alone, again) = (check(&project, &op), check(&warm, &op));
        let shown = |r: &Result<zap_session::ops::CheckReport, Diagnostic>| format!("{r:#?}");
        assert_eq!(shown(&alone), shown(&again), "{name}, step {step}: {op:?}");
        let Ok(report) = alone else { continue };
        if !report.new_errors.is_empty() || report.edits.is_empty() {
            continue;
        }
        written += 1;
        project = project.with_edits(&report.edits).unwrap();
        if random.below(3) > 0 {
            build = built(&project, Some(&build));
        }
    }
    written
}

fn std() -> Vec<(String, String)> {
    let std = embedded().into_iter();
    std.map(|(path, text)| (format!("std/{path}"), text)).collect()
}

/// Every `every`th case of the corpus that has a design, with `steps` operations.
fn corpus(every: usize, steps: usize) {
    let std = std();
    let files = discover(&designs::repository().join("spec/corpus")).0;
    let cases = files
        .into_iter()
        .flat_map(|f| f.cases)
        .map(|case| (case.name.clone(), case));
    let mut random = Random(41);
    let (mut seen, mut written) = (0, 0);
    for (name, case) in cases.step_by(every) {
        let mut all: Vec<(&str, &str)> = std.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
        let own = case.all_files();
        if !own.iter().any(|(path, _)| *path == "zap.toml") {
            all.push(("zap.toml", "[package]\n"));
        }
        all.extend(own);
        let Ok(project) = Project::from_files(&all, CASE_PATH) else {
            continue;
        };
        if !built(&project, None).elaborated().elaborated {
            continue;
        }
        seen += 1;
        written += compare(&name, project, steps, &mut random);
        incr::evict(4);
    }
    assert!(
        seen > 20 && written > seen / 2,
        "{seen} designs, {written} operations written"
    );
}

#[test]
fn an_operation_on_the_corpus_is_the_same_with_the_build_before_it() {
    corpus(7, 5);
}

#[test]
#[ignore = "every case, minutes in a debug build"]
fn many_operations_on_the_whole_corpus_are_the_same_with_the_build_before_them() {
    corpus(1, 20);
}

#[test]
fn operations_on_the_examples_are_the_same_with_the_build_before_them() {
    let std = std();
    for (name, steps) in [("divider", 12), ("sensor-node", 8)] {
        let own = designs::example(name);
        let all: Vec<(&str, &str)> = std
            .iter()
            .chain(&own)
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect();
        let project = Project::from_files(&all, "src/main.zap").unwrap();
        assert!(compare(name, project, steps, &mut Random(7)) > 1, "{name}");
    }
}

/// The texts of a transaction do not wait for the views: they are the first half, the news and the reply the second.
#[test]
fn what_an_operation_writes_comes_before_the_news() {
    let files = designs::example("divider");
    let mut editor = Editor::open(ProjectFiles {
        name: "divider".to_owned(),
        root: "src/main.zap".to_owned(),
        files,
        std: embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    let client = ClientId(1);
    editor.handle(Input::Connect(client, Authority::Owner));
    let message = |request| {
        let id = RequestId(1);
        Input::Message(client, ClientMessage { id, request })
    };
    editor.handle(message(Request::Hello(Hello::new("hand", Role::Writer))));
    let note = |text: &str| Operation::AddNote {
        anchor: ObjectPath::parse("Main.r_top"),
        text: text.to_owned(),
    };
    let revision = editor.revision();
    let first = editor.start(message(Request::Apply(Apply::new(vec![note("one")]))));
    assert!(matches!(first.as_slice(), [Output::Write(_)]), "{first:?}");
    // Even if the adapter goes on without asking for the rest, nobody misses it.
    let second = editor.start(message(Request::Apply(Apply::new(vec![note("two")]))));
    let third = editor.finish();
    let replies = |out: &[Output]| {
        let is = |o: &&Output| matches!(o, Output::Send(_, ServerMessage::Reply { .. }));
        out.iter().filter(is).count()
    };
    assert_eq!((replies(&second), replies(&third)), (1, 1));
    assert_eq!(editor.revision().0, revision.0 + 2);
    assert!(!editor.is_pending());

    // An adapter that has the next one already asks for the news of both at once.
    editor.start(message(Request::Apply(Apply::new(vec![note("three")]))));
    let fourth = editor.start_next(message(Request::Apply(Apply::new(vec![note("four")]))));
    assert!(matches!(fourth.as_slice(), [Output::Write(_)]), "{fourth:?}");
    assert_eq!(replies(&editor.finish()), 2);
    // A refusal comes after the news of what it was refused over.
    editor.start(message(Request::Apply(Apply::new(vec![note("five")]))));
    let nowhere = Operation::RemoveInstance {
        instance: ObjectPath::parse("Main.nothing"),
    };
    let refused = editor.start_next(message(Request::Apply(Apply::new(vec![nowhere]))));
    assert_eq!(replies(&refused), 2);
    assert_eq!(editor.revision().0, revision.0 + 5);
}

/// What an operation makes: the module it writes into and the one part it moves, once, for its check and for the editor.
#[test]
fn an_operation_makes_only_what_it_touches() {
    let design = blocks(&Shape {
        blocks: 6,
        files: 3,
        channels: 4,
    });
    let mut files = design.files.clone();
    files.push(("zap.toml".to_owned(), "[package]\nname = \"b\"\n".to_owned()));
    let mut editor = Editor::open(ProjectFiles {
        name: "b".to_owned(),
        root: design.root.to_owned(),
        files,
        std: embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    let client = ClientId(1);
    editor.handle(Input::Connect(client, Authority::Owner));
    let ask = |editor: &mut Editor, request| {
        let id = RequestId(1);
        editor.handle(Input::Message(client, ClientMessage { id, request }))
    };
    ask(&mut editor, Request::Hello(Hello::new("hand", Role::Writer)));
    let instances = editor.elaborated().unwrap().design.instances().len();
    assert!(instances > 150);
    let place = Operation::SetPlacement {
        instance: ObjectPath::parse("Main.r_sda"),
        x_nm: 16_000_000,
        y_nm: 5_000_000,
        rot_udeg: 0,
        side: Side::Top,
        locked: false,
    };
    let value = |text: &str| Operation::SetArgument {
        instance: ObjectPath::parse("Group0.c_dec"),
        param: "value".to_owned(),
        value_text: text.to_owned(),
    };
    // The patches of the root stand below it and reach every block.
    let above = Operation::SetArgument {
        instance: ObjectPath::parse("Main.r_sda"),
        param: "value".to_owned(),
        value_text: "10kΩ".to_owned(),
    };
    // Two of the six blocks are of the module whose capacitor changes.
    for (op, fragments, most, settled, poses) in [
        (place, 2, 2, 0, 1),
        (value("220nF ± 10%"), 8, 8, 2, 0),
        // One term less, and one more.
        (value("100nF"), 8, 8, 2, 0),
        (value("220nF ± 5%"), 8, 8, 2, 0),
        (above, 60, 2, 1, 0),
    ] {
        let before = incr::counts();
        let out = ask(&mut editor, Request::Apply(Apply::new(vec![op.clone()])));
        let is_done = |o: &Output| {
            matches!(
                o,
                Output::Send(
                    _,
                    ServerMessage::Reply {
                        reply: Reply::Done { .. },
                        ..
                    }
                )
            )
        };
        assert!(out.iter().any(is_done), "{out:?}");
        let after = incr::counts();
        assert_eq!(after.parsed - before.parsed, 1, "{op:?}: one file was written");
        assert!(
            after.fragments - before.fragments <= fragments,
            "{op:?}: {before:?} {after:?}"
        );
        let ran = (after.settled - before.settled, after.poses - before.poses);
        assert!(ran.0 <= settled && ran.1 <= poses, "{op:?}: {before:?} {after:?}");
        let anew = editor.build().unwrap().instances_anew().unwrap();
        assert!(anew as u64 <= most, "{op:?}: {anew} of {instances} instances");
    }
}
