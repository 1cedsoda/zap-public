// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The search over the project, std and the libraries on this machine, with what the supply data offers.

use std::sync::Arc;

use zap_lang::project::stdlib::embedded;
use zap_protocol::parts::{PartKind, PartPage, PartsAnswer};
use zap_protocol::{
    ClientMessage, Hello, Query, QueryResult, Reply, Request, RequestId, Role, ServerMessage,
};
use zap_session::editor::{ClientId, Dependencies, Editor, Input, Output, ProjectFiles, Taken};
use zap_session::rights::Authority;
use zap_solvers::library::{Entry, Files, Here, Kind, Libraries, LibraryError, LibraryFile};
use zap_solvers::supply::{Decimal, Lifecycle, Offer, PriceBreak, Snapshot};

const CLIENT: ClientId = ClientId(1);
const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::{Resistor, Capacitor}
use std::package::*
use std::parts::PartId

/// A regulator of our own.
component Ldo(
  value: Text = \"3.3 V\",
  package: Package = Sot23(5),
  part: PartId = PartId { manufacturer: \"Diodes\", mpn: \"AP2112K-3.3\" },
) {
  port vin: Net
  port gnd: Net
  port vout: Net
}
module Main() {
  net a
  net b
  let r1 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }
  let c1 = Capacitor(value: 2.2µF ± 10%, dielectric: X7R, package: ChipCap(I0603)) { a: a, b: b }
  let u1 = Ldo() { vin: a, gnd: b, vout: nc }
}
";

/// A regulator as KiCad's libraries have one.
const SYMBOL: &str = r#"(kicad_symbol_lib (version 20241209) (generator "test")
  (symbol "AP2112K-1.8" (in_bom yes) (on_board yes)
    (property "Reference" "U" (at 0 5 0)) (property "Value" "AP2112K-1.8" (at 0 3 0))
    (property "Footprint" "Package_TO_SOT_SMD:SOT-23-5" (at 0 0 0))
    (symbol "AP2112K-1.8_0_1" (rectangle (start -5 4) (end 5 -4)))
    (symbol "AP2112K-1.8_1_1"
      (pin power_in line (at -7.62 2.54 0) (length 2.54) (name "VIN") (number "1"))
      (pin power_in line (at 0 -6.54 90) (length 2.54) (name "GND") (number "2"))
      (pin input line (at -7.62 0 0) (length 2.54) (name "EN") (number "3"))
      (pin no_connect line (at 7.62 0 180) (length 2.54) (name "NC") (number "4"))
      (pin power_out line (at 7.62 2.54 180) (length 2.54) (name "VOUT") (number "5")))))"#;
const LAND: &str = r#"(footprint "SOT-23-5" (version 20241229) (generator "test") (layer "F.Cu") (attr smd)
  (fp_line (start -0.8 -1.45) (end 0.8 -1.45) (stroke (width 0.1) (type solid)) (layer "F.Fab"))
  (fp_line (start 0.8 -1.45) (end 0.8 1.45) (stroke (width 0.1) (type solid)) (layer "F.Fab"))
  (fp_line (start 0.8 1.45) (end -0.8 1.45) (stroke (width 0.1) (type solid)) (layer "F.Fab"))
  (fp_line (start -0.8 1.45) (end -0.8 -1.45) (stroke (width 0.1) (type solid)) (layer "F.Fab"))
  (pad "1" smd rect (at -1.1375 -0.95) (size 1.325 0.6) (layers "F.Cu" "F.Mask" "F.Paste"))
  (pad "2" smd rect (at -1.1375 0) (size 1.325 0.6) (layers "F.Cu" "F.Mask" "F.Paste"))
  (pad "3" smd rect (at -1.1375 0.95) (size 1.325 0.6) (layers "F.Cu" "F.Mask" "F.Paste"))
  (pad "4" smd rect (at 1.1375 0.95) (size 1.325 0.6) (layers "F.Cu" "F.Mask" "F.Paste"))
  (pad "5" smd rect (at 1.1375 -0.95) (size 1.325 0.6) (layers "F.Cu" "F.Mask" "F.Paste")))"#;
#[derive(Debug)]
struct Fixed(Arc<Here>);

impl Libraries for Fixed {
    fn here(&self) -> Arc<Here> {
        Arc::clone(&self.0)
    }

    fn fetch(&self, source: &str, id: &str) -> Result<(Files, String), LibraryError> {
        let file = |path: &str, data: &str| LibraryFile {
            path: path.to_owned(),
            url: format!("https://example.com/{path}"),
            hash: LibraryFile::checksum(data.as_bytes()),
            data: data.as_bytes().to_vec(),
        };
        if (source, id) != ("kicad", "Regulator_Linear:AP2112K-1.8") {
            return Err(LibraryError::unknown_part(id.to_owned(), String::new()));
        }
        let files = Files {
            symbols: vec![(id.to_owned(), file("r.kicad_sym", SYMBOL))],
            package: Some((
                "Package_TO_SOT_SMD:SOT-23-5".to_owned(),
                file("SOT-23-5.kicad_mod", LAND),
            )),
            ..Files::default()
        };
        Ok((files, "CC-BY-SA-4.0".to_owned()))
    }
}

fn entry(kind: Kind, id: &str, package: &str, pins: u32) -> Entry {
    Entry {
        kind,
        id: id.to_owned(),
        description: "low dropout, fixed".to_owned(),
        keywords: "regulator".to_owned(),
        package: package.to_owned(),
        value: id.rsplit(':').next().unwrap().to_owned(),
        pins,
    }
}

fn offer(mpn: &str, stock: u64) -> Offer {
    let step = |quantity, price| PriceBreak {
        quantity,
        unit_price: Decimal::parse(price).unwrap(),
    };
    Offer {
        layer: String::new(),
        distributor: "JLCPCB".to_owned(),
        sku: "C1".to_owned(),
        manufacturer: "Diodes".to_owned(),
        mpn: mpn.to_owned(),
        stock,
        moq: 10,
        currency: "USD".to_owned(),
        price_breaks: vec![step(1, "0.2"), step(10, "0.1"), step(100, "0.05")],
        lifecycle: Lifecycle::Active,
        package: String::new(),
        attributes: [].into(),
    }
}

fn editor(here: Here) -> Editor {
    let mut market = Snapshot::new("2026-12-16");
    for (mpn, stock) in [("AP2112K-3.3", 500), ("AP2112K-1.8", 0), ("RC0805FR-071KL", 50)] {
        market.insert(mpn, vec![offer(mpn, stock)]);
    }
    let files = [
        ("zap.toml", "[package]\nname = \"p\"\n".to_owned()),
        ("src/main.zap", MAIN.to_owned()),
        ("supply/2026-12-16.json", market.to_json()),
    ];
    let mut editor = Editor::open(ProjectFiles {
        name: "p".to_owned(),
        root: "src/main.zap".to_owned(),
        files: files.map(|(path, text)| (path.to_owned(), text)).into(),
        std: embedded(),
        libraries: Some(Arc::new(Fixed(Arc::new(here)))),
        ..ProjectFiles::default()
    })
    .unwrap();
    editor.handle(Input::Connect(CLIENT, Authority::Owner));
    let hello = Request::Hello(Hello::new("ada".to_owned(), Role::Viewer));
    editor.handle(Input::Message(
        CLIENT,
        ClientMessage {
            id: RequestId(1),
            request: hello,
        },
    ));
    editor.settle();
    editor
}

fn shelves() -> Here {
    let entries = vec![
        entry(
            Kind::Part,
            "Regulator_Linear:AP2112K-1.8",
            "Package_TO_SOT_SMD:SOT-23-5",
            5,
        ),
        entry(
            Kind::Part,
            "Regulator_Linear:AP2112K-3.3",
            "Package_TO_SOT_SMD:SOT-23-5",
            5,
        ),
        entry(
            Kind::Part,
            "Regulator_Linear:LM317",
            "Package_TO_SOT_THT:TO-220-3",
            3,
        ),
        entry(Kind::Package, "Package_TO_SOT_SMD:SOT-23-5", "", 5),
    ];
    Here {
        shelves: vec![("kicad".to_owned(), entries.into())],
        missing: Vec::new(),
    }
}

fn asked(editor: &mut Editor, query: Query) -> PartsAnswer {
    let request = Request::Query(query);
    let out = editor.handle(Input::Message(
        CLIENT,
        ClientMessage {
            id: RequestId(2),
            request,
        },
    ));
    match &out[..] {
        [Output::Send(_, ServerMessage::Answer { answer, .. })] => match &answer.result {
            QueryResult::Parts(found) => found.clone(),
            other => panic!("no hits: {other:?}"),
        },
        other => panic!("no answer: {other:?}"),
    }
}

/// A question for `words` alone, for the cases to change.
fn of(words: &str, change: impl Fn(&mut Asked)) -> Query {
    let mut asked = Asked::default();
    change(&mut asked);
    Query::Parts {
        words: Some(words.to_owned()).filter(|w| !w.is_empty()),
        fits: asked.fits,
        any_package: None,
        like: asked.like,
        available: asked.available,
        price: asked.price,
        quantity: asked.quantity,
        what: asked.what,
        source: asked.source,
        package: asked.package,
        pins: asked.pins,
        in_stock: asked.in_stock,
        limit: asked.limit,
    }
}

#[derive(Default)]
struct Asked {
    fits: Option<String>,
    like: Option<String>,
    available: Option<bool>,
    price: Option<String>,
    quantity: Option<i64>,
    what: Option<PartKind>,
    source: Option<String>,
    package: Option<String>,
    pins: Option<i64>,
    in_stock: Option<bool>,
    limit: Option<i64>,
}

fn names(answer: &PartsAnswer) -> Vec<(&str, &str)> {
    let hits = answer.hits.iter();
    hits.map(|h| (h.source.as_str(), h.id.as_str())).collect()
}

#[test]
fn a_part_is_found_by_its_number_wherever_it_is() {
    let mut editor = editor(shelves());
    let found = asked(&mut editor, of("ap2112k-3.3", |_| ()));
    assert_eq!(
        names(&found),
        [
            ("project", "src/main.zap::Ldo"),
            ("kicad", "Regulator_Linear:AP2112K-3.3"),
            // Those of std are bought under a longer number.
            ("std", "std::parts::Ap2112k33"),
            ("std", "std::parts::Ap2112k33TechPublic"),
        ]
    );
    assert!(found.missing.is_empty() && found.total == 4);
    let [own, outside, ..] = &found.hits[..] else {
        panic!("{found:?}")
    };
    assert!(own.available && !outside.available);
    assert_eq!(
        (own.pins, own.value.as_str(), own.package.as_str()),
        (3, "3.3 V", "Sot23(5)")
    );
    assert_eq!(own.mpn.as_deref(), Some("AP2112K-3.3"));
    // What one of the least quantity costs, for both the same part.
    for hit in [own, outside] {
        let [offer] = &hit.offers[..] else {
            panic!("{hit:?}")
        };
        assert_eq!(
            (offer.stock, offer.moq, offer.price.as_deref()),
            (500, 10, Some("0.1"))
        );
    }
    let std = asked(&mut editor, of("resistor", |a| a.source = Some("std".to_owned())));
    assert!(
        names(&std).contains(&("std", "std::passive::Resistor")),
        "{std:?}"
    );
}

#[test]
fn package_pins_and_stock_narrow_a_search_down() {
    let mut editor = editor(shelves());
    let mut ids = |change: fn(&mut Asked)| -> Vec<String> {
        let query = of("regulator", change);
        let found = asked(&mut editor, query);
        let outside = found.hits.into_iter().filter(|h| h.source == "kicad");
        outside.map(|h| h.name).collect()
    };
    assert_eq!(ids(|_| ()).len(), 4);
    assert_eq!(ids(|a| a.pins = Some(3)), ["LM317"]);

    let small = ids(|a| {
        a.package = Some("sot-23".to_owned());
        a.what = Some(PartKind::Part);
    });
    assert_eq!(small.len(), 2);
    assert_eq!(ids(|a| a.what = Some(PartKind::Package)).len(), 1);
    assert_eq!(ids(|a| a.in_stock = Some(true)).len(), 1);

    let header = asked(&mut editor, of("PinHeader", |a| a.pins = Some(4)));
    assert!(
        names(&header).contains(&("std", "std::connector::PinHeader")),
        "{header:?}"
    );

    let one = asked(&mut editor, of("regulator", |a| a.limit = Some(1)));
    assert!(one.hits.len() == 1 && one.total >= 4, "{one:?}");
}

#[test]
fn a_library_that_is_not_here_is_named() {
    let mut editor = editor(Here {
        shelves: Vec::new(),
        missing: vec!["kicad".to_owned()],
    });
    let found = asked(&mut editor, of("ldo", |a| a.source = Some("project".to_owned())));
    assert_eq!(found.missing, ["kicad"]);
    assert_eq!(names(&found), [("project", "src/main.zap::Ldo")]);
}

#[test]
fn an_instance_is_told_which_real_parts_it_can_be() {
    let mut editor = editor(shelves());
    let of_r1 = |a: &mut Asked| a.fits = Some("r1".to_owned());
    let found = asked(&mut editor, of("", of_r1));
    // What is in stock goes first; the numbers of a family are those that are bought.
    let first = &found.hits[0];
    assert_eq!(
        (first.source.as_str(), first.id.as_str()),
        ("Yageo RC", "RC0805FR-071KL")
    );
    assert_eq!(first.offers[0].stock, 50);
    assert_eq!(first.import.as_deref(), Some("std::passive::Resistor"));
    assert_eq!(first.arguments["value"], "1kΩ ± 1%");
    assert_eq!(first.arguments["package"], "Chip(I0805)");
    let want = found.asked.unwrap();
    assert_eq!(
        (want.wants.as_slice(), want.instead.len()),
        (&["value 1kΩ ± 1%".to_owned()][..], 0)
    );

    let mut many = |change: &dyn Fn(&mut Asked)| {
        let query = of("", |a| {
            of_r1(a);
            change(a);
        });
        asked(&mut editor, query).total
    };
    assert_eq!(many(&|a| a.in_stock = Some(true)), 1);
    // One is ten of them, for 0.1 each; a hundred cost 0.05, and there are fifty.
    let cheap = |a: &mut Asked| a.price = Some("0.05 USD".to_owned());
    assert_eq!(many(&cheap), 0);
    assert_eq!(
        many(&|a| {
            cheap(a);
            a.quantity = Some(100);
        }),
        1
    );
    assert_eq!(
        many(&|a| {
            a.in_stock = Some(true);
            a.quantity = Some(100);
        }),
        0
    );
}

#[test]
fn where_no_part_fits_it_says_what_to_ask_for() {
    let mut editor = editor(shelves());
    let none = asked(&mut editor, of("", |a| a.fits = Some("c1".to_owned())));
    assert_eq!((none.total, none.hits.len()), (0, 0));
    let instead = none.asked.unwrap().instead;
    let package = instead.iter().find(|w| w.what == "package").unwrap();
    assert_eq!(
        (package.asked.as_str(), package.instead[0].as_str()),
        ("ChipCap(I0603)", "ChipCap(I0805)")
    );
    // The advice holds: written so, there are as many as it says.
    let like = "Capacitor(value: 2.2µF ± 10%, dielectric: X7R)";
    let written = asked(&mut editor, of("", |a| a.like = Some(like.to_owned())));
    assert_eq!(written.total, package.parts);
    // A curated part is itself.
    let own = asked(&mut editor, of("", |a| a.fits = Some("u1".to_owned())));
    assert_eq!(names(&own), [("project", "src/main.zap::Ldo")]);
}

#[test]
fn a_part_that_is_only_written_down_takes_ranges() {
    let mut editor = editor(shelves());
    let like = |text: &str| {
        let text = text.to_owned();
        of("", move |a| {
            a.like = Some(text.clone());
            a.limit = Some(1000);
        })
    };
    let found = asked(
        &mut editor,
        like("Resistor(value: 1kΩ .. 2.1kΩ, package: Chip(I0402))"),
    );
    let values: std::collections::BTreeSet<&str> = found.hits.iter().map(|h| h.value.as_str()).collect();
    assert!(
        values.contains("2kΩ ± 1%") && !values.contains("1kΩ ± 1%"),
        "{values:?}"
    );
    assert!(found.hits.iter().all(|h| h.package == "Chip(I0402)"));
    let found = asked(
        &mut editor,
        like("Capacitor(value: 80nF .. 120nF, v_rated: >= 25V, package: ChipCap(I0402))"),
    );
    assert!(
        found.total > 0
            && found
                .hits
                .iter()
                .all(|h| h.arguments["v_rated"].starts_with(">= "))
    );

    for bad in ["Resistor(", "Ldo()", "Resistor(value: 5V)"] {
        let request = Request::Query(like(bad));
        let message = ClientMessage {
            id: RequestId(3),
            request,
        };
        let out = editor.handle(Input::Message(CLIENT, message));
        let refused = matches!(&out[..], [Output::Send(_, ServerMessage::Reply { reply: Reply::Failed { code, .. }, .. })]
            if code == zap_session::editor::codes::BAD_QUERY);
        assert!(refused, "{bad}: {out:?}");
    }
}

fn page(editor: &mut Editor, source: &str, id: &str) -> PartPage {
    let request = Request::Query(Query::Part {
        source: source.to_owned(),
        id: id.to_owned(),
        like: None,
        quantity: None,
        drawings: Some(true),
    });
    let id = RequestId(4);
    let mut out = editor.handle(Input::Message(CLIENT, ClientMessage { id, request }));
    out.extend(editor.settle());
    let pages = out.into_iter().filter_map(|o| match o {
        Output::Send(_, ServerMessage::Answer { answer, .. }) => match answer.result {
            QueryResult::Part(page) => Some(*page),
            other => panic!("no page: {other:?}"),
        },
        Output::Send(_, ServerMessage::Reply { reply, .. }) => panic!("{reply:?}"),
        _ => None,
    });
    pages.last().expect("a page")
}

/// Pins with their pads, in the order of the part.
fn pins(page: &PartPage) -> Vec<(&str, String)> {
    let all = page.pins.iter();
    all.map(|p| (p.name.as_str(), p.pads.join(" "))).collect()
}

#[test]
fn a_page_shows_a_part_wherever_it_is_from_and_says_how_to_place_it() {
    let mut editor = editor(shelves());
    let before = editor.text("src/main.zap");

    // The root file's own component, which nothing can import.
    let own = page(&mut editor, "project", "src/main.zap::Ldo");
    assert_eq!(own.statement, "let u1 = Ldo()\n", "{:?}", own.notes);
    assert_eq!(own.pins.len(), 3, "{own:?}");
    assert_eq!(own.hit.offers.len(), 1);

    let std = page(&mut editor, "std", "std::parts::Ap2112k33");
    assert_eq!(std.statement, "use std::parts::Ap2112k33\nlet u1 = Ap2112k33()\n");
    assert!(std.notes.is_empty(), "{:?}", std.notes);
    for drawing in [&std.symbol, &std.footprint] {
        assert!(drawing.as_ref().is_some_and(|svg| svg.starts_with("<svg")));
    }
    assert!(
        std.body
            .clone()
            .is_some_and(|b| b.height_nm > 0 && b.drawing.is_some_and(|svg| svg.contains("<path")))
    );

    // The part alone, not the board under it: at an angle it is no wider than its footprint is across, and a margin.
    let body = std.body.unwrap();
    let svg = body.drawing.unwrap();
    let (_, width) = svg.split_once("width=\"").unwrap();
    let width: f64 = width.split_once("mm\"").unwrap().0.parse().unwrap();
    let across = ((body.width_nm.pow(2) + body.depth_nm.pow(2)) as f64).sqrt() / 1e6;
    assert!(width <= across + 0.7, "{width} mm for a part of {across} mm");
    // A library has it and the project does not: it looks as it would after it was added.
    let outside = page(&mut editor, "kicad", "Regulator_Linear:AP2112K-1.8");
    assert!(!outside.hit.available);
    assert!(
        outside.symbol.is_some() && outside.footprint.is_some(),
        "{:?}",
        outside.notes
    );
    let expected = [("VIN", "1"), ("GND", "2"), ("EN", "3"), ("VOUT", "5")];
    let expected = expected.map(|(name, pad)| (name.to_lowercase(), pad.to_owned()));
    let mut found: Vec<(String, String)> = Vec::new();
    found.extend(pins(&outside).into_iter().map(|(n, p)| (n.to_lowercase(), p)));
    found.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(found, expected);
    // KiCad says of this one that nothing is connected to it.
    assert_eq!(outside.open_pads, ["4"]);
    assert!(
        outside.statement.starts_with("use kicad::"),
        "{}",
        outside.statement
    );

    assert_eq!(editor.text("src/main.zap"), before);
}

#[test]
fn a_hit_says_what_to_import() {
    let mut editor = editor(shelves());
    let found = asked(&mut editor, of("ldo", |a| a.available = Some(true)));
    assert!(found.hits.iter().all(|h| h.available));
    // The root file has its own components already.
    let own = found.hits.iter().find(|h| h.source == "project").unwrap();
    assert_eq!(
        (own.import.as_deref(), own.ports.as_slice()),
        (None, &["vin", "gnd", "vout"].map(str::to_owned)[..])
    );
    assert_eq!(own.params[1].name, "package");
    let std = found.hits.iter().find(|h| h.name == "Ap2112k33").unwrap();
    assert_eq!(std.import.as_deref(), Some("std::parts::Ap2112k33"));
}

#[test]
fn a_library_part_is_taken_in_or_proposed_or_refused() {
    let mut editor = editor(shelves());
    let mut ask = |client: ClientId, hello: Hello| {
        editor.handle(Input::Connect(client, Authority::Owner));
        let mut send = |id: u64, request: Request| {
            let id = RequestId(id);
            editor.handle(Input::Message(client, ClientMessage { id, request }))
        };
        send(1, Request::Hello(hello));
        send(
            2,
            Request::AddPart {
                source: "kicad".to_owned(),
                id: "Regulator_Linear:AP2112K-1.8".to_owned(),
            },
        )
    };
    let refused = |out: &[Output]| {
        matches!(out, [Output::Send(_, ServerMessage::Reply { reply: Reply::Failed { code, .. }, .. })]
            if code == "session.read_only")
    };
    let out = ask(ClientId(2), Hello::new("eve".to_owned(), Role::Viewer));
    assert!(refused(&out), "{out:?}");
    let job = |out: Vec<Output>| match <[Output; 1]>::try_from(out) {
        Ok([Output::Add(job)]) => job,
        out => panic!("no job: {out:?}"),
    };
    let asked = job(ask(ClientId(3), Hello::agent("claude")));
    let written = job(ask(ClientId(4), Hello::new("bob".to_owned(), Role::Writer)));
    let part = "Regulator_Linear:AP2112K-1.8";
    assert_eq!((asked.part.as_str(), asked.writes), (part, false));
    assert_eq!((written.part.as_str(), written.writes), (part, true));

    // What would be written waits as a proposal that names the dependency and the files.
    let would = Taken {
        files: vec!["lib/kicad/zap.toml".to_owned(), "lib/kicad/src/r.zap".to_owned()],
        dependency: Some("{ path = \"lib/kicad\" }".to_owned()),
        dependencies: None,
    };
    let reply = |out: &[Output], to: ClientId| {
        let mut replies = out.iter().filter_map(|o| match o {
            Output::Send(client, ServerMessage::Reply { reply, .. }) if *client == to => Some(reply.clone()),
            _ => None,
        });
        replies.next_back().unwrap()
    };
    let mut kept = Vec::new();
    let mut propose = || {
        let out = editor.handle(Input::Added(Box::new(asked.done(Ok(would.clone())))));
        kept.extend(out.iter().find_map(|o| match o {
            Output::KeepProposals(all) => Some(all.clone()),
            _ => None,
        }));
        match reply(&out, ClientId(3)) {
            Reply::Proposed { proposal, .. } => proposal,
            other => panic!("{other:?}"),
        }
    };
    let proposal = propose();
    // Asking twice is one proposal.
    assert_eq!(propose(), proposal);
    let [open] = editor.proposals() else {
        panic!("one proposal");
    };
    let changes: Vec<(&str, &str)> = open
        .changes
        .iter()
        .map(|c| (c.file.as_str(), c.path.as_str()))
        .collect();
    assert_eq!(
        changes,
        [
            ("zap.toml", "dependencies.kicad"),
            ("lib/kicad/zap.toml", ""),
            ("lib/kicad/src/r.zap", "")
        ]
    );
    // It outlives the server.
    let mut later = self::editor(shelves());
    later.restore_proposals(kept.pop().unwrap());
    assert_eq!(later.proposals()[0].changes, open.changes);

    // An agent does not accept it; a person does, and then it is written.
    let mut accept = |client: ClientId| {
        let request = Request::Accept { proposal };
        editor.handle(Input::Message(
            client,
            ClientMessage {
                id: RequestId(9),
                request,
            },
        ))
    };
    let out = accept(ClientId(3));
    assert!(
        matches!(reply(&out, ClientId(3)), Reply::Failed { code, .. } if code == "session.human_only"),
        "{out:?}"
    );
    let accepted = job(accept(ClientId(4)));
    assert_eq!((accepted.part.as_str(), accepted.writes), (part, true));
    let done = Taken {
        dependencies: Some(Dependencies::default()),
        ..would
    };
    let out = editor.handle(Input::Added(Box::new(accepted.done(Ok(done)))));
    let Reply::Done { written, .. } = reply(&out, ClientId(4)) else {
        panic!("{out:?}");
    };
    assert_eq!(written, ["lib/kicad/zap.toml", "lib/kicad/src/r.zap", "zap.toml"]);
    assert_eq!(editor.proposals(), []);
}
