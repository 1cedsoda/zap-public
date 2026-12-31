// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What is handed to a fabricator: the divider as a beginner writes it, from the text to the fab folder; what keeps a board
//! from being made; and every board of the repository that names a target.

use std::fs;
use std::path::{Path, PathBuf};

use zap_protocol::{Reply, Request, ServerMessage};
use zap_test::{CASE_PATH, Recorded, discover};

use crate::common::{self, Run, project, zap};

/// Two resistors that nothing connects on the board: no `route`.
const OPEN: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  port vin: Net
  port vout: Net
  port gnd: Net
  let r_top = Resistor(value: 10kΩ ± 1%, package: Chip(I0603)) { a: vin, b: vout }
  let r_bottom = Resistor(value: 10kΩ ± 1%, package: Chip(I0603)) { a: vout, b: gnd }
}
";
const PLACED: &str = "place(r_top, at: (0mm, 0mm))
place(r_bottom, at: (10mm, 0mm))
board_outline(fits(all, margin: 1mm))
";
const CONTEXTS: &str = "use std::fab::JlcpcbStandard2L
use ./main::Main

context Default {
  root: Main()
  target: JlcpcbStandard2L
}
";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn run(dir: &Path, args: &[&str]) -> Run {
    zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
}

fn said(run: &Run) -> String {
    format!("{}{}", run.out, run.err)
}

fn done(dir: &Path, args: &[&str]) {
    let run = run(dir, args);
    assert_eq!(run.code, 0, "{args:?}: {}", said(&run));
}

/// The files of `dir` by name.
fn names(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let mut names: Vec<String> = entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn is_made(dir: &Path) -> bool {
    let fab = dir.join("fab");
    fab.is_dir() && names(&fab).iter().any(|n| n.ends_with("-F_Cu.gbr"))
}

fn open_board(name: &str, layout: &str) -> PathBuf {
    let files = [
        ("zap.toml", "[package]\nname = \"open\"\n"),
        ("src/main.zap", OPEN),
        ("src/main.pcb.zap", layout),
        ("src/contexts.zap", CONTEXTS),
    ];
    project(name, &files)
}

#[test]
fn the_divider_goes_from_its_text_to_the_fab_without_a_finding() {
    let dir = common::copy("examples/divider", "exports-divider");
    for command in ["check", "drc", "export"] {
        done(&dir, &[command, "--deny-warnings"]);
    }
    let files = names(&dir.join("out/fab"));
    for wanted in [
        "divider-F_Cu.gbr",
        "divider-B_Cu.gbr",
        "divider-F_Mask.gbr",
        "divider-F_Paste.gbr",
        "divider-F_Silkscreen.gbr",
        "divider-Edge_Cuts.gbr",
        "divider-pos.csv",
        "divider-job.gbrjob",
    ] {
        assert!(files.iter().any(|f| f == wanted), "{wanted}: {files:?}");
    }
    let read = |name: &str| fs::read_to_string(dir.join("out/fab").join(name)).unwrap();
    let bom = read("divider-bom.csv");
    assert!(
        bom.contains("\"R1 R2\"") && bom.contains("R_0603_1608Metric"),
        "{bom}"
    );
    assert!(bom.contains("Yageo"), "the lock says what is bought: {bom}");
    let copper = read("divider-F_Cu.gbr");
    assert!(copper.contains("TO.N,vout"), "a track of its net");
    assert!(!read("divider-job.gbrjob").contains("Findings"));
    assert!(dir.join("out/divider-fab.zip").is_file());
}

/// The same without what `zap solve` and `zap lock` leave: nobody has to know of them for a first board.
#[test]
fn the_divider_is_made_from_its_text_alone() {
    let dir = common::copy("examples/divider", "exports-divider-text");
    fs::remove_dir_all(dir.join("zap.lock")).unwrap();
    done(&dir, &["export"]);
    assert!(is_made(&dir.join("out")));
}

#[test]
fn a_board_with_an_open_net_is_not_made() {
    let dir = open_board("exports-open", PLACED);
    assert_eq!(
        run(&dir, &["check"]).code,
        0,
        "while it is drawn that is a warning"
    );
    let refused = run(&dir, &["export"]);
    let text = said(&refused);
    assert_eq!(refused.code, 1, "{text}");
    for part in [
        "error[drc.unrouted]",
        "`route(all)`",
        "`zap solve`",
        "`--with-errors`",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(!dir.join("out").exists(), "nothing is written");

    // What other people get of an unfinished board is no fab folder.
    done(&dir, &["export", "--step"]);
    assert!(dir.join("out/open.step").is_file() && !is_made(&dir.join("out")));

    done(&dir, &["export", "--with-errors"]);
    assert!(is_made(&dir.join("out")));
    let job = fs::read_to_string(dir.join("out/fab/open-job.gbrjob")).unwrap();
    let job: serde_json::Value = serde_json::from_str(&job).unwrap();
    let found = &job["Findings"][0];
    assert_eq!(
        (&found["Code"], &found["Severity"]),
        (&"drc.unrouted".into(), &"error".into())
    );
    assert_eq!(found["Path"], "vout");
}

/// Without any layout every net is open for one reason, which is one finding, at the board.
#[test]
fn a_board_without_a_layout_is_one_finding() {
    let dir = open_board("exports-no-layout", "");
    let check = run(&dir, &["check"]);
    assert_eq!(check.err.matches("[drc.unrouted]").count(), 1, "{}", check.err);
    assert!(
        check.err.contains("`Main` has no layout: 1 net is not connected"),
        "{}",
        check.err
    );
    assert!(
        check.err.contains("src/main.zap:5:") && check.err.contains("route(all)"),
        "{}",
        check.err
    );
    assert_eq!(run(&dir, &["export"]).code, 1);
}

/// What `zap new` writes goes to the files of a fab with nothing added but the pins.
#[test]
fn a_new_project_is_made() {
    let base = project("exports-new", &[]);
    done(&base, &["new", "fresh"]);
    let dir = base.join("fresh");
    done(&dir, &["solve"]);
    let export = run(&dir, &["export"]);
    assert_eq!(export.code, 0, "{}", said(&export));
    assert!(is_made(&dir.join("out")));
    // One line for each thing written, from the working directory.
    assert!(export.err.contains("wrote\n  out/fab ("), "{}", export.err);
    assert!(export.err.contains("\n  out/fresh-fab.zip\n"), "{}", export.err);
}

#[test]
fn a_waived_finding_does_not_stop_the_export() {
    let main = OPEN.replace(
        "a: vout, b: gnd }\n",
        "a: vout, b: gnd }\n  waive(\"drc.unrouted\", at: vout, because: \"a wire is soldered on by hand\")\n",
    );
    let main = main.replace(
        "use std::electrical::Net\n",
        "use std::electrical::Net\nuse std::design::waive\n",
    );
    let dir = open_board("exports-waived", PLACED);
    fs::write(dir.join("src/main.zap"), main).unwrap();
    done(&dir, &["export"]);
    assert!(is_made(&dir.join("out")));
}

/// The other nets are connected; what is wrong is a rule of the fab.
#[test]
fn a_board_against_the_rules_of_its_fab_is_not_made() {
    let layout = "place(r_top, at: (0mm, 0mm))\nplace(r_bottom, at: (10mm, 0mm))\nboard_outline(fits(all, margin: 1mm))\nroute(all, width: 0.05mm)\n";
    let dir = open_board("exports-rules", layout);
    let refused = run(&dir, &["export"]);
    let text = said(&refused);
    assert_eq!(refused.code, 1, "{text}");
    assert!(text.contains("error[drc."), "{text}");
    assert!(!dir.join("out").exists());
}

/// The source says both, and the board can be laid out all the same: whoever makes it decides.
#[test]
fn copper_in_a_keepout_is_made_only_with_errors() {
    let layout = "place(r_top, at: (0mm, 0mm))\nplace(r_bottom, at: (10mm, 0mm))\nboard_outline(fits(all, margin: \
                  5mm))\nroute(all)\nkeepout(rect(2mm, 1mm, at: (5mm, 3mm)), on: [top], of: copper)\ncopper(vin, on: top, \
                  shape: rect(1mm, 1mm, at: (5mm, 3mm)))\n";
    let dir = open_board("exports-keepout", layout);
    let refused = run(&dir, &["export"]);
    let text = said(&refused);
    assert_eq!(refused.code, 1, "{text}");
    assert_eq!(text.matches("error[layout.keepout]").count(), 1, "{text}");
    assert!(
        text.contains("`--with-errors`") && !dir.join("out").exists(),
        "{text}"
    );
    let made = run(&dir, &["export", "--with-errors"]);
    let text = said(&made);
    assert_eq!(made.code, 0, "{text}");
    assert_eq!(text.matches("error[layout.keepout]").count(), 1, "{text}");
    let job = fs::read_to_string(dir.join("out/fab/open-job.gbrjob")).unwrap();
    assert!(job.contains("layout.keepout"), "{job}");
    fs::remove_dir_all(dir.join("out")).unwrap();

    let host = common::host(&dir);
    let mut ada = common::Person::new(&host);
    for with_errors in [false, true] {
        let ServerMessage::Reply {
            reply: Reply::Done { findings, .. } | Reply::Failed { findings, .. },
            ..
        } = ada.ask(Request::Export { with_errors })
        else {
            panic!("no answer");
        };
        let found = findings.iter().filter(|f| f.code.as_str() == "layout.keepout");
        assert_eq!(found.count(), 1, "{findings:?}");
        assert_eq!(is_made(&dir.join("out")), with_errors);
    }
}

#[test]
fn a_session_makes_what_the_command_makes() {
    let dir = common::copy("examples/divider", "exports-session");
    done(&dir, &["export"]);
    let read = |of: &Path| -> Vec<(String, Vec<u8>)> {
        let names = names(of).into_iter();
        names
            .map(|n| (n.clone(), fs::read(of.join(n)).unwrap()))
            .collect()
    };
    let by_command = read(&dir.join("out/fab"));
    fs::remove_dir_all(dir.join("out")).unwrap();

    let host = common::host(&dir);
    let mut ada = common::Person::new(&host);
    let reply = ada.ask(Request::Export { with_errors: false });
    let ServerMessage::Reply {
        reply: Reply::Done { written, .. },
        ..
    } = reply
    else {
        panic!("{reply:?}");
    };
    assert_eq!(written, ["out/fab", "out/divider-fab.zip"]);
    assert!(read(&dir.join("out/fab")) == by_command, "the same bytes");
}

#[test]
fn a_session_refuses_what_the_command_refuses() {
    let dir = open_board("exports-session-open", PLACED);
    let host = common::host(&dir);
    let mut ada = common::Person::new(&host);
    let reply = ada.ask(Request::Export { with_errors: false });
    let ServerMessage::Reply {
        reply: Reply::Failed { code, findings, .. },
        ..
    } = reply
    else {
        panic!("{reply:?}");
    };
    assert_eq!(code, "session.not_made");
    let codes: Vec<&str> = findings.iter().map(|f| f.code.as_str()).collect();
    assert_eq!(codes, ["drc.unrouted"]);
    assert!(!dir.join("out").exists());
    let reply = ada.ask(Request::Export { with_errors: true });
    assert!(
        matches!(
            reply,
            ServerMessage::Reply {
                reply: Reply::Done { .. },
                ..
            }
        ),
        "{reply:?}"
    );
    assert!(is_made(&dir.join("out")));
}

/// The divider with its layout changed from `from` to `to`, which its pinned wires do not know.
fn changed_divider(name: &str, (from, to): (&str, &str)) -> PathBuf {
    let dir = common::copy("examples/divider", name);
    let layout = dir.join("src/main.pcb.zap");
    let text = fs::read_to_string(&layout).unwrap();
    let changed = text.replace(from, to);
    assert_ne!(text, changed);
    fs::write(&layout, changed).unwrap();
    dir
}

/// The wires still fit a larger board.
const LARGER: (&str, &str) = ("margin: 1mm", "margin: 2mm");
const UNROUTED: (&str, &str) = ("route(all, width: 0.25mm)", "");

#[test]
fn warnings_about_the_board_are_counted_whether_it_is_made_or_not() {
    let dir = changed_divider("exports-warned", LARGER);
    let made = run(&dir, &["export"]);
    let text = said(&made);
    assert_eq!(made.code, 0, "{text}");
    assert!(is_made(&dir.join("out")));
    assert!(text.contains("1 warning about what is manufactured"), "{text}");
    assert!(text.contains("  1 × pin.stale: "), "{text}");

    let json = run(&dir, &["export", "--message-format", "json"]);
    assert!(json.out.contains("pin.stale"), "{}", said(&json));

    let dir = changed_divider("exports-warned-open", UNROUTED);
    let refused = run(&dir, &["export"]);
    let text = said(&refused);
    assert_eq!(refused.code, 1, "{text}");
    assert!(
        text.contains("  1 × pin.stale: ") && text.contains("1 finding against the board"),
        "{text}"
    );
}

#[test]
fn a_session_says_the_warnings_after_what_is_against_the_board() {
    for (name, to, wanted) in [
        ("exports-session-warned", LARGER, vec!["pin.stale"]),
        (
            "exports-session-warned-open",
            UNROUTED,
            vec!["drc.unrouted", "pin.stale"],
        ),
    ] {
        let dir = changed_divider(name, to);
        let host = common::host(&dir);
        let mut ada = common::Person::new(&host);
        let reply = ada.ask(Request::Export { with_errors: false });
        let ServerMessage::Reply {
            reply: Reply::Done { findings, .. } | Reply::Failed { findings, .. },
            ..
        } = &reply
        else {
            panic!("{reply:?}");
        };
        let codes: Vec<&str> = findings.iter().map(|f| f.code.as_str()).collect();
        assert_eq!(codes, wanted, "{reply:?}");
    }
}

/// The codes of the warnings an export counts.
fn warned(text: &str) -> String {
    let codes = text
        .lines()
        .filter_map(|l| l.strip_prefix("  ")?.split_once(" × ")?.1.split_once(": "));
    let codes: Vec<&str> = codes.map(|(code, _)| code).collect();
    match codes.is_empty() {
        true => String::new(),
        false => format!("; warns: {}", codes.join(", ")),
    }
}

/// `made`, or the codes of the errors that keep it from being made, and the warnings.
fn outcome(dir: &Path, context: Option<&str>) -> String {
    let mut args = vec!["export"];
    args.extend(context.iter().flat_map(|c| ["--context", *c]));
    let run = run(dir, &args);
    let out = context.map_or(dir.join("out"), |c| dir.join("out").join(c));
    if run.code == 0 {
        assert!(is_made(&out), "{}: {}", dir.display(), said(&run));
        return format!("made{}", warned(&said(&run)));
    }
    assert!(!is_made(&out), "{}: refused and made", dir.display());
    let text = said(&run);
    let mut codes: Vec<&str> = text
        .split("error[")
        .skip(1)
        .filter_map(|rest| rest.split(']').next())
        .collect();
    codes.sort_unstable();
    codes.dedup();
    assert!(!codes.is_empty(), "{} says no reason: {text}", dir.display());
    format!("{}{}", codes.join(", "), warned(&text))
}

/// Every example in every context, and every board of the corpus that names a target: it is made, or it says why not. The
/// boards of the corpus are mostly there to have a finding.
#[test]
fn every_board_is_made_or_says_why_not() {
    let root = repository();
    let recorded = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/recorded/exports.txt");
    let mut out = Recorded::new(recorded);
    let examples = names(&root.join("examples"));
    let is_project = |name: &&String| root.join("examples").join(name).join("zap.toml").is_file();
    for example in examples.iter().filter(is_project) {
        let from = root.join("examples").join(example);
        let beside: &[&str] = if example == "panel" { &["sensor-node"] } else { &[] };
        let name = format!("exports-all-{example}");
        let dir = common::copy_with(&format!("examples/{example}"), &name, beside);
        let contexts = fs::read_to_string(from.join("src/contexts.zap")).unwrap_or_default();
        let contexts: Vec<&str> = contexts
            .lines()
            .filter_map(|l| l.strip_prefix("context ")?.split([' ', '{']).next())
            .collect();
        if contexts.is_empty() {
            out.add(&format!("examples/{example}"), outcome(&dir, None));
        }
        for context in contexts {
            out.add(
                &format!("examples/{example} {context}"),
                outcome(&dir, Some(context)),
            );
        }
    }
    for file in discover(&root.join("spec/corpus")).0 {
        for case in &file.cases {
            let files = case.all_files();
            let names_target = |text: &str| text.lines().any(|l| l.trim_start().starts_with("target:"));
            if !files.iter().any(|(_, t)| names_target(t)) {
                continue;
            }
            let name = format!("{}.{}", file.stem(), case.name);
            let manifest = format!("[package]\nname = \"case\"\nmain = \"{CASE_PATH}\"\n");
            let mut all = vec![("zap.toml", manifest.as_str())];
            all.extend(files.iter().map(|(p, t)| (*p, *t)));
            let dir = project(&format!("exports-corpus-{name}"), &all);
            out.add(&format!("corpus {name}"), outcome(&dir, None));
        }
    }
    out.assert();
}
