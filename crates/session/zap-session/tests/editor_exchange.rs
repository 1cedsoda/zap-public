// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What mechanical design changed (IDX) arrives as a proposal, and accepting it writes the source.

use std::collections::{BTreeMap, VecDeque};

use zap_base::num::{Angle, Nm, Point2};
use zap_geom::layers::Side;
use zap_geom::mech::exchange::{Contour, Exchange as Board, Hole, Limit, Ring, Subject, Tag};
use zap_geom::poly::Shape;
use zap_io::idx::{Options, baseline, changes, read};
use zap_protocol::drawing::{BOARD_FILE, MAX_FILE};
use zap_protocol::{
    ClientMessage, Exchange, FileData, Hello, Reply, Request, RequestId, Role, ServerMessage, Subscription,
};
use zap_session::editor::{ClientId, DocumentChange, Editor, Input, Output, ProjectFiles};
use zap_session::rights::Authority;

const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::TestPoint
use std::mech::MountingHole

board Main() {
  net gnd
  let t = TestPoint() { p: gnd }
  let screw = MountingHole()
}
";
const LAYOUT: &str = "board_outline(rect(40mm, 30mm))
keepout(rect(10mm, 5mm, at: (-10mm, 0mm)), of: copper)
place(t, at: (5mm, 5mm))
place(screw, at: (16mm, 11mm), locked: true)
";
const ME: ClientId = ClientId(1);

struct Harness {
    editor: Editor,
    disk: BTreeMap<String, Vec<u8>>,
    next: u64,
}

fn mm(v: f64) -> Nm {
    Nm((v * 1e6).round() as i64)
}

fn at(x: f64, y: f64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::of(&Shape::rect(at(x0, y0), at(x1, y1)).unwrap()).remove(0)
}

impl Harness {
    fn new(layout: &str, disk: &[(&str, String)]) -> Harness {
        Harness::with(MAIN, layout, disk)
    }

    fn with(main: &str, layout: &str, disk: &[(&str, String)]) -> Harness {
        Harness::open(&[("src/main.zap", main), ("src/main.pcb.zap", layout)], disk)
    }

    fn open(sources: &[(&str, &str)], disk: &[(&str, String)]) -> Harness {
        let file = |path: &str, text: &str| (path.to_owned(), text.to_owned());
        let editor = Editor::open(ProjectFiles {
            releases: None,
            models: None,
            name: "p".to_owned(),
            root: "src/main.zap".to_owned(),
            files: [("zap.toml", "[package]\nname = \"p\"\n")]
                .iter()
                .chain(sources)
                .map(|(path, text)| file(path, text))
                .collect(),
            std: zap_lang::project::stdlib::embedded(),
            dependencies: zap_session::editor::Dependencies::default(),
            modules: Vec::new(),
            libraries: None,
            code: zap_build::modules::Runtime::default(),
            date: zap_build::date::SessionDate::default(),
        })
        .unwrap();
        let disk = disk
            .iter()
            .map(|(p, d)| ((*p).to_owned(), d.clone().into_bytes()));
        let mut h = Harness {
            editor,
            disk: disk.collect(),
            next: 0,
        };
        let listed = h.disk.iter().map(|(path, data)| DocumentChange {
            path: path.clone(),
            bytes: Some(data.len() as u64),
        });
        let listed = Input::Documents(listed.collect());
        let out = h.editor.handle(listed);
        h.act(out);
        h.editor.handle(Input::Connect(ME, Authority::Owner));
        h.send(Request::Hello(Hello::new("ada", Role::Writer)));
        h.send(Request::Subscribe(Subscription::all(Vec::new())));
        h
    }

    fn act(&mut self, outputs: Vec<Output>) -> Vec<ServerMessage> {
        let mut outputs = VecDeque::from(outputs);
        let mut said = Vec::new();
        while let Some(output) = outputs.pop_front() {
            match output {
                Output::Send(_, message) => said.push(message),
                Output::Load { path } => {
                    let data = self
                        .disk
                        .get(&path)
                        .cloned()
                        .ok_or_else(|| "it is gone".to_owned());
                    outputs.extend(self.editor.handle(Input::Asset { path, data }));
                }
                _ => {}
            }
        }
        said
    }

    fn send(&mut self, request: Request) -> Reply {
        self.next += 1;
        let id = RequestId(self.next);
        let out = self
            .editor
            .handle(Input::Message(ME, ClientMessage { id, request }));
        let said = self.act(out);
        let reply = said.into_iter().find_map(|m| match m {
            ServerMessage::Reply { reply, .. } => Some(reply),
            ServerMessage::Welcome { .. } | ServerMessage::Snapshot { .. } => Some(Reply::Done {
                revision: zap_protocol::Revision(0),
                findings: Vec::new(),
                written: Vec::new(),
                notes: Vec::new(),
            }),
            _ => None,
        });
        reply.expect("a reply")
    }

    fn board(&self) -> Board {
        self.editor.build().unwrap().mechanical().board
    }

    /// Sends what the other side made of the board; gives back what the proposal says.
    fn receive(&mut self, text: String) -> (zap_protocol::ProposalId, String) {
        let reply = self.send(Request::Exchange(Exchange {
            name: "case.idx".to_owned(),
            data: Some(FileData(text.into_bytes())),
        }));
        let Reply::Proposed { proposal, .. } = reply else {
            panic!("no proposal: {reply:?}");
        };
        let open = self.editor.proposals();
        let found = open.iter().find(|p| p.id == proposal).unwrap();
        (proposal, found.transaction.intent.clone().unwrap())
    }

    fn accept(&mut self, proposal: zap_protocol::ProposalId) {
        let reply = self.send(Request::Accept { proposal });
        assert!(matches!(reply, Reply::Done { .. }), "{reply:?}");
    }

    fn main(&self) -> String {
        self.editor.text("src/main.zap").unwrap()
    }

    fn refused(&mut self, name: &str, data: Option<Vec<u8>>) -> (String, String) {
        let reply = self.send(Request::Exchange(Exchange {
            name: name.to_owned(),
            data: data.map(FileData),
        }));
        match reply {
            Reply::Failed { code, message, .. } => (code, message),
            other => panic!("{other:?}"),
        }
    }

    fn layout(&self) -> String {
        self.editor.text("src/main.pcb.zap").unwrap()
    }

    fn errors(&self) -> Vec<String> {
        let errors = self
            .editor
            .findings()
            .iter()
            .filter(|f| f.severity == zap_base::diag::Severity::Error);
        errors.map(|f| format!("{}: {}", f.code, f.message)).collect()
    }
}

/// An outline that is no rectangle.
fn notched() -> Contour {
    let board = Shape::rect(at(-20.0, -15.0), at(25.0, 15.0)).unwrap();
    let notch = Shape::rect(at(0.0, 10.0), at(5.0, 15.0)).unwrap();
    Contour::of(&board.difference(&notch)).remove(0)
}

#[test]
fn a_new_outline_is_proposed_and_accepting_it_writes_the_source() {
    let mut h = Harness::new(LAYOUT, &[]);
    let mut theirs = h.board();
    theirs.outline = Some(rect(-20.0, -15.0, 25.0, 15.0));
    let (proposal, said) = h.receive(baseline(&theirs, &Options::default()));
    assert_eq!(said, "mechanical design (case.idx) changes the outline");
    // Nothing is changed before somebody agrees.
    assert_eq!(h.layout(), LAYOUT);
    assert!(h.editor.text(BOARD_FILE).is_none());

    h.accept(proposal);
    let layout = h.layout();
    assert!(
        layout.starts_with("board_outline(rect(45mm, 30mm, at: (2.5mm, 0mm)))\n"),
        "{layout}"
    );
    assert_eq!(h.errors(), Vec::<String>::new());
    assert!(h.board().outline.unwrap().is_close(&theirs.outline.unwrap()));
    assert!(h.editor.text(BOARD_FILE).is_some());
}

#[test]
fn an_outline_from_the_file_follows_it() {
    let mut h = Harness::new(LAYOUT, &[]);
    let mut theirs = h.board();
    theirs.outline = Some(notched());
    let (proposal, _) = h.receive(baseline(&theirs, &Options::default()));
    h.accept(proposal);
    let layout = h.layout();
    let call = "board_outline(import_shape(\"/mech/board.idx\", layer: \"BOARD\").closed())";
    assert!(layout.starts_with(call), "{layout}");
    assert_eq!(h.errors(), Vec::<String>::new());
    assert!(h.board().outline.unwrap().is_close(&notched()));

    // The next change, now sent as a change alone, needs the file only.
    let before = theirs.clone();
    theirs.outline = Some(rect(-20.0, -15.0, 30.0, 15.0));
    let (proposal, said) = h.receive(changes(&before, &theirs, &Options::default()).unwrap());
    assert_eq!(said, "mechanical design (case.idx) changes the outline");
    h.accept(proposal);
    assert_eq!(h.layout(), layout);
    assert!(h.board().outline.unwrap().is_close(&theirs.outline.unwrap()));
}

#[test]
fn places_holes_and_areas_are_written_to_their_statements() {
    let mut h = Harness::new(LAYOUT, &[]);
    let before = h.board();
    let mut theirs = before.clone();
    let hole = theirs.holes.iter_mut().find(|h| h.tag.is("screw")).unwrap();
    hole.ring = Ring::circle(at(15.0, 10.0), mm(3.2));
    theirs.holes.push(Hole {
        tag: Tag::new("HOLE_9"),
        ring: Ring::circle(at(-16.0, 11.0), mm(2.7)),
        plated: false,
        part: None,
        is_mounting: true,
    });
    theirs.limits[0].area = rect(-16.0, -3.0, -4.0, 3.0);
    theirs.limits.push(Limit {
        tag: Tag::new("Lid Rib"),
        inside: false,
        of: Subject::Parts,
        side: Some(Side::Top),
        area: rect(6.0, -10.0, 16.0, -5.0),
        height: Some(mm(2.0)),
    });
    let part = theirs.parts.iter_mut().find(|p| p.tag.is("t")).unwrap();
    part.station.at = at(7.0, 4.0);
    part.station.rot = Angle::RIGHT;
    let (proposal, said) = h.receive(changes(&before, &theirs, &Options::default()).unwrap());
    assert_eq!(
        said,
        "mechanical design (case.idx) changes the place of `t`, the hole `screw`, \
         a new hole of 2.7mm at (-16mm, 11mm), the area `keepout`, a new area `Lid Rib`"
    );
    h.accept(proposal);
    let layout = h.layout();
    for line in [
        "board_outline(rect(40mm, 30mm))",
        "keepout(rect(12mm, 6mm, at: (-10mm, 0mm)), of: copper)",
        "place(t, at: (7mm, 4mm), rot: 90deg)",
        "place(screw, at: (15mm, 10mm), locked: true)",
        "place(hole1, at: (-16mm, 11mm))",
        "let lid_rib = keepin(rect(10mm, 5mm, at: (11mm, -7.5mm)), height: 2mm)",
    ] {
        assert!(layout.contains(line), "no `{line}` in\n{layout}");
    }
    assert_eq!(h.errors(), Vec::<String>::new());
    let now = h.board();
    let hole = now.holes.iter().find(|h| h.tag.is("hole1")).unwrap();
    assert_eq!(hole.ring.as_circle(), Some((at(-16.0, 11.0), mm(2.7))));

    // What is agreed on is not proposed again, and what the design changed since stays.
    let (_, said) = h.receive(baseline(
        &theirs,
        &Options {
            name: "again".to_owned(),
            ..Options::default()
        },
    ));
    assert_eq!(said, "mechanical design (case.idx) changes nothing in the design");
}

#[test]
fn what_the_design_changed_since_is_not_undone() {
    let board = Harness::new(LAYOUT, &[]).board();
    let agreed = baseline(&board, &Options::default());
    // Here the part moved, there the outline.
    let layout = LAYOUT.replace("(5mm, 5mm)", "(1mm, 1mm)");
    let mut h = Harness::new(&layout, &[(BOARD_FILE, agreed)]);
    let mut theirs = board;
    theirs.outline = Some(rect(-20.0, -15.0, 25.0, 15.0));
    let (proposal, said) = h.receive(baseline(&theirs, &Options::default()));
    assert_eq!(said, "mechanical design (case.idx) changes the outline");
    h.accept(proposal);
    assert!(h.layout().contains("place(t, at: (1mm, 1mm))"), "{}", h.layout());
}

#[test]
fn a_place_from_the_file_is_that_of_the_part() {
    let layout = format!(
        "let p = import_placement(\"/{BOARD_FILE}\", name: \"t\")\n{}",
        LAYOUT.replace(
            "place(t, at: (5mm, 5mm))",
            "place(t, at: p.at, rot: p.rot, side: p.side)"
        )
    );
    let mut board = Harness::new(LAYOUT, &[]).board();
    let part = board.parts.iter_mut().find(|p| p.tag.is("t")).unwrap();
    part.station.at = at(3.0, -4.0);
    part.station.rot = Angle(33_500_000);
    part.station.side = Side::Bottom;
    let station = part.station;
    let mut h = Harness::new(&layout, &[(BOARD_FILE, baseline(&board, &Options::default()))]);
    assert_eq!(h.errors(), Vec::<String>::new());
    let of = |board: Board| board.parts.into_iter().find(|p| p.tag.is("t")).unwrap().station;
    assert!(of(h.board()).is_close(&station), "{:?}", of(h.board()));

    let part = board.parts.iter_mut().find(|p| p.tag.is("t")).unwrap();
    part.station.at = at(4.0, -4.0);
    let moved = part.station;
    let (proposal, said) = h.receive(baseline(&board, &Options::default()));
    assert_eq!(said, "mechanical design (case.idx) changes the place of `t`");
    h.accept(proposal);
    assert_eq!(h.layout(), layout);
    assert!(of(h.board()).is_close(&moved));
}

#[test]
fn what_no_statement_can_say_is_named() {
    let mut h = Harness::new(LAYOUT, &[]);
    let mut theirs = h.board();
    theirs.parts.clear();
    theirs.outline = Some(rect(-20.0, -15.0, 25.0, 15.0));
    let (_, said) = h.receive(baseline(&theirs, &Options::default()));
    assert_eq!(
        said,
        "mechanical design (case.idx) changes the outline. Not taken over: the part `TP1` is gone; \
         remove it from the circuit if it is not needed"
    );
    let reply = h.send(Request::Exchange(Exchange {
        name: "logo.idx".to_owned(),
        data: Some(FileData(b"<svg/>".to_vec())),
    }));
    let Reply::Failed { message, .. } = reply else {
        panic!("{reply:?}");
    };
    assert_eq!(
        message,
        "`logo.idx`: this is no IDX file; its first element is `svg`"
    );
    assert!(read(b"<svg/>").is_err());
}

#[test]
fn a_file_of_the_project_is_read_where_it_lies() {
    let mut theirs = Harness::new(LAYOUT, &[]).board();
    let agreed = baseline(&theirs, &Options::default());
    theirs.outline = Some(rect(-20.0, -15.0, 25.0, 15.0));
    let case = baseline(&theirs, &Options::default());
    let huge = "x".repeat(MAX_FILE + 1);
    let disk = [
        (BOARD_FILE, agreed),
        ("mech/case.idx", case),
        ("mech/huge.idx", huge.clone()),
    ];
    let mut h = Harness::new(LAYOUT, &disk);
    let reply = h.send(Request::Exchange(Exchange {
        name: "mech/case.idx".to_owned(),
        data: None,
    }));
    assert!(matches!(reply, Reply::Proposed { .. }), "{reply:?}");
    let said = h.editor.proposals()[0].transaction.intent.clone().unwrap();
    assert_eq!(said, "mechanical design (mech/case.idx) changes the outline");

    let large = (
        "session.bad_file".to_owned(),
        "`mech/huge.idx` is larger than 11 MB".to_owned(),
    );
    assert_eq!(h.refused("mech/huge.idx", None), large);
    assert_eq!(h.refused("mech/huge.idx", Some(huge.into_bytes())), large);
    for outside in ["mech/none.idx", "../case.idx", "/etc/passwd"] {
        let (code, message) = h.refused(outside, None);
        assert_eq!(
            (code.as_str(), message),
            (
                "session.unreadable",
                format!("the project has no file `{outside}`")
            )
        );
    }
    assert_eq!(h.editor.proposals().len(), 1);
}

const HOLES: &str = "use std::units::*
use std::electrical::Net
use std::mech::{MountingHole, PlatedMountingHole}

board Main() {
  net gnd
  let wide = 3mm
  let plain = MountingHole()
  let said = MountingHole(package: MountingHole { drill: 2.5mm, pad: 5mm })
  let named = MountingHole(package: MountingHole { drill: wide, pad: 0mm })
  let earth = PlatedMountingHole() { p: gnd }
}
";
const HOLES_LAYOUT: &str = "board_outline(rect(40mm, 30mm))
place(plain, at: (-15mm, 10mm))
place(said, at: (15mm, 10mm))
place(named, at: (15mm, -10mm))
place(earth, at: (-15mm, -10mm))
";

#[test]
fn a_diameter_is_written_where_the_statement_says_it() {
    let mut h = Harness::with(HOLES, HOLES_LAYOUT, &[]);
    let before = h.board();
    let mut theirs = before.clone();
    for hole in &mut theirs.holes {
        let (center, d) = hole.ring.as_circle().unwrap();
        hole.ring = Ring::circle(center, Nm(d.0 + 500_000));
    }
    let (proposal, said) = h.receive(changes(&before, &theirs, &Options::default()).unwrap());
    let (taken, left) = said.split_once(". Not taken over: ").unwrap();
    for what in ["`plain` to 3.7mm", "`said` to 3mm", "`earth` to 3.7mm"] {
        assert!(taken.contains(&format!("the hole {what}")), "{said}");
    }
    assert_eq!(
        left,
        "the hole `named` is 3.5mm wide now; its statement does not say the width itself"
    );
    h.accept(proposal);
    let main = h.main();
    for line in [
        "let plain = MountingHole(package: MountingHole { drill: 3.7mm, pad: 0mm })",
        "let said = MountingHole(package: MountingHole { drill: 3mm, pad: 5mm })",
        "let named = MountingHole(package: MountingHole { drill: wide, pad: 0mm })",
        "let earth = PlatedMountingHole(package: MountingHole { drill: 3.7mm, pad: 6.5mm }) { p: gnd }",
    ] {
        assert!(main.contains(line), "no `{line}` in\n{main}");
    }
    assert_eq!(h.errors(), Vec::<String>::new());
    let width = |name: &str| {
        let board = h.board();
        let hole = board.holes.iter().find(|h| h.tag.is(name)).unwrap();
        hole.ring.as_circle().unwrap().1
    };
    assert_eq!(
        (width("plain"), width("said"), width("earth")),
        (mm(3.7), mm(3.0), mm(3.7))
    );
}

#[test]
fn a_new_plated_hole_is_there_and_waits_for_its_net() {
    let mut h = Harness::new(LAYOUT, &[]);
    let before = h.board();
    let mut theirs = before.clone();
    theirs.holes.push(Hole {
        tag: Tag::new("GROUND"),
        ring: Ring::circle(at(-16.0, 11.0), mm(3.0)),
        plated: true,
        part: None,
        is_mounting: true,
    });
    let (proposal, said) = h.receive(changes(&before, &theirs, &Options::default()).unwrap());
    assert_eq!(
        said,
        "mechanical design (case.idx) changes a new plated hole of 3mm at (-16mm, 11mm), whose net is still \
         to be stated"
    );
    h.accept(proposal);
    let main = h.main();
    assert!(
        main.contains("PlatedMountingHole(package: MountingHole { drill: 3mm, pad: 5.8mm })"),
        "{main}"
    );
    assert!(
        main.contains("use std::mech::{ MountingHole, PlatedMountingHole }"),
        "{main}"
    );
    let board = h.board();
    let hole = board.holes.iter().find(|h| h.tag.is("hole1")).unwrap();
    assert_eq!(
        (hole.plated, hole.ring.as_circle()),
        (true, Some((at(-16.0, 11.0), mm(3.0))))
    );
}

#[test]
fn an_idf_file_is_proposed_as_well() {
    let mut h = Harness::new(LAYOUT, &[]);
    let mut theirs = h.board();
    theirs.outline = Some(rect(-20.0, -15.0, 25.0, 15.0));
    let hole = theirs.holes.iter_mut().find(|h| h.tag.is("screw")).unwrap();
    hole.ring = Ring::circle(at(15.0, 10.0), mm(3.2));
    let part = theirs.parts.iter_mut().find(|p| p.tag.is("t")).unwrap();
    part.station.at = at(7.0, 4.0);
    let idf = zap_io::idf::write(&theirs, "p", "2026-12-25T10:30:00Z").board;
    let (proposal, said) = h.receive(idf.clone());
    assert_eq!(
        said,
        "mechanical design (case.idx) changes the outline, the place of `t`, the hole `screw`"
    );
    h.accept(proposal);
    let layout = h.layout();
    for line in [
        "place(t, at: (7mm, 4mm))",
        "place(screw, at: (15mm, 10mm), locked: true)",
    ] {
        assert!(layout.contains(line), "no `{line}` in\n{layout}");
    }
    assert_eq!(h.errors(), Vec::<String>::new());
    // What both sides agree on is kept as IDX, with the names.
    let agreed = read(h.editor.text(BOARD_FILE).unwrap().as_bytes()).unwrap().board;
    assert!(agreed.parts.iter().any(|p| p.tag.is("t")));
    // The same file again asks for nothing.
    let again = h.send(Request::Exchange(Exchange {
        name: "case.emn".to_owned(),
        data: Some(FileData(idf.into_bytes())),
    }));
    assert!(matches!(again, Reply::Done { .. }), "{again:?}");
}

#[test]
fn the_board_of_a_device_gets_what_changed_and_what_is_new() {
    let main = "use ./pcb::Pcb\n\nmodule Main() {\n  let pcb = Pcb()\n}\n";
    let pcb = MAIN.replace("Main()", "Pcb()");
    let sources = [
        ("src/main.zap", main),
        ("src/pcb.zap", &pcb),
        ("src/pcb.pcb.zap", LAYOUT),
    ];
    let mut h = Harness::open(&sources, &[]);
    let before = h.board();
    assert!(before.outline.is_some(), "{:?}", h.errors());
    let mut theirs = before.clone();
    let part = theirs.parts.iter_mut().find(|p| p.tag.is("pcb.t")).unwrap();
    part.station.at = at(7.0, 4.0);
    let screw = theirs.holes.iter_mut().find(|h| h.tag.is("pcb.screw")).unwrap();
    screw.ring = Ring::circle(at(15.0, 10.0), mm(2.7));
    theirs.holes.push(Hole {
        tag: Tag::new("HOLE_9"),
        ring: Ring::circle(at(-16.0, 11.0), mm(2.7)),
        plated: false,
        part: None,
        is_mounting: true,
    });
    let (proposal, said) = h.receive(changes(&before, &theirs, &Options::default()).unwrap());
    assert_eq!(
        said,
        "mechanical design (case.idx) changes the place of `pcb.t`, the hole `pcb.screw` to 2.7mm, \
         the hole `pcb.screw`, a new hole of 2.7mm at (-16mm, 11mm)"
    );
    h.accept(proposal);
    assert_eq!(h.errors(), Vec::<String>::new());
    let board = h.board();
    let screw = board.holes.iter().find(|h| h.tag.is("pcb.screw")).unwrap();
    assert_eq!(screw.ring.as_circle(), Some((at(15.0, 10.0), mm(2.7))));
    let part = board.parts.iter().find(|p| p.tag.is("pcb.t")).unwrap();
    assert_eq!(part.station.at, at(7.0, 4.0));
    let hole = board.holes.iter().find(|h| h.tag.is("pcb.hole1")).unwrap();
    assert_eq!(hole.ring.as_circle(), Some((at(-16.0, 11.0), mm(2.7))));
}
