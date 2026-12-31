//! Any UTF-8 text through parse, format, check, design, lowering and lints: no panic, a lossless tree,
//! an idempotent formatter, the same findings twice.
#![no_main]

use libfuzzer_sys::fuzz_target;
use zap_base::diag::FileId;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::footprint::Options;
use zap_lang::facts::lower;
use zap_lang::lint::{LintConfig, Linted, lint};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::design;
use zap_lang::query::outside::Outside;
use zap_lang::query::world::World as Values;
use zap_lang::{check, unused};
use zap_syntax::{format::format, parse};

fn run(text: &str) -> String {
    let files = MemoryWorld::builder().file("main.zap", text.to_owned());
    let world = ProjectWorld::new(files.build().expect("world"), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("main.zap").expect("path"))
        .expect("root");
    let checked = check(&world, root, &ProjectLinks::default());
    let outside = Outside {
        world: Some(&world),
        ..Outside::default()
    };
    let (design, found) = design::check_with(&checked, outside);
    let lowered = design.map(|design| {
        let w = Values::new(&checked).with_outside(outside);
        let lowered = lower(&w, &design, &Options::default(), None);
        format!("{:?}\n{:?}", lowered.diagnostics, lowered.design.netlist().nets())
    });
    let names = |file| unused::names(&checked, file).into();
    let linted = Linted {
        checked: &checked,
        names: &names,
    };
    let lints = lint(linted, root, &LintConfig::default());
    format!("{:?}\n{found:?}\n{lowered:?}\n{lints:?}", checked.diagnostics)
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    assert_eq!(parse(FileId(0), text).text(), text);
    if let Some(formatted) = format(text) {
        assert_eq!(format(&formatted).as_deref(), Some(formatted.as_str()));
    }
    assert_eq!(run(text), run(text));
});
