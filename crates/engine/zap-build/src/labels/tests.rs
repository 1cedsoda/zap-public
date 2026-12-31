use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_model::Path;

use super::{NoLabels, Shown};
use crate::designate::Role;
use crate::{Build, BuildOptions};

const MAIN: &str = "use std::units::*
use std::geometry::grid
use std::package::*
use std::passive::Resistor

board Main(pro: Bool = false) {
  net a
  net b
  let r_b = Resistor(value: 1kΩ, package: Chip(I0603)) { a: a, b: b }
  when pro { let r_a = Resistor(value: 3kΩ, package: Chip(I0603)) { a: a, b: b } }
}
board Tag() {
  net a
  net b
  let r = Resistor(value: 2kΩ, package: Chip(I0603)) { a: a, b: b }
}
panel Array(of: [module], array: (Int, Int)) {
  let board: {keys(grid(pitch: (1mm, 1mm), n: array)): module} = of[rem(index[0], of.len)]()
}
";
const CONTEXTS: &str = "use std::build::*
use ./main::{Main, Tag, Array}
context Default { root: Main() }
context Pro extends Default { root: Main(pro: true) }
context Alone extends Default { root: Tag() }
context Run extends Default {
  root: Array(of: [Main, Tag], array: (2, 2))
  designators: Designators {
    print: scope(of: board),
    assembly: scope(of: panel, policy: prefix_board(\"{board}{copy}-{print}\")),
  }
}
";

fn build(options: BuildOptions) -> Build {
    let world = MemoryWorld::builder()
        .file("zap.toml", "[package]\nname = \"run\"\n")
        .file("src/main.zap", MAIN)
        .file("src/contexts.zap", CONTEXTS);
    let world = ProjectWorld::new(world.build().unwrap(), stdlib::embedded());
    let root = world.resolve(&Root::Project, &VPath::new("src/main.zap").unwrap());
    let build = Build::new(Arc::new(world), root.unwrap(), options);
    let e = build.elaborated();
    assert!(
        e.elaborated && !e.diagnostics.has_errors(),
        "{:#?}",
        e.diagnostics
    );
    build
}

fn of(context: &str) -> Build {
    build(BuildOptions {
        context: Some(context.to_owned()),
        ..BuildOptions::default()
    })
}

fn shown(role: Role, context: Option<&str>, place: Option<&str>) -> Shown {
    Shown {
        role,
        context: context.map(str::to_owned),
        place: place.map(|p| Path::parse(p).unwrap()),
    }
}

fn texts(build: &Build, shown: &Shown) -> Vec<String> {
    let labels = build.labels(shown).unwrap();
    labels
        .texts
        .iter()
        .map(|(path, text)| format!("{path} {text}"))
        .collect()
}

#[test]
fn a_board_alone_shows_the_numbers_of_each_copy_in_a_run() {
    let alone = of("Default");
    assert_eq!(texts(&alone, &shown(Role::Assembly, None, None)), ["r_b R1"]);
    let run = |place| shown(Role::Assembly, Some("Run"), place);
    assert_eq!(texts(&alone, &run(None)), ["r_b A1-R1"]);
    assert_eq!(texts(&alone, &run(Some("board[(0, 1)]"))), ["r_b A2-R1"]);
    // Another module stands there: the first copy it is.
    assert_eq!(texts(&alone, &run(Some("board[(1, 1)]"))), ["r_b A1-R1"]);
    let labels = alone.labels(&run(None)).unwrap();
    let places: Vec<String> = labels.places.iter().map(ToString::to_string).collect();
    assert_eq!(places, ["board[(0, 0)]", "board[(0, 1)]"]);
    assert_eq!(texts(&alone, &shown(Role::Print, Some("Run"), None)), ["r_b R1"]);
}

#[test]
fn a_module_without_a_context_shows_those_of_a_run() {
    let tag = build(BuildOptions {
        module: Some(("src/main.zap".to_owned(), "Tag".to_owned())),
        ..BuildOptions::default()
    });
    let run = shown(Role::Assembly, Some("Run"), Some("board[(1, 1)]"));
    assert_eq!(texts(&tag, &run), ["r B2-R1"]);
}

#[test]
fn a_panel_shows_those_of_its_board_alone_and_no_others() {
    let of_main = texts(&of("Run"), &shown(Role::Print, Some("Default"), None));
    assert_eq!(of_main, ["board[(0, 0)].r_b R1", "board[(0, 1)].r_b R1"]);
    // A part the other context does not have has no number there.
    assert_eq!(
        texts(&of("Pro"), &shown(Role::Print, Some("Default"), None)),
        ["r_b R1"]
    );
}

#[test]
fn what_has_nothing_in_common_is_refused() {
    let alone = of("Default");
    let labels = |context| {
        alone
            .labels(&shown(Role::Print, Some(context), None))
            .unwrap_err()
    };
    assert_eq!(labels("Alone"), NoLabels::Unrelated);
    assert_eq!(labels("Nope"), NoLabels::UnknownContext);
}

#[test]
fn a_shown_designator_is_drawn_and_leaves_the_board_as_it_is() {
    let alone = of("Default");
    let board = &alone.layout().board;
    let labels = alone.labels(&shown(Role::Assembly, Some("Run"), None)).unwrap();
    let drawn = alone.labelled(board, &labels);
    assert!(drawn.legends[0].strokes.len() > board.legends[0].strokes.len());
    assert_eq!(drawn.placements, board.placements);
    let own = alone.labels(&Shown::default()).unwrap();
    assert!(matches!(
        alone.labelled(board, &own),
        std::borrow::Cow::Borrowed(_)
    ));
}
