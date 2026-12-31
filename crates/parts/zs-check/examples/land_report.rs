//! The land patterns of `std::package` against those of KiCad, outline by outline:
//! `land_report <upstream dir>`, the directory that holds `kicad-footprints`. The numbers are the largest distance between
//! the same edge of the same pad, in micrometres; the table goes to `parts/reports/lands.md`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World as _};
use zap_build::{Build, BuildOptions};
use zap_lang::project::{ProjectWorld, stdlib};
use zs_check::outline_of_footprint;
use zs_identity::{Outline, known_outlines};
use zs_ir::Footprint;

/// The box of each pad by its number, in millimetres: left, bottom, right, top.
type Lands = BTreeMap<String, [f64; 4]>;

fn grown(lands: &mut Lands, number: &str, at: (f64, f64), size: (f64, f64)) {
    let (w, h) = (size.0 / 2.0, size.1 / 2.0);
    let new = [at.0 - w, at.1 - h, at.0 + w, at.1 + h];
    let all = lands.entry(number.to_owned()).or_insert(new);
    *all = [
        all[0].min(new[0]),
        all[1].min(new[1]),
        all[2].max(new[2]),
        all[3].max(new[3]),
    ];
}

fn sides(size: (f64, f64), degrees: f64) -> (f64, f64) {
    if (degrees.rem_euclid(180.0) - 90.0).abs() < 1.0 {
        (size.1, size.0)
    } else {
        size
    }
}

fn of_ir(fp: &Footprint) -> Lands {
    let leads = fp.terminals().iter().filter(|n| n.parse::<u32>().is_ok()).count();
    let mut out = Lands::new();
    for p in fp.copper_pads().filter(|p| !p.number.is_empty()) {
        let number = if p.number == "EP" {
            (leads + 1).to_string()
        } else {
            p.number.clone()
        };
        grown(
            &mut out,
            &number,
            (p.at.x, p.at.y),
            sides((p.size.x, p.size.y), p.rotation),
        );
    }
    out
}

fn of_std(fp: &zap_geom::footprint::Footprint) -> Lands {
    let mm = |v: zap_base::num::Nm| v.0 as f64 / 1e6;
    let mut out = Lands::new();
    for p in &fp.pads {
        let size = sides((mm(p.size.0), mm(p.size.1)), p.rotation.0 as f64 / 1e6);
        grown(&mut out, &p.number, (mm(p.center.x), mm(p.center.y)), size);
    }
    out
}

/// The largest distance of an edge in the turn that fits best, in micrometres, and the pad; the numbers of the pads that
/// only one of them has where those differ.
fn apart(a: &Lands, b: &Lands) -> Result<(f64, String), String> {
    let only = |x: &Lands, y: &Lands| {
        x.keys()
            .filter(|k| !y.contains_key(*k))
            .cloned()
            .collect::<Vec<_>>()
    };
    let odd = [only(a, b), only(b, a)].concat();
    if !odd.is_empty() {
        return Err(format!("pads {}", odd.join(" ")));
    }
    let turned = |l: [f64; 4], turns: usize| (0..turns).fold(l, |[x0, y0, x1, y1], _| [-y1, x0, -y0, x1]);
    let worst = |turns| {
        let edges = a.iter().flat_map(|(n, x)| {
            let (x, y) = (turned(*x, turns), b[n]);
            (0..4).map(move |i| ((x[i] - y[i]).abs() * 1000.0, n.clone()))
        });
        edges.max_by(|x, y| x.0.total_cmp(&y.0)).unwrap_or_default()
    };
    let best = (0..4).map(worst).min_by(|x, y| x.0.total_cmp(&y.0));
    best.ok_or_else(|| "no pads".to_owned())
}

/// What `std` draws for each call with its number of pads.
fn std_lands(calls: &[(String, u32)]) -> Vec<Option<Lands>> {
    let mut main = "use std::electrical::*\nuse std::units::*\nuse std::package::*\n\n".to_owned();
    let mut body = String::new();
    for (i, (call, pads)) in calls.iter().enumerate() {
        let list = |of: &dyn Fn(u32) -> String| (1..=*pads).map(of).collect::<Vec<_>>().join(", ");
        main.push_str(&format!(
            "component P{i}(package: Package = {call}, pads: {{Pin: PadId}} = {{{}}}) {{\n{}}}\n",
            list(&|n| format!("p{n}: {n}")),
            (1..=*pads)
                .map(|n| format!("  port p{n}: Net\n"))
                .collect::<String>()
        ));
        body.push_str(&format!(
            "  let u{i} = P{i}() {{ {} }}\n",
            list(&|n| format!("p{n}: nc"))
        ));
    }
    main.push_str(&format!(
        "module Main() {{\n{body}}}\ncontext Default {{ root: Main() }}\n"
    ));
    let files = [
        ("zap.toml", "[package]\nname = \"lands\"\n".to_owned()),
        ("src/main.zap", main),
    ];
    let files = files.map(|(path, text)| (path.to_owned(), text.into_bytes()));
    let world = MemoryWorld::from_files(files).expect("a world");
    let world = Arc::new(ProjectWorld::new(world, stdlib::embedded()));
    let at = VPath::new("src/main.zap").expect("a path");
    let main = world.resolve(&Root::Project, &at).expect("the main file");
    let build = Build::new(world, main, BuildOptions::default());
    let elaborated = build.elaborated();
    for d in elaborated.diagnostics.iter().filter(|d| d.is_error()).take(5) {
        eprintln!("{}: {}", d.code.as_str(), d.message);
    }
    let of = |i: usize| {
        let part = elaborated
            .parts
            .iter()
            .find(|(path, _)| path.to_string() == format!("u{i}"));
        part.filter(|(_, p)| !p.placeholder)
            .map(|(_, p)| of_std(&p.footprint))
    };
    (0..calls.len()).map(of).collect()
}

/// KiCad's land patterns by the outline that their name and their pads both mean, the plainest name first.
fn kicad(up: &Path) -> BTreeMap<String, Vec<(String, Lands)>> {
    let mut out: BTreeMap<String, Vec<(String, Lands)>> = BTreeMap::new();
    for lib in [
        "Package_SO",
        "Package_TO_SOT_SMD",
        "Package_DFN_QFN",
        "Package_SON",
        "Package_QFP",
        "Diode_SMD",
        "Crystal",
        "Resistor_SMD",
        "Capacitor_SMD",
    ] {
        let dir = up.join(format!("kicad-footprints/{lib}.pretty"));
        for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let text = std::fs::read_to_string(file.path()).unwrap_or_default();
            let Ok(fp) = zs_target::kicad::read_footprint(&text) else {
                continue;
            };
            let special = ["HandSolder", "ThermalVias", "Clearance", "Pad1.", "TopTented"];
            if special.iter().any(|w| fp.name.contains(w)) {
                continue;
            }
            let o = outline_of_footprint(&fp, &fp.name);
            if let (Ok(g), Some(true)) = (&o.geometry, o.agrees()) {
                let form = o.name.chosen().unwrap_or(g).form();
                out.entry(form).or_default().push((fp.name.clone(), of_ir(&fp)));
            }
        }
    }
    for of in out.values_mut() {
        of.sort_by_key(|(name, _)| (name.len(), name.clone()));
    }
    out
}

fn cell(a: Option<&Lands>, b: Option<&Lands>) -> String {
    match (a, b) {
        (Some(a), Some(b)) => match apart(a, b) {
            Ok((um, pad)) if um >= 50.5 => format!("**{um:.0}** (pad {pad})"),
            Ok((um, _)) => format!("{um:.0}"),
            Err(why) => why,
        },
        _ => "–".to_owned(),
    }
}

fn main() {
    let up = std::env::args().nth(1).expect("upstream directory");
    let kicad = kicad(Path::new(&up));
    let outlines: Vec<&Outline> = known_outlines().collect();
    let drawn: Vec<_> = outlines
        .iter()
        .map(|o| zs_target::zap::drawn_by(&zs_gen::package(o)?, "R"))
        .collect();
    let calls: Vec<_> = drawn.iter().flatten().cloned().collect();
    let mut std = std_lands(&calls).into_iter();
    println!("# Land patterns of std and KiCad\n");
    println!(
        "Largest distance between the same edge of the same pad, in µm; above 50 in bold. Written by `cargo run -p zs-check --example land_report -- <upstream dir>`.\n"
    );
    println!("| Outline | std | Apart | KiCad's |\n| --- | --- | --- | --- |");
    for (o, call) in outlines.iter().zip(&drawn) {
        let ours = call.as_ref().and_then(|_| std.next().flatten());

        let theirs = kicad.get(&o.form()).and_then(|all| all.first());

        println!(
            "| {} | {} | {} | {} |",
            o.label(),
            call.as_ref().map_or("–".to_owned(), |(c, _)| format!("`{c}`")),
            cell(ours.as_ref(), theirs.map(|(_, l)| l)),
            theirs.map_or("–", |(name, _)| name)
        );
    }
}
