// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The pinned placement and routing of the sensor node (`examples/sensor-node`), through the `zap` command: contexts
//! share them, a change moves nothing it does not touch, `--fresh` gives what a project without a history gets.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use zap_solvers::board::place::Spot;
use zap_solvers::board::tracks::Wire;
use zap_solvers::solver::{PinFile, Pins};

const PLACE: &str = "zap.lock/place/Main.toml";
const ROUTE: &str = "zap.lock/route/Main.toml";
const LAYOUT: &str = "src/main.pcb.zap";

struct Project(PathBuf);

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

impl Project {
    /// The sensor node without any pins of its board.
    fn sensor_node(name: &str) -> Project {
        let project = Project::as_committed(name);
        for solver in ["place", "route"] {
            let _ = fs::remove_dir_all(project.0.join("zap.lock").join(solver));
        }
        project
    }

    fn as_committed(name: &str) -> Project {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pins").join(name);
        let _ = fs::remove_dir_all(&dir);
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
        copy(&example, &dir);
        Project(dir)
    }

    /// Runs `zap` with `args`: the exit code and everything it said.
    fn zap(&self, args: &[&str]) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_zap"))
            .current_dir(&self.0)
            .args(args)
            .env_remove("ZAP_STD")
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr]
            .map(|s| String::from_utf8(s).unwrap())
            .concat();
        (out.status.code().unwrap(), said)
    }

    fn done(&self, args: &[&str]) -> String {
        let (code, said) = self.zap(args);
        assert_eq!(code, 0, "{args:?}: {said}");
        said
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap()
    }

    fn edit(&self, path: &str, from: &str, to: &str) {
        let text = self.read(path);
        assert!(text.contains(from), "`{from}` in {path}");
        fs::write(self.0.join(path), text.replace(from, to)).unwrap();
    }

    fn pins(&self) -> [String; 2] {
        [self.read(PLACE), self.read(ROUTE)]
    }

    /// The wires of `Proto`, the context in force.
    fn wires(&self) -> Pins<Wire> {
        let file = PinFile::from_text(&self.read(ROUTE)).unwrap();
        file.for_user("Proto").unwrap().read().unwrap()
    }

    fn spots(&self) -> Pins<Spot> {
        let file = PinFile::from_text(&self.read(PLACE)).unwrap();
        file.for_user("Proto").unwrap().read().unwrap()
    }
}

fn changed<T: PartialEq>(before: &Pins<T>, after: &Pins<T>) -> BTreeSet<String> {
    let names: BTreeSet<&String> = before.items.keys().chain(after.items.keys()).collect();
    let result = |pins: &Pins<T>, name: &String| pins.items.get(name).is_some_and(|p| p.result.is_some());
    names
        .into_iter()
        .filter(|name| match (before.items.get(*name), after.items.get(*name)) {
            (Some(a), Some(b)) => a.result != b.result,
            _ => result(before, name) || result(after, name),
        })
        .cloned()
        .collect()
}

#[test]
fn contexts_with_equal_inputs_share_the_pins() {
    let project = Project::sensor_node("shared");
    let said = project.done(&["check"]);
    assert_eq!(said.matches("[pin.missing]").count(), 1, "{said}");
    assert!(!said.contains("unrouted]"), "{said}");
    assert!(!project.0.join(PLACE).exists(), "a check writes nothing");
    project.done(&["solve", "--context", "Proto"]);
    let first = project.pins();
    let said = project.done(&["solve", "--context", "UsbOnly"]);
    assert!(
        said.contains("place Main: as pinned") && said.contains("route Main: as pinned"),
        "{said}"
    );
    for (path, before) in [PLACE, ROUTE].iter().zip(&first) {
        let (before, after) = (
            PinFile::from_text(before).unwrap(),
            PinFile::from_text(&project.read(path)).unwrap(),
        );
        let [one] = after.claims() else {
            panic!("{path} has several results")
        };
        assert_eq!(
            one.used_by,
            BTreeSet::from(["Proto".to_owned(), "UsbOnly".to_owned()])
        );
        assert_eq!(one.items, before.claims()[0].items);
        assert_eq!(one.inputs, before.claims()[0].inputs);
    }
    let kept = project.pins();
    for context in ["Proto", "UsbOnly"] {
        let said = project.done(&["check", "--context", context]);
        assert!(!said.contains("pin."), "{said}");
    }
    assert_eq!(project.pins(), kept);
}

#[test]
fn a_change_moves_no_unrelated_part() {
    let project = Project::sensor_node("change");
    project.done(&["solve"]);
    let (spots, wires) = (project.spots(), project.wires());
    assert!(
        !spots.items.is_empty() && wires.items.len() > 20,
        "{} wires",
        wires.items.len()
    );

    // The sensor moves by half a millimetre.
    project.edit(
        LAYOUT,
        "place(sensor, at: (51mm, 22mm))",
        "place(sensor, at: (51.5mm, 22mm))",
    );
    let said = project.done(&["check"]);
    assert!(said.contains("pin.stale"), "{said}");
    assert_eq!(
        changed(&wires, &project.wires()),
        BTreeSet::new(),
        "a check writes nothing"
    );
    let said = project.done(&["solve"]);
    assert_eq!(changed(&spots, &project.spots()), BTreeSet::new(), "{said}");
    let again = changed(&wires, &project.wires());
    let of_others: Vec<&String> = again.iter().filter(|name| !name.contains("sensor.")).collect();
    assert!(!again.is_empty() && of_others.is_empty(), "{of_others:?}: {said}");
    let said = project.done(&["check"]);
    assert!(!said.contains("pin."), "{said}");
}

/// The committed places are those of 0.3, not what solving from nothing gives: a new version of the solvers has to leave
/// them and the copper between them alone.
#[test]
fn new_versions_of_the_solvers_move_nothing_that_fits() {
    let project = Project::as_committed("versions");
    project.done(&["solve"]);
    let (spots, wires) = (project.spots(), project.wires());
    for (path, forget_asked) in [(PLACE, true), (ROUTE, false)] {
        let other = |line: &str| -> String {
            if line.starts_with("version = ") {
                return "version = 1\n".to_owned();
            }
            if line.starts_with("inputs = ") {
                return "inputs = \"of another version\"\n".to_owned();
            }
            match line.split_once("asked = \"") {
                Some((name, rest)) if forget_asked => {
                    let (_, rest) = rest.split_once('"').unwrap();
                    format!("{name}asked = \"of another version\"{rest}\n")
                }
                _ => format!("{line}\n"),
            }
        };
        let text: String = project.read(path).lines().map(other).collect();
        fs::write(project.0.join(path), text).unwrap();
    }
    let said = project.done(&["solve"]);
    assert_eq!(changed(&spots, &project.spots()), BTreeSet::new(), "{said}");
    assert_eq!(changed(&wires, &project.wires()), BTreeSet::new(), "{said}");
    project.done(&["solve", "--fresh", "place"]);
    assert_ne!(changed(&spots, &project.spots()), BTreeSet::new());
}

#[test]
fn fresh_gives_what_a_project_without_a_history_gets() {
    let project = Project::sensor_node("fresh");
    project.done(&["solve"]);
    let first = project.pins();
    // There and back again, solved with least change both times.
    let (at, away) = (
        "place(sensor, at: (51mm, 22mm))",
        "place(sensor, at: (48.5mm, 24mm))",
    );
    project.edit(LAYOUT, at, away);
    project.done(&["solve"]);
    project.edit(LAYOUT, away, at);
    project.done(&["solve"]);
    project.done(&["solve", "--fresh"]);
    assert_eq!(project.pins(), first);
}

#[test]
fn nets_are_routed_by_name_and_the_others_stay() {
    let project = Project::sensor_node("nets");
    project.done(&["solve"]);
    let before = project.wires();
    project.edit(
        LAYOUT,
        "place(sensor, at: (51mm, 22mm))",
        "place(sensor, at: (51.5mm, 22mm))",
    );
    let (code, said) = project.zap(&["solve", "route", "nothing"]);
    assert!(
        code == 2 && said.contains("no part or net of this name"),
        "{code} {said}"
    );
    project.done(&["solve", "route", "v3"]);
    let again = changed(&before, &project.wires());
    assert!(!again.is_empty() && again.len() < before.items.len(), "{again:?}");
}
