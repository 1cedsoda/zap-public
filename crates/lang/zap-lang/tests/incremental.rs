// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The queries against a build from scratch: random edits of the corpus and of generated designs, and
//! after each one the program, the design and the findings are equal, whatever the caches hold.
#![cfg(feature = "comemo")]

use std::path::Path;
use std::sync::Arc;

use libtest_mimic::{Arguments, Failed, Trial};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::footprint::Options;
use zap_lang::facts::{Kept, lower_design};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::design::Design;
use zap_lang::query::outside::Outside;
use zap_lang::{check, incr, packages, query, symbols};
use zap_test::designs::{Shape, blocks, routed};
use zap_test::{CASE_PATH, CorpusFile, discover};

/// SplitMix64: equal seeds give equal edits on every platform.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let z = usize::try_from((z ^ (z >> 31)) >> 1).unwrap_or(0);
        z % n.max(1)
    }
}

type Files = Vec<(String, String)>;

fn world(files: &Files) -> ProjectWorld<MemoryWorld> {
    let world = files
        .iter()
        .fold(MemoryWorld::builder(), |w, (p, t)| w.file(p.clone(), t.clone()));
    ProjectWorld::new(world.build().expect("a world"), embedded())
}

/// Where the texts of two values part, with the lines before.
fn difference(warm: &impl std::fmt::Debug, cold: &impl std::fmt::Debug) -> String {
    let (warm, cold) = (format!("{warm:#?}"), format!("{cold:#?}"));
    let (warm, cold): (Vec<&str>, Vec<&str>) = (warm.lines().collect(), cold.lines().collect());
    let at = warm.iter().zip(&cold).take_while(|(a, b)| a == b).count();
    let around =
        |lines: &[&str]| lines[at.saturating_sub(25).min(lines.len())..(at + 6).min(lines.len())].join("\n");
    format!("\n{}\nfrom scratch:\n{}", around(&warm), around(&cold))
}
/// What a build leaves for the one after the next edit.
struct Last {
    program: incr::KeyedProgram,
    design: Design,
    kept: Arc<Kept>,
    /// How many `track` statements lowering read.
    tracks_read: usize,
}

/// Builds `files` both ways; the difference, if there is one.
fn compare(files: &Files, root: &str) -> Result<(), String> {
    compare_after(files, root, &mut None).map(drop)
}

/// As [`compare`], and lowers the design after `last`, whose place the new one takes. How many instances that took anew.
fn compare_after(files: &Files, root: &str, last: &mut Option<Last>) -> Result<Option<usize>, String> {
    let world = world(files);
    let id = world
        .resolve(&Root::Project, &VPath::new(root).expect("a path"))
        .expect("the root");
    let links = ProjectLinks::default();
    let cold = check(&world, id, &links);
    let warm = incr::check(&world, id, &links);
    if cold.diagnostics != warm.checked.diagnostics {
        return Err(format!(
            "check: {:#?}\nfrom scratch: {:#?}",
            warm.checked.diagnostics, cold.diagnostics
        ));
    }
    if cold.types != warm.checked.types {
        return Err("the types differ".to_owned());
    }
    if cold.signatures != warm.checked.signatures {
        return Err("the signatures differ".to_owned());
    }
    let outside = Outside {
        world: Some(&world),
        ..Outside::default()
    };
    let (cold_design, cold_found) = query::design::check_with(&cold, outside);
    let context = query::context::default(&warm.checked.program);
    let earlier = last.as_ref().map(|l| &l.design);
    let (warm_design, warm_found) = incr::build(&warm, context, outside, &[], &[], earlier);
    if cold_found != warm_found {
        return Err(format!(
            "findings: {warm_found:#?}\nfrom scratch: {cold_found:#?}"
        ));
    }
    if let (Some(cold_design), Some(warm_design)) = (&cold_design, &warm_design) {
        let options = Options::default();
        let w = query::world::World::new(&cold);
        let (packages, symbols) = incr::parts(&warm, warm_design, &options);
        if packages != packages::build(&w, cold_design, &options) {
            return Err("the land patterns differ".to_owned());
        }
        if symbols != symbols::build(&w, cold_design) {
            return Err("the drawings differ".to_owned());
        }
    }
    if cold_design != warm_design {
        return Err(format!(
            "the designs differ: {}",
            difference(&warm_design, &cold_design)
        ));
    }
    let Some(design) = warm_design else {
        return Ok(None);
    };
    let (options, w) = (Options::default(), warm.values(outside));
    let earlier = last
        .as_ref()
        .and_then(|l| warm.earlier(&l.program, &l.design, &l.kept));
    let mut again = lower_design(&w, &design, None, &options, None, earlier.as_ref());
    let mut fresh = lower_design(&warm.values(outside), &design, None, &options, None, None);
    let (anew, tracks_read) = (again.anew, again.tracks_read);
    let kept = again.kept.take();
    (again.anew, fresh.anew, fresh.kept) = (0, 0, None);
    (again.tracks_read, fresh.tracks_read) = (0, 0);
    if format!("{again:?}") != format!("{fresh:?}") || again.design.netlist() != fresh.design.netlist() {
        return Err(format!(
            "lowered after the edit another design, {anew} instances anew: {}",
            difference(&again, &fresh)
        ));
    }
    if let Some(kept) = kept {
        *last = Some(Last {
            program: warm,
            design,
            kept,
            tracks_read,
        });
    }
    Ok(Some(anew))
}

/// An edit of one value takes only what it reaches anew, however large the design is and wherever later places move to.
fn carried() -> Result<(), Failed> {
    let anew = |blocks_of: usize| -> Result<(usize, Vec<usize>), Failed> {
        // Two blocks for each module: the edit reaches as many instances in a large design as in a small one.
        let mut design = blocks(&Shape {
            blocks: blocks_of,
            files: blocks_of / 2,
            channels: 2,
        });
        let file = design.files.iter().position(|(p, _)| *p == design.edit.0);
        let file = file.expect("the file of the edit");
        let mut last = None;
        let all = compare_after(&design.files, design.root, &mut last)?.expect("a design");
        let text = std::mem::take(&mut design.edit.1);
        let mut out = Vec::new();
        let values = [
            "221nF ± 10%",
            "2210nF ± 10%",
            "1nF ± 10%",
            "0.22uF ± 10%",
            "100nF ± 10%",
            "220nF",
            "220nF ± 5%",
            "100nF ± 10%",
            "80nF .. 120nF",
            "1nF",
        ];
        for value in values {
            design.files[file].1 = text.replacen("220nF ± 10%", value, 1);
            out.push(compare_after(&design.files, design.root, &mut last)?.expect("a design"));
        }
        // The same again changes nothing.
        assert_eq!(compare_after(&design.files, design.root, &mut last)?, Some(0));
        Ok((all, out))
    };
    let (small, large) = (anew(4)?, anew(20)?);
    assert!(large.0 > 3 * small.0, "{small:?}, {large:?}");
    assert_eq!(small.1, large.1);
    assert!(small.1.iter().all(|n| 4 * n < small.0), "{small:?}");
    Ok(())
}

/// A track is read again where its statement changed, and not after an edit of a value, also where that moves places.
fn tracks_carried() -> Result<(), Failed> {
    let read = |blocks: usize| -> Result<Vec<usize>, Failed> {
        // Two blocks for each module, with three tracks for each of two channels.
        let mut design = routed(&Shape {
            blocks,
            files: blocks / 2,
            channels: 2,
        });
        let mut last = None;
        let mut out = Vec::new();
        let mut run = |files: &Files| -> Result<(), Failed> {
            compare_after(files, design.root, &mut last)?;
            out.push(last.as_ref().map_or(0, |l: &Last| l.tracks_read));
            Ok(())
        };
        run(&design.files)?;
        let at = |files: &Files, path: &str| files.iter().position(|(p, _)| p == path);
        let file = at(&design.files, &design.edit.0).expect("the file of the edit");
        for value in ["221nF", "2210nF", "1nF"] {
            design.files[file].1 = design.edit.1.replacen("220nF", value, 1);
            run(&design.files)?;
        }
        let layout = at(&design.files, &design.edit.0.replace(".zap", ".pcb.zap")).expect("its layout");
        for width in ["0.16mm", "0.175mm"] {
            let text = &design.files[layout].1;
            let from = text.find("width: ").expect("a track") + "width: ".len();
            let to = from + text[from..].find(',').expect("the end of the width");
            design.files[layout].1.replace_range(from..to, width);
            run(&design.files)?;
        }
        Ok(out)
    };
    // The statement with another width, in both blocks of its module.
    assert_eq!(read(4)?, [24, 0, 0, 0, 2, 2]);
    assert_eq!(read(12)?, [72, 0, 0, 0, 2, 2]);
    Ok(())
}

/// Another style of the symbols changes no fragment of a part, only its drawing: [`compare_after`] compares that.
fn styles_carried() -> Result<(), Failed> {
    let text = |style: &str| {
        let main = format!(
            "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\nuse std::symbol::Symbol\n\n\
             module Main() {{\n  port a: Net\n  port b: Net\n  {style}\n  let r = Resistor(value: 1kΩ) {{ a: a, b: b }}\n}}\n"
        );
        vec![("main.zap".to_owned(), main)]
    };
    let mut last = None;
    let [ansi, iec] = ["default Symbol(style: ansi)", "default Symbol(style: iec)"];
    for style in [ansi, iec, "", iec, ansi, iec] {
        let anew = compare_after(&text(style), "main.zap", &mut last)?;
        assert!(anew.is_some_and(|n| n > 0), "`{style}` takes the part anew");
    }
    Ok(())
}
const NUMBERS: [&str; 6] = ["0", "1", "2", "3", "7", "40"];

fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| w.starts_with(|c: char| c.is_alphabetic()))
        .collect()
}

/// Adds a file that `files[at]` imports, first or last of its imports. It declares a name that the other may use.
fn add_file(files: &mut Files, at: usize, random: &mut Random) {
    let (path, text) = &files[at];
    let dir = path.rfind('/').map_or("", |i| &path[..=i]);
    let stem = format!("added_{}", files.len());
    let words = words(text);
    let name = words.get(random.below(words.len())).copied().unwrap_or("Added");
    let added = (
        format!("{dir}{stem}.zap"),
        format!("module {name}() {{}}\nmodule Added() {{}}\n"),
    );
    let mut lines: Vec<&str> = text.lines().collect();
    let last = lines
        .iter()
        .rposition(|l| l.starts_with("use "))
        .map_or(0, |i| i + 1);
    let import = format!("use ./{stem}::*");
    lines.insert(if random.below(2) == 0 { 0 } else { last }, &import);
    let text = lines.join("\n") + "\n";
    files[at].1 = text;
    files.push(added);
}
/// One small change of a text, as in an editor: a number, a name, a line, a declaration, a syntax error.
fn edit(text: &str, random: &mut Random) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if lines.is_empty() {
        return "module Main() {}\n".to_owned();
    }
    let at = random.below(lines.len());
    match random.below(11) {
        0 | 1 => {
            // The next line with a number.
            let with = (0..lines.len()).map(|i| (at + i) % lines.len());
            let digits = |l: &str| l.find(|c: char| c.is_ascii_digit());
            if let Some((line, from)) = with.filter_map(|i| Some((i, digits(&lines[i])?))).next() {
                let rest = &lines[line][from..];
                let len = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
                let new = NUMBERS[random.below(NUMBERS.len())];
                lines[line].replace_range(from..from + len, new);
            }
        }
        2 => {
            lines.remove(at);
        }
        3 => lines.insert(at, lines[at].clone()),
        4 => {
            let next = (at + 1) % lines.len();
            lines.swap(at, next);
        }
        5 => lines.insert(at, "// a remark".to_owned()),
        6 => lines.insert(0, "let added = [1, 2].map((x) => x)".to_owned()),
        7 => {
            let words = words(text);
            if words.is_empty() {
                return text.to_owned();
            }
            let (from, to) = (words[random.below(words.len())], words[random.below(words.len())]);
            return text.replacen(from, to, 1);
        }
        // A declaration whose name something may use already.
        kind @ (8 | 9) => {
            let words = words(text);
            let name = words.get(random.below(words.len())).copied().unwrap_or("Added");
            let at = if kind == 8 { lines.len() } else { 0 };
            lines.insert(at, format!("module {name}() {{}}"));
        }
        _ => {
            let line = &mut lines[at];
            line.pop();
        }
    }
    lines.join("\n") + "\n"
}

/// `steps` random edits, one of them in four back to the first text of a file.
fn walk(first: Files, root: &str, steps: usize, random: &mut Random) -> Result<(), Failed> {
    let mut files = first.clone();
    let mut last = None;
    compare_after(&files, root, &mut last)?;
    for step in 0..steps {
        let at = random.below(files.len());
        match (random.below(8), first.get(at)) {
            (0 | 1, Some((_, text))) => files[at].1.clone_from(text),
            (2, _) => add_file(&mut files, at, random),
            _ => files[at].1 = edit(&files[at].1, random),
        }
        incr::evict(8);
        compare_after(&files, root, &mut last).map_err(|why| {
            let texts: String = files.iter().map(|(p, t)| format!("// ---- {p}\n{t}")).collect();
            format!("after edit {step}: {why}\n{texts}")
        })?;
    }
    Ok(())
}

fn corpus(file: &CorpusFile, seed: u64) -> Result<(), Failed> {
    let mut random = Random(seed);
    for case in &file.cases {
        let files = case
            .all_files()
            .into_iter()
            .map(|(p, t)| (p.to_owned(), t.to_owned()))
            .collect();
        walk(files, CASE_PATH, 3, &mut random)
            .map_err(|e| format!("{}: {}", case.name, e.message().unwrap_or("")))?;
    }
    Ok(())
}

fn design(shape: Shape, steps: usize, seed: u64) -> Result<(), Failed> {
    let design = blocks(&shape);
    walk(design.files, design.root, steps, &mut Random(seed))
}

/// What runs again after one capacitor of one block module got another value, and after a remark above everything.
fn reuse() -> Result<(), Failed> {
    let shape = Shape {
        blocks: 5,
        files: 3,
        channels: 2,
    };
    let mut design = blocks(&shape);
    let runs = |files: &Files| {
        let before = incr::counts();
        compare(files, design.root).map(|()| {
            let after = incr::counts();
            (
                after.parsed - before.parsed,
                after.units - before.units,
                after.fragments - before.fragments,
            )
        })
    };
    runs(&design.files)?;
    let file = design
        .files
        .iter()
        .position(|(p, _)| *p == design.edit.0)
        .expect("the file of the edit");
    let mut edited = design.files.clone();
    edited[file].1 = std::mem::take(&mut design.edit.1);
    // The file and the one that imports it; the capacitor before and after the transform, and its block, once as
    // written and once with an override; `Main`.
    assert_eq!(runs(&edited)?, (1, 2, 7));
    assert_eq!(runs(&edited)?, (0, 0, 0));
    edited[file].1.insert_str(0, "// a remark\n\n");
    assert_eq!(runs(&edited)?, (1, 2, 0));
    // A declaration at the end of a file: its text and those that import it are read again, no instance is.
    edited[file].1.push_str("\nmodule Another() {}\n");
    assert_eq!(runs(&edited)?, (1, 2, 0));
    // The world of this test numbers its files by path, that of a project as they come; so this one comes last.
    // A file that one block imports: the new file, the block and `Main`; only what stands below the import moved.
    edited[file].1.insert_str(0, "use ./window::Fresh\n");
    edited.push(("window.zap".to_owned(), "module Fresh() {}\n".to_owned()));
    let (parsed, units, fragments) = runs(&edited)?;
    assert_eq!((parsed, units), (2, 3));
    assert!(fragments <= 3, "{fragments} fragments");
    Ok(())
}

/// A file that a module two levels down names appears and goes, and what the build says follows it.
fn read_files() -> Result<(), Failed> {
    let source = "use std::geometry::*\nlet kept = step(\"y.step\")\n\
        module Inner() { let body = step(\"x.step\") }\nmodule Outer() { let i = Inner()\nlet k = kept }\n\
        module Other() {}\nmodule Main() { let o = Outer()\nlet x = Other() }\n";
    let text = |p: &str, t: &str| (p.to_owned(), t.to_owned());
    let none = vec![text("case.zap", source)];
    let mut one = none.clone();
    one.push(text("x.step", "1"));
    let mut both = one.clone();
    both.push(text("y.step", "1"));
    let mut other = both.clone();
    other[1].1 = "2".to_owned();
    // Every module at first; then what is above the call; then what reads the constant; from memory; again above it.
    for (files, runs) in [
        (&none, 4),
        (&one, 3),
        (&both, 2),
        (&none, 0),
        (&both, 0),
        (&other, 3),
    ] {
        let before = incr::counts().fragments;
        compare(files, "case.zap")?;
        assert_eq!(incr::counts().fragments - before, runs);
    }
    Ok(())
}
fn main() {
    let args = Arguments::from_args();
    let (files, _) = discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus"));
    assert!(!files.is_empty(), "no corpus files");
    let mut trials = vec![
        Trial::test("reuse", reuse),
        Trial::test("read_files", read_files),
        Trial::test("carried", carried),
        Trial::test("tracks_carried", tracks_carried),
        Trial::test("styles_carried", styles_carried),
    ];
    for (seed, file) in (1..).zip(files) {
        trials.push(Trial::test(format!("corpus::{}", file.stem()), move || {
            corpus(&file, seed)
        }));
    }
    let shapes = [(1, 1, 1), (3, 2, 2), (6, 4, 1)];
    for (seed, (blocks, files, channels)) in (100..).zip(shapes) {
        let shape = Shape {
            blocks,
            files,
            channels,
        };
        trials.push(Trial::test(
            format!("design::{blocks}x{files}x{channels}"),
            move || design(shape, 24, seed),
        ));
    }
    trials.push(Trial::test("design::routed", || {
        let design = routed(&Shape {
            blocks: 2,
            files: 1,
            channels: 1,
        });
        walk(design.files, design.root, 24, &mut Random(200))
    }));
    libtest_mimic::run(&args, trials).exit();
}
