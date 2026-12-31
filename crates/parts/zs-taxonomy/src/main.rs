//! The proofs of docs/parts/21-taxonomy.typ and the work on mappings. Reads the schemas from the cache, writes only where
//! it is told to.

use clap::{Parser, Subcommand};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use zs_taxonomy::ask::{Section, questions_of_class};
use zs_taxonomy::facet::{Choice, facets};
use zs_taxonomy::mapping::{Mapping, Relation, Units};
use zs_taxonomy::part::Part;
use zs_taxonomy::propose::{Distinct, distinct, pieces, propose, rules};
use zs_taxonomy::schema::{Schema, SetAside};
use zs_taxonomy::traits::Library;
use zs_taxonomy::view::{Cell, View, classes_against, describe, view};
use zs_taxonomy::{Error, data_dir, etim, kicad};

#[derive(Parser)]
struct Cli {
    /// Shows the ten categories set aside. Only for the proof itself, after the traits are written.
    #[arg(long, global = true)]
    with_set_aside: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Checks all data and prints its size.
    Load,
    /// Writes the certain proposals as rules and the doubtful ones as a table for review.
    Propose { rules: PathBuf, review: PathBuf },
    /// Draws rules to check by hand.
    Sample {
        count: usize,
        seed: String,
        /// From the classes no rule was written for or looked at, proposed on the spot.
        #[arg(long)]
        unseen: bool,
    },
    /// Shares of schemas that found a place.
    Coverage {
        /// Every class of ETIM, with what is proposed for the classes no rule names.
        #[arg(long)]
        all: bool,
    },
    /// How many features remain when names are compared without their axes.
    Distinct,
    /// The questions for a category, or for all beside the hand-written `asks`.
    Ask { category: Option<String> },
    /// Every example in our words and in each other schema.
    Views { examples: PathBuf },
    /// Filters over some examples.
    Facets { parts: Vec<PathBuf> },
    /// Classes of ETIM whose name matches, with their features and where they lead.
    Show { name: String },
    /// The five classes of ETIM set aside, before and after the data added for them. Needs `--with-set-aside`.
    SetAside,
    /// Notices for the schemas in use.
    Notices,
}

struct World {
    lib: Library,
    units: Units,
    etim: Schema,
    etim_map: Mapping,
    others: Vec<(Schema, Mapping)>,
}

impl World {
    fn load(with_set_aside: bool) -> Result<World, Error> {
        let data = data_dir();
        let lib = Library::load(&data.join("traits"))?;
        let mut schema = etim::load(&data.join("schemas/etim.toml"), &etim::dir())?;
        if !with_set_aside {
            schema = schema.without(&SetAside::load()?.of("etim"));
        }
        let mut etim_map = Mapping::load(&lib, &schema, &data.join("mappings/etim.toml"))?;
        let proposed = data.join("mappings/etim-proposed.toml");
        if proposed.exists() {
            etim_map.extend(Mapping::load(&lib, &schema, &proposed)?);
        }
        let mut others = Vec::new();
        for id in ["zs", "kicad", "customer"] {
            let head = data.join(format!("schemas/{id}.toml"));
            let s = if id == "kicad" {
                kicad::load(&head, &kicad::dir())?
            } else {
                Schema::load(&head)?
            };
            let m = Mapping::load(&lib, &s, &data.join(format!("mappings/{id}.toml")))?;
            others.push((s, m));
        }
        Ok(World {
            lib,
            units: Units::load()?,
            etim: schema,
            etim_map,
            others,
        })
    }

    fn other(&self, id: &str) -> &(Schema, Mapping) {
        self.others
            .iter()
            .find(|(s, _)| s.id == id)
            .expect("loaded above")
    }

    /// The classes of ETIM this proof covers: electronics and hardware, which are the ones a rule names.
    fn scope(&self) -> BTreeSet<String> {
        self.etim_map.classes().map(|(id, _)| id.clone()).collect()
    }
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Error> {
    let cli = Cli::parse();
    let mut w = World::load(cli.with_set_aside)?;
    match cli.command {
        Command::Load => load(&w),
        Command::Propose { rules, review } => write_proposals(&w, &rules, &review)?,
        Command::Sample { count, seed, unseen } => sample(&mut w, count, &seed, unseen)?,
        Command::Coverage { all } => coverage(&mut w, all)?,
        Command::Distinct => print_distinct(&w),
        Command::Ask { category } => ask(&w, category.as_deref())?,
        Command::Views { examples } => views(&w, &examples)?,
        Command::Facets { parts } => {
            let parts: Vec<Part> = parts
                .iter()
                .map(|p| Part::load(&w.lib, p))
                .collect::<Result<_, _>>()?;
            for f in facets(&w.lib, &parts.iter().collect::<Vec<_>>()) {
                let choice = match f.choice {
                    Choice::Between(a, b) => format!("{a} to {b}"),
                    Choice::Words(w) => w.into_iter().collect::<Vec<_>>().join(" | "),
                };
                println!("{} ({} of {}): {choice}", f.param, f.stated, parts.len());
            }
        }
        Command::Show { name } => show(&w, &name),
        Command::SetAside => set_aside(&mut w)?,
        Command::Notices => {
            let mut records = vec![&w.etim.terms];
            records.extend(w.others.iter().map(|(s, _)| &s.terms));
            print!("{}", zs_terms::notices(&records));
        }
    }
    Ok(())
}

fn load(w: &World) {
    let params: usize = w.lib.iter().map(|(_, t)| t.params.len()).sum();
    let roles: usize = w.lib.iter().map(|(_, t)| t.roles.len()).sum();
    println!("{} traits, {params} parameters, {roles} roles", w.lib.len());
    for (s, m) in std::iter::once((&w.etim, &w.etim_map)).chain(w.others.iter().map(|(s, m)| (s, m))) {
        println!(
            "{} {}: {} classes, {} features, {} classes and {} features mapped",
            s.id,
            s.version,
            s.classes.len(),
            s.features.len(),
            m.classes().count(),
            m.features.len()
        );
    }
}

fn write_proposals(w: &World, to: &PathBuf, review: &PathBuf) -> Result<(), Error> {
    #[derive(serde::Serialize)]
    struct File {
        schema: String,
        version: String,
        feature: Vec<zs_taxonomy::mapping::FeatureRule>,
    }
    let by_hand = Mapping::load(&w.lib, &w.etim, &data_dir().join("mappings/etim.toml"))?;
    let proposals = propose(&w.lib, &pieces()?, &w.etim, &by_hand, &w.units, &w.scope());
    let certain = rules(&proposals);
    println!("{} proposals, {} rules", proposals.len(), certain.len());
    let head = "# Written by `zs-taxonomy propose`; corrections go into etim.toml, which goes before this file. Contains\n\
                # information from the ETIM classification model (ODC-By 1.0, see schemas/etim.toml).\n";
    let body = toml::to_string(&File {
        schema: w.etim.id.clone(),
        version: w.etim.version.clone(),
        feature: certain,
    })
    .map_err(|e| Error::Data(e.to_string()))?;
    let write =
        |path: &PathBuf, text: String| std::fs::write(path, text).map_err(|e| Error::Io(path.clone(), e));
    write(to, format!("{head}{body}"))?;
    let mut table = String::from("feature\tname\tunit\tproposed\trelation\tclasses\tdoubts\n");
    let mut doubtful: Vec<_> = proposals.iter().filter(|p| !p.doubts.is_empty()).collect();
    doubtful.sort_by_key(|p| std::cmp::Reverse(p.classes.len()));
    for p in &doubtful {
        let doubts: Vec<&str> = p.doubts.iter().map(String::as_str).collect();
        let _ = writeln!(
            table,
            "{}\t{}\t{}\t{}\t{:?}\t{}\t{}",
            p.feature,
            p.name,
            p.unit.as_deref().unwrap_or_default(),
            p.to,
            p.relation,
            p.classes.len(),
            doubts.join("; ")
        );
    }
    println!("{} for review", doubtful.len());
    write(review, table)
}

/// Every use of a rule in a class is one mapping: `Rated voltage` can be right for a fuse and wrong for a socket.
fn uses(
    w: &World,
    classes: &BTreeSet<String>,
) -> Vec<(String, String, Option<String>, zs_taxonomy::mapping::FeatureRule)> {
    let mut out = Vec::new();
    for id in classes {
        for slot in &w.etim.classes[id].slots {
            if let Some(r) = w.etim_map.slot(&w.lib, &w.units, id, slot)
                && r.relation != Relation::Unmapped
            {
                out.push((id.clone(), slot.feature.clone(), slot.unit.clone(), r.clone()));
            }
        }
    }
    out
}

fn sample(w: &mut World, count: usize, seed: &str, unseen: bool) -> Result<(), Error> {
    use sha2::{Digest, Sha256};
    // One use per rule, drawn by hash; a rule used in a hundred classes is still one statement to check.
    let mut seen = BTreeSet::new();
    let mut classes = w.scope();
    if unseen {
        classes = w
            .etim
            .classes
            .keys()
            .filter(|c| !classes.contains(*c))
            .cloned()
            .collect();
        let by_hand = Mapping::load(&w.lib, &w.etim, &data_dir().join("mappings/etim.toml"))?;
        let found = propose(&w.lib, &pieces()?, &w.etim, &by_hand, &w.units, &classes);
        w.etim_map.features = rules(&found);
    }
    let mut all = uses(w, &classes);
    all.retain(|(_, _, _, r)| r.why.starts_with("proposed"));
    all.sort_by_key(|(c, f, _, _)| hex::encode(Sha256::digest(format!("{seed}|{c}|{f}"))));
    println!("class\tfeature\tunit\tto\trelation\tbasis\tposition\twhen");
    for (c, f, unit, r) in all
        .into_iter()
        .filter(|(_, f, _, r)| seen.insert((f.clone(), r.to.clone())))
        .take(count)
    {
        println!(
            "{}\t{} {}\t{}\t{}{}\t{:?}\t{}\t{}\t{:?}",
            w.etim.classes[&c].name,
            f,
            w.etim.feature(&f),
            unit.unwrap_or_default(),
            r.to.unwrap_or_default(),
            r.on.map_or(String::new(), |p| format!(" of the {p}")),
            r.relation,
            r.basis.map_or("-", zs_taxonomy::axes::Basis::name),
            r.position
                .map_or("-".to_owned(), |p| format!("{p:?}").to_lowercase()),
            r.when
        );
    }
    Ok(())
}

fn coverage(w: &mut World, all: bool) -> Result<(), Error> {
    let mut scope = w.scope();
    if all {
        let rest = w
            .etim
            .classes
            .keys()
            .filter(|c| !scope.contains(*c))
            .cloned()
            .collect();
        let found = propose(&w.lib, &pieces()?, &w.etim, &w.etim_map, &w.units, &rest);
        w.etim_map.features.extend(rules(&found));
        scope.extend(rest);
    }
    let mut by: BTreeMap<Relation, usize> = BTreeMap::new();
    let (mut pairs, mut none) = (0, 0);
    let mut distinct: BTreeMap<&str, bool> = BTreeMap::new();
    let mut classes: Vec<(f64, &str)> = Vec::new();
    for id in &scope {
        let c = &w.etim.classes[id];
        let mut hit = 0;
        for slot in &c.slots {
            pairs += 1;
            let r = w.etim_map.slot(&w.lib, &w.units, id, slot).map(|r| r.relation);
            let there = r.is_some_and(|r| r != Relation::Unmapped);
            hit += usize::from(there);
            *distinct.entry(&slot.feature).or_default() |= there;
            match r {
                Some(r) => *by.entry(r).or_default() += 1,
                None => none += 1,
            }
        }
        if !c.slots.is_empty() {
            classes.push((hit as f64 / c.slots.len() as f64, &c.name));
        }
    }
    let share = |a: usize, b: usize| 100.0 * a as f64 / b as f64;
    println!(
        "ETIM classes in scope: {} of {}",
        scope.len(),
        w.etim.classes.len()
    );
    println!("pairs of class and feature: {pairs}");
    for (r, n) in &by {
        println!("  {r:?}: {n} ({:.1} %)", share(*n, pairs));
    }
    println!("  no rule: {none} ({:.1} %)", share(none, pairs));
    let known = distinct.values().filter(|x| **x).count();
    println!(
        "features: {known} of {} ({:.1} %)",
        distinct.len(),
        share(known, distinct.len())
    );
    classes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mid = classes[classes.len() / 2].0;
    println!("a class in the middle: {:.0} % of its features", 100.0 * mid);
    let (zs, m) = w.other("zs");
    println!(
        "our categories with a combination: {} of {}",
        m.classes().count(),
        zs.classes.len()
    );
    let (k, m) = w.other("kicad");
    println!("KiCad libraries: {} of {}", m.classes().count(), k.classes.len());
    Ok(())
}

fn set_aside(w: &mut World) -> Result<(), Error> {
    let ids = SetAside::load()?.of("etim");
    let count = |w: &World, id: &String| {
        w.etim.classes[id]
            .slots
            .iter()
            .filter(|s| {
                w.etim_map
                    .slot(&w.lib, &w.units, id, s)
                    .is_some_and(|r| r.relation != Relation::Unmapped)
            })
            .count()
    };
    let missing = || Error::Data("run it with --with-set-aside".into());
    if !ids.iter().all(|id| w.etim.classes.contains_key(id)) {
        return Err(missing());
    }
    let before: Vec<usize> = ids.iter().map(|id| count(w, id)).collect();
    let data = data_dir().join("mappings/etim-set-aside.toml");
    let mut by_hand = Mapping::load(&w.lib, &w.etim, &data)?;
    let found = propose(&w.lib, &pieces()?, &w.etim, &by_hand, &w.units, &ids);
    std::mem::swap(&mut w.etim_map, &mut by_hand);
    w.etim_map.extend(by_hand);
    let mut certain = rules(&found);
    // What is learnt from five classes says nothing about the others.
    for r in &mut certain {
        if r.class.is_empty() {
            r.class = ids.iter().cloned().collect();
        }
    }
    w.etim_map.features.extend(certain);
    let (mut all, mut old, mut new) = (0, 0, 0);
    for (id, before) in ids.iter().zip(before) {
        let c = &w.etim.classes[id];
        let after = count(w, id);
        println!(
            "{}: {} features, {before} before, {after} after",
            c.name,
            c.slots.len()
        );
        for s in &c.slots {
            if w.etim_map.slot(&w.lib, &w.units, id, s).is_none() {
                println!("  open: {}", w.etim.feature(&s.feature));
            }
        }
        all += c.slots.len();
        old += before;
        new += after;
    }
    println!("{all} features, {old} before, {new} after");
    Ok(())
}
fn print_distinct(w: &World) {
    let all: BTreeSet<String> = w.etim.classes.keys().cloned().collect();
    for (name, classes) in [("all of ETIM", &all), ("electronics and hardware", &w.scope())] {
        for numeric in [false, true] {
            let Distinct {
                features,
                names,
                split,
                bare,
            } = distinct(&w.etim, &w.units, classes, numeric);
            let less = |n: usize| 100.0 * (features - n) as f64 / features as f64;
            println!(
                "{name}{}: {features} features; {names} by name and dimension (-{:.1} %); {split} without position \
                 and basis (-{:.1} %); {bare} without conditions too (-{:.1} %)",
                if numeric { ", numbers only" } else { "" },
                less(names),
                less(split),
                less(bare)
            );
        }
    }
}

fn ask(w: &World, category: Option<&str>) -> Result<(), Error> {
    let (schema, map) = w.other("zs");
    if let Some(c) = category {
        let Some(combination) = map.class(c) else {
            return Err(Error::Data(format!("no combination for {c}")));
        };
        let q = questions_of_class(&w.lib, combination);
        for any in &q.which {
            println!("which: {}", any.join(" or "));
        }
        for r in &q.roles {
            println!("terminals: {}{}", r.role, if r.needed { "" } else { " (if any)" });
        }
        for a in &q.params {
            println!("{} {}: {}", a.param, a.basis.name(), a.positions.join(", "));
        }
        return Ok(());
    }
    #[derive(serde::Deserialize)]
    struct Row {
        asks: Vec<String>,
    }
    let path = data_dir().join("../truth/taxonomy.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| Error::Io(path.clone(), e))?;
    let hand: BTreeMap<String, BTreeMap<String, Row>> =
        toml::from_str(&text).map_err(|e| Error::Toml(path, Box::new(e)))?;
    let (mut same, mut total) = (0, 0);
    for (c, row) in hand.values().flatten() {
        let Some(combination) = map.class(c) else {
            println!("{c}: no combination");
            continue;
        };
        let mine = questions_of_class(&w.lib, combination).sections(&w.lib);
        let theirs: BTreeSet<Section> = row
            .asks
            .iter()
            .filter_map(|a| match a.as_str() {
                "pins" => Some(Section::Pins),
                "ratings" => Some(Section::Ratings),
                "table" => Some(Section::Table),
                "mechanical" => Some(Section::Mechanical),
                _ => None,
            })
            .collect();
        for s in [
            Section::Pins,
            Section::Ratings,
            Section::Table,
            Section::Mechanical,
        ] {
            total += 1;
            same += usize::from(mine.contains(&s) == theirs.contains(&s));
        }
        if mine != theirs {
            let more: Vec<_> = mine.difference(&theirs).collect();
            let less: Vec<_> = theirs.difference(&mine).collect();
            println!("{c}: more {more:?}, less {less:?}");
        }
    }
    println!(
        "{same} of {total} sections as written by hand; {} categories",
        schema.classes.len()
    );
    Ok(())
}

fn print_view(v: &View, name: &str) {
    println!("  {} {} ({name}):", v.schema, v.class);
    for r in &v.rows {
        let cell = match &r.cell {
            Cell::Number(x) => x.to_string(),
            Cell::Range(a, b) => {
                let end = |x: &Option<f64>| x.map_or("…".to_owned(), |x| x.to_string());
                format!("{} … {}", end(a), end(b))
            }
            Cell::Word { text, .. } => text.clone(),
            Cell::Flag(f) => if *f { "yes" } else { "no" }.to_owned(),
        };
        println!(
            "    {} = {cell} {} [{:?}]",
            r.name,
            r.unit.as_deref().unwrap_or_default(),
            r.relation
        );
    }
    println!(
        "    not filled: {} mapped, {} unmapped",
        v.empty.len(),
        v.unmapped.len()
    );
    let whole = v.lost.iter().filter(|l| l.whole).count();
    println!("    lost: {whole} statements, {} in part", v.lost.len() - whole);
    for l in &v.lost {
        println!(
            "      {} {}: {}",
            if l.whole { "-" } else { "~" },
            l.statement,
            l.what
        );
    }
}

fn views(w: &World, dir: &std::path::Path) -> Result<(), Error> {
    let (mut kept, mut partly, mut gone, mut placed, mut open) = (0, 0, 0, 0, 0);
    for path in zs_taxonomy::files(dir, "toml")? {
        let part = Part::load(&w.lib, &path)?;
        println!(
            "\n== {} ({})",
            part.title,
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        for n in part
            .nodes
            .iter()
            .filter(|n| !n.traits.is_empty() && n.kind.is_none())
        {
            let traits: Vec<String> = n
                .traits
                .iter()
                .map(|(t, roles)| {
                    let roles: Vec<String> = roles
                        .iter()
                        .map(|(r, b)| format!("{r}={}", b.join("+")))
                        .collect();
                    if roles.is_empty() {
                        t.clone()
                    } else {
                        format!("{t}({})", roles.join(", "))
                    }
                })
                .collect();
            println!("  {:?} {}: {}", n.level, n.id, traits.join(", "));
        }
        for s in &part.statements {
            println!("  {}", describe(s));
        }
        placed += part.statements.len();
        open += part.open.len();
        for o in &part.open {
            println!("  open: {}: {}", o.name, o.text);
        }
        for f in part.check(&w.lib) {
            println!("  {f}");
        }
        let find = |schema: &str, class: &str| {
            let m = if schema == "etim" {
                &w.etim_map
            } else {
                &w.others.iter().find(|(s, _)| s.id == schema)?.1
            };
            m.class(class).cloned()
        };
        for c in classes_against(&w.lib, &part, &find) {
            println!("  classes: {c}");
        }
        let traits = part.traits(&w.lib);
        for (s, m) in &w.others {
            println!("  fits in {}: {}", s.id, m.fitting(&traits).join(", "));
        }
        for c in &part.classes {
            let (s, m) = if c.schema == "etim" {
                (&w.etim, &w.etim_map)
            } else {
                let (s, m) = w.other(&c.schema);
                (s, m)
            };
            // A schema without features has only the class to show.
            if s.classes.get(&c.class).is_none_or(|c| c.slots.is_empty()) {
                continue;
            }
            if let Some(v) = view(&w.lib, &w.units, &part, s, m, &c.class) {
                print_view(&v, &s.classes[&c.class].name);
                if c.schema == "etim" {
                    let whole = v.lost.iter().filter(|l| l.whole).count();
                    let part_lost = v.lost.len() - whole;
                    let stated = part.statements.len() + part.open.len();
                    gone += whole;
                    partly += part_lost;
                    kept += stated - v.lost.len();
                }
            }
        }
    }
    println!("\nstatements with a place in traits: {placed}, open: {open}");
    println!("to ETIM and back: {kept} whole, {partly} in part, {gone} lost");
    Ok(())
}

fn show(w: &World, name: &str) {
    let name = name.to_lowercase();
    for (id, c) in &w.etim.classes {
        if !c.name.to_lowercase().contains(&name) && *id != name.to_uppercase() {
            continue;
        }
        println!(
            "{id} {} ({})",
            c.name,
            w.etim.groups.get(&c.group).map_or("", String::as_str)
        );
        let traits: Vec<&str> = w.etim_map.traits(&w.lib, &w.etim, id).into_iter().collect();
        println!("  traits: {}", traits.join(", "));
        for s in &c.slots {
            let to = w
                .etim_map
                .slot(&w.lib, &w.units, id, s)
                .map_or("-".to_owned(), |r| {
                    format!(
                        "{:?} {}",
                        r.relation,
                        r.to.as_deref().or(r.formula.as_deref()).unwrap_or("-")
                    )
                });
            let values: Vec<&str> = s
                .values
                .iter()
                .take(6)
                .filter_map(|v| w.etim.values.get(v))
                .map(String::as_str)
                .collect();
            println!(
                "  {} {} [{}] {:?} -> {to} {}",
                s.feature,
                w.etim.feature(&s.feature),
                s.unit.as_deref().unwrap_or_default(),
                s.form,
                values.join(" | ")
            );
        }
    }
}
