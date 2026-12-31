// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
// A measurement prints what it measured.
#![allow(clippy::print_stderr)]
//! The budgets of the server on the board of 5,000 parts and 50,000 segments (docs/11, "Performance"): an operation until
//! it is on the disk, the queries of an agent through MCP, and the memory of the open context. Ignored: a measurement, run
//! by hand with `cargo nextest run -p zap --test it --release --run-ignored only budgets:: --no-capture`.

use crate::common;

use std::fs;
use std::time::{Duration, Instant};

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
use serde_json::json;
use zap::api::Session;
use zap::api::mcp::ZapMcp;
use zap::releases::GitReleases;
use zap::server::{Host, load_dir};
use zap_protocol::compare::{Look, Sides};
use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_protocol::{Apply, Query, QueryResult, Reply, Request, ServerMessage, Subscription, ViewKey};
use zap_session::editor::{Editor, ProjectFiles};
use zap_test::designs::{Shape, routed};

const MIB: f64 = 1024.0;

/// The memory of this process that is in RAM, in MiB: now, or the most there ever was.
fn memory(field: &str) -> f64 {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with(field)).unwrap();
    let kib: f64 = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    kib / MIB
}

fn load() -> String {
    fs::read_to_string("/proc/loadavg").unwrap().trim().to_owned()
}

fn told(what: &str, times: &mut [Duration]) {
    times.sort();
    let at = |percent: usize| times[(times.len() * percent).div_ceil(100).max(1) - 1].as_secs_f64() * 1e3;
    eprintln!(
        "{what:<34} {:>4} times: median {:>8.1} ms, p95 {:>8.1} ms, max {:>8.1} ms",
        times.len(),
        at(50),
        at(95),
        at(100)
    );
}

/// What somebody waits who opens the comparison of the board of 5,000 parts with its last commit, and who edits with it
/// open.
#[test]
#[ignore = "measurement"]
fn the_diff_of_a_board_of_5000_parts() {
    let design = routed(&Shape {
        blocks: 132,
        files: 16,
        channels: 8,
    });
    let files = design.files.iter();
    let mut files: Vec<(String, &str)> = files.map(|(p, t)| (format!("src/{p}"), t.as_str())).collect();
    files.push(("zap.toml".to_owned(), "[package]\nname = \"bench\"\n"));
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    let dir = common::project("budgets-diff", &files);
    common::repository(&dir);
    // One placement in a file that several blocks share, so a hundred parts are elsewhere.
    let layout = fs::read_dir(dir.join("src"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with(".pcb.zap") && !p.ends_with("main.pcb.zap"))
        .min()
        .unwrap();
    let text = fs::read_to_string(&layout).unwrap();
    let moved = text.replacen(
        "place(c_dec, at: (20mm, 16mm)",
        "place(c_dec, at: (20mm, 17mm)",
        1,
    );
    assert_ne!(text, moved, "{}", layout.display());
    fs::write(&layout, &moved).unwrap();
    eprintln!("load before: {}", load());

    // Within one program: what the network takes is another matter.
    let editor = Editor::open(ProjectFiles {
        name: "bench".to_owned(),
        root: "src/main.zap".to_owned(),
        files: load_dir(&dir).unwrap(),
        std: zap_lang::project::stdlib::embedded(),
        releases: Some(GitReleases::new(&dir, None)),
        ..ProjectFiles::default()
    })
    .unwrap();
    let host = Host::start(editor, Some(dir.clone()));
    let mut ada = common::Person::new(&host);
    let sides = Sides::of(None, None, None, None);
    let board = |look| ViewKey::Diff {
        sides: sides.clone(),
        sheet: None,
        look,
    };
    let first = ViewKey::first();
    let with = |more: &[ViewKey]| Request::Subscribe(Subscription::all([&first[..], more].concat()));
    let timed = |what: &str, ada: &mut common::Person, request: Request| {
        let start = Instant::now();
        let answer = ada.ask(request);
        eprintln!("{what:<44} {:>8.0} ms", start.elapsed().as_secs_f64() * 1e3);
        answer
    };
    timed("opened with both views", &mut ada, with(&[]));
    // Until the server has nothing left to compute.
    let settle = |what: &str, ada: &mut common::Person| {
        let start = Instant::now();
        loop {
            let findings = Query::read("findings", &Default::default()).unwrap();
            match ada.ask(Request::Query(findings)) {
                ServerMessage::Answer { answer, .. } if answer.current => break,
                _ => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        eprintln!("{what:<44} {:>8.0} ms", start.elapsed().as_secs_f64() * 1e3);
    };
    let place = |x_nm: i64| {
        Request::Apply(Apply::new(vec![Operation::SetPlacement {
            instance: ObjectPath::parse("Main.r_sda"),
            x_nm,
            y_nm: 5_000_000,
            rot_udeg: 90_000_000,
            side: Side::Top,
            locked: false,
        }]))
    };
    settle("its board and findings", &mut ada);
    ada.ask(place(15_010_000));
    settle("an edit without a comparison: all of it", &mut ada);
    let diff = || {
        Request::Query(Query::Diff {
            from: None,
            to: None,
            from_context: None,
            to_context: None,
        })
    };
    let answer = timed("the comparison for the first time", &mut ada, diff());
    let ServerMessage::Answer { answer, .. } = answer else {
        panic!("{answer:?}")
    };
    let QueryResult::Diff(report) = &answer.result else {
        panic!("{answer:?}")
    };
    eprintln!("{} changes", report.changes.len());
    assert!(!report.changes.is_empty());
    timed("again", &mut ada, diff());
    timed(
        "the picture of the board",
        &mut ada,
        with(&[board(Look::Overlay)]),
    );
    timed(
        "side by side",
        &mut ada,
        with(&[board(Look::Before), board(Look::After)]),
    );
    let start = Instant::now();
    ada.ask(place(15_020_000));
    eprintln!(
        "an edit: its reply after {:.0} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    let is_compared = |message: &ServerMessage| {
        let views = match message {
            ServerMessage::Delta(delta) => &delta.scenes,
            _ => return false,
        };
        views.iter().any(|s| matches!(s.view, ViewKey::Diff { .. }))
    };
    while !is_compared(&ada.next(Duration::from_secs(120))) {}
    eprintln!(
        "an edit: the comparison after {:.0} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    eprintln!("load after: {}", load());
}
#[tokio::test(flavor = "multi_thread")]
#[ignore = "measurement"]
async fn the_server_with_a_board_of_5000_parts() {
    let design = routed(&Shape {
        blocks: 132,
        files: 16,
        channels: 8,
    });
    let manifest = "[package]\nname = \"bench\"\n";
    let files = design.files.iter();
    let mut files: Vec<(String, &str)> = files.map(|(p, t)| (format!("src/{p}"), t.as_str())).collect();
    files.push(("zap.toml".to_owned(), manifest));
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    let dir = common::project("budgets", &files);
    eprintln!("load before: {}", load());

    let before = memory("VmRSS:");
    let start = Instant::now();
    let host = common::host(&dir);
    let mut ada = common::Person::new(&host);
    ada.ask(Request::Subscribe(Subscription::all(vec![
        ViewKey::root_sheet(),
        ViewKey::Board,
    ])));
    eprintln!("opened with both views in {:.1} s", start.elapsed().as_secs_f64());

    let (server_side, client_side) = tokio::io::duplex(1 << 20);
    let mcp = ZapMcp::new(Session::Local(host.handle()));
    tokio::spawn(async move {
        let running = mcp.serve(server_side).await.unwrap();
        let _ = running.waiting().await;
    });
    let agent = ClientConfig::new(ClientCapabilities::default(), Implementation::new("agent", "1.0"))
        .serve(client_side)
        .await
        .unwrap();
    for (tool, arguments) in [
        ("query.instances", json!({"prefix": "g7"})),
        ("query.nets", json!({"prefix": "g7.lp"})),
        ("query.fields", json!({"prefix": "g7.lp"})),
        ("query.explain", json!({"path": "g7.lp.r.value"})),
        ("query.findings", json!({"severity": "error"})),
        ("query.instances", json!({})),
    ] {
        let mut times = Vec::new();
        for n in 0..41 {
            let arguments = arguments.as_object().unwrap().clone();
            let start = Instant::now();
            let call = json!({ "id": tool, "arguments": arguments });
            let request =
                CallToolRequestParams::new("run_tool").with_arguments(call.as_object().unwrap().clone());
            let result = agent.call_tool(request).await.unwrap();
            assert_ne!(result.is_error, Some(true), "{tool}: {result:?}");
            match n {
                0 => eprintln!(
                    "{tool} for the first time: {:.1} ms",
                    start.elapsed().as_secs_f64() * 1e3
                ),
                _ => times.push(start.elapsed()),
            }
        }
        told(&format!("{tool} {arguments}"), &mut times);
    }

    let layout = dir.join("src/main.pcb.zap");
    // The editor lays out and checks the board behind an edit: one at a time says what the operation itself costs, one
    // after the other what somebody waits who goes on at once.
    let (mut alone, mut in_a_row) = (Vec::new(), Vec::new());
    let (mut told_alone, mut told_in_a_row) = (Vec::new(), Vec::new());
    for n in 1..=20 {
        let is_alone = n <= 10;
        if is_alone {
            std::thread::sleep(Duration::from_secs(8));
        }
        let place = Operation::SetPlacement {
            instance: ObjectPath::parse("Main.r_sda"),
            x_nm: 15_000_000 + n * 10_000,
            y_nm: 5_000_000,
            rot_udeg: 90_000_000,
            side: Side::Top,
            locked: false,
        };
        let wanted = format!("{}mm", 15.0 + n as f64 / 100.0);
        let start = Instant::now();
        let id = ada.tell(Request::Apply(Apply::new(vec![place])));
        while !fs::read_to_string(&layout).unwrap().contains(&wanted) {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "`{wanted}` is not on the disk"
            );
            std::thread::sleep(Duration::from_micros(200));
        }
        let times = if is_alone { &mut alone } else { &mut in_a_row };
        times.push(start.elapsed());
        let answer = ada.answer(id);
        let is_done = matches!(
            &answer,
            ServerMessage::Reply {
                reply: Reply::Done { .. },
                ..
            }
        );
        assert!(is_done, "{answer:?}");
        let times = if is_alone {
            &mut told_alone
        } else {
            &mut told_in_a_row
        };
        times.push(start.elapsed());
    }
    told("an operation written, alone", &mut alone);
    told("its reply, with both views", &mut told_alone);
    told("an operation written, in a row", &mut in_a_row);
    told("its reply, with both views", &mut told_in_a_row);
    eprintln!(
        "memory: {before:.0} MiB before, {:.0} MiB with the context open, {:.0} MiB at most",
        memory("VmRSS:"),
        memory("VmHWM:")
    );
    eprintln!("load after: {}", load());
}
