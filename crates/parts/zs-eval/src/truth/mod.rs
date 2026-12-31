//! `zs-eval truth`: the hand-made labels of real datasheets (`docs/parts/18-evaluation.typ`, packages E1 and
//! E3). Two labellers work from page images alone; this module selects the documents, packs what a
//! labeller may see, checks a label file, lists the differences of two and merges them.

mod diff;
pub mod format;
pub mod norm;
mod pack;
pub mod rights;
mod sections;
mod select;
pub mod sets;
mod targets;
#[cfg(test)]
mod tests;
mod validate;
pub mod vocab;

use crate::docs::{Cache, Document, cache_root, read_lines, write_lines};
use crate::eval;
use clap::Subcommand;
use diff::Decision;
pub use diff::{ball_grid, canonical};
use format::LabelFile;
pub use pack::{png_size, write as write_file};
pub use rights::Record;
pub use select::excluded;
use std::path::{Path, PathBuf};
pub use targets::{Ask, Asked, Case, Classes, Targets, cells, draw, toml_file};
pub use validate::{anchors, check, in_box, millimetres, stands};
use zs_extract::{GoldEntry, PageText};

const PILOT: &str = "pilot";
/// Around a cut-out, so that the neighbours of a value are seen.
const MARGIN: f64 = 14.0;

#[derive(Subcommand)]
pub enum Cmd {
    /// Check a label file against its format, itself and the document's text layer. Exit 1 on an error.
    Validate {
        file: PathBuf,
        /// The document when it is not in the cache.
        #[arg(long)]
        pdf: Option<PathBuf>,
    },
    /// Draw the documents of a set and say why each was chosen. Exit 1 when a target is missing or wrong.
    Select {
        #[arg(long, conflicts_with = "set")]
        pilot: bool,
        /// A set of data/truth/strata.toml.
        #[arg(long, required_unless_present = "pilot")]
        set: Option<String>,
        /// Only list the first documents of one stratum in the order of the draw, to look at them.
        #[arg(long)]
        stratum: Option<String>,
    },
    /// What a labeller gets: target, guideline and page images.
    Pack {
        case: String,
        /// Every case of a set instead; `case` is the set's name.
        #[arg(long)]
        all: bool,
    },
    /// An enlarged cut-out of a page.
    Crop {
        case: String,
        page: u32,
        /// x0,y0,x1,y1 in PDF points from the top left.
        bbox: String,
        #[arg(long, default_value_t = pack::CROP_DPI)]
        dpi: u32,
    },
    /// Which cells of the value tables to label: give every table as `<id>:<columns>:<page>=<rows>,<page>=<rows>`.
    Cells {
        case: String,
        #[arg(required = true)]
        table: Vec<String>,
    },
    /// Every difference of two label files as a list of decisions with cut-outs, and the agreement.
    Diff {
        a: PathBuf,
        b: PathBuf,
        /// Default: ~/.cache/zapsourcing/truth/<case>/diff
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// The final file from two label files and the filled-in decisions.
    Merge {
        a: PathBuf,
        b: PathBuf,
        decisions: PathBuf,
        /// Default: data/truth/<set>/<case>.json
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Ask the hosts of a set's documents for robots.txt and reservations, and record them.
    Rights {
        #[arg(long, default_value = PILOT)]
        set: String,
    },
}

/// What the truth commands need of the repository.
pub struct Context<'a> {
    pub root: &'a Path,
    pub cache: &'a Cache,
    pub documents: Vec<Document>,
    pub gold: Vec<GoldEntry>,
    pub jobs: usize,
}

impl Context<'_> {
    fn data(&self, file: &str) -> PathBuf {
        self.root.join("data/truth").join(file)
    }

    /// Hosts whose documents go nowhere.
    pub fn paused(&self) -> Result<Vec<String>, String> {
        Ok(self.strata()?.exclude_hosts)
    }
    fn strata(&self) -> Result<select::Strata, String> {
        toml_file(&self.data("strata.toml"))
    }

    fn targets(&self) -> Result<Targets, String> {
        Targets::load(self.root, self.strata()?.set.into_keys())
    }

    fn case(&self, id: &str) -> Result<Case, String> {
        if let Some(c) = self.targets()?.get(id) {
            return Ok(c.clone());
        }
        // Only the set that has such a document: the others may not be built here.
        for set in [
            sets::CHECK,
            sets::SYNTHETIC,
            sets::HARD,
            sets::UNSEEN,
            sets::TRAIN,
        ] {
            let dir = cache_root().join("truth").join(set);
            if dir.join(format!("{id}.pdf")).exists() {
                let all = sets::cases(self.root, &cache_root(), set)?;
                if let Some(c) = all.into_iter().find(|c| c.case == id) {
                    return Ok(c);
                }
            }
        }
        Err(format!(
            "no target {id} in data/truth/<set>.toml or among the synthetic cases"
        ))
    }

    fn pdf(&self, c: &Case) -> Result<Vec<u8>, String> {
        match sets::pdf(&cache_root(), &c.case, &c.sha256) {
            Some(p) => std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display())),
            None => self.cache.pdf(&c.sha256),
        }
    }

    fn document(&self, sha: &str) -> Result<&Document, String> {
        self.documents
            .iter()
            .find(|d| d.sha256 == sha)
            .ok_or_else(|| format!("{sha} is not in data/eval/documents.jsonl"))
    }
}

pub fn run(cmd: &Cmd, x: &Context<'_>) -> Result<u8, String> {
    match cmd {
        Cmd::Validate { file, pdf } => validated(x, file, pdf.as_deref()),
        Cmd::Select { set, stratum, .. } => selected(x, set.as_deref().unwrap_or(PILOT), stratum.as_deref()),
        Cmd::Pack { case, all } => {
            let cases = if !*all {
                vec![x.case(case)?]
            } else if x.data(&format!("{case}.toml")).exists() {
                toml_file::<Targets>(&x.data(&format!("{case}.toml")))?.case
            } else {
                sets::cases(x.root, &cache_root(), case)?
            };
            let classes = Classes::load(x.root)?;
            for c in &cases {
                let asked = classes.asked(&c.class)?;
                let url = x.documents.iter().find(|d| d.sha256 == c.sha256);
                let url = url.map(|d| d.url.as_str());
                let pdf = x.pdf(c)?;
                let p = pack::pack(x.root, &cache_root(), &pdf, c, url, asked)?;
                println!(
                    "{}: {} pages, {:.1} MB, up to {} x {} pixels, {}",
                    c.case,
                    p.pages,
                    p.bytes as f64 / 1e6,
                    p.size.0,
                    p.size.1,
                    p.dir.display()
                );
            }
            Ok(0)
        }
        Cmd::Crop {
            case,
            page,
            bbox,
            dpi,
        } => {
            let c = x.case(case)?;
            let b = pack::parse_box(bbox)?;
            let png = pack::crop(&x.pdf(&c)?, *page, b, 0.0, *dpi)?;
            let name = format!(
                "crops/{page:03}_{:.0}_{:.0}_{:.0}_{:.0}_{dpi}.png",
                b[0], b[1], b[2], b[3]
            );
            let path = pack::dir(&cache_root(), case).join(name);
            pack::write(&path, &png)?;
            let (w, h) = pack::png_size(&png).unwrap_or_default();
            println!(
                "{} ({w} x {h} pixels; point = {} + pixel * {:.4}, {} + pixel * {:.4})",
                path.display(),
                b[0],
                72.0 / f64::from(*dpi),
                b[1],
                72.0 / f64::from(*dpi)
            );
            Ok(0)
        }
        Cmd::Cells { case, table } => {
            for name in sections::draw_of(case, table)? {
                println!("{name}");
            }
            Ok(0)
        }
        Cmd::Diff { a, b, out } => differences(x, a, b, out.as_deref()),
        Cmd::Merge { a, b, decisions, out } => {
            let (a, b) = (LabelFile::load(a)?, LabelFile::load(b)?);
            let text =
                std::fs::read_to_string(decisions).map_err(|e| format!("{}: {e}", decisions.display()))?;
            let list: Vec<Decision> =
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", decisions.display()))?;
            let merged = diff::merge(&a, &b, &list)?;
            let path = match out {
                Some(p) => p.clone(),
                None => x.data(&format!("{}/{}.json", set_of(x, &a.case)?, a.case)),
            };
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
            merged.save(&path)?;
            println!("{}", path.display());
            validated(x, &path, None)
        }
        Cmd::Rights { set } => rights_of(x, set),
    }
}

fn set_of(x: &Context<'_>, case: &str) -> Result<String, String> {
    for set in x.strata()?.set.into_keys() {
        let path = x.data(&format!("{set}.toml"));
        if path.exists() && toml_file::<Targets>(&path)?.get(case).is_some() {
            return Ok(set);
        }
    }
    Err(format!("{case} is in no set; say where to with --out"))
}

fn validated(x: &Context<'_>, file: &Path, pdf: Option<&Path>) -> Result<u8, String> {
    let label = LabelFile::load(file)?;
    let sha = &label.document.sha256;
    let own = sets::pdf(&cache_root(), &label.case, sha);
    let bytes = match pdf.or(own.as_deref()) {
        Some(p) => std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?,
        None => x.cache.pdf(sha)?,
    };
    if zs_model::Hash::of(&bytes).hex() != sha {
        return Err(format!("{}: not the document of the labels", file.display()));
    }
    let doc: PageText = zs_extract::text_pages(&bytes)?;
    let targets = x.targets()?;
    let classes = Classes::load(x.root)?;
    let case = match targets.get(&label.case) {
        Some(c) => Some((c, classes.asked(&c.class)?)),
        None => None,
    };
    let mut r = validate::check_drawn(&label, &doc, case, &|page, b| {
        zs_extract::has_ink(&bytes, page, b.map(|x| x as f32)).unwrap_or(false)
    });
    if case.is_none()
        && let Some(class) = &label.class
    {
        validate::quantities(&label, classes.asked(class)?, &mut r);
    }
    for e in &r.errors {
        println!("ERROR {e}");
    }
    for n in &r.notes {
        println!("note  {n}");
    }
    println!(
        "{}: {} errors, {} notes",
        label.case,
        r.errors.len(),
        r.notes.len()
    );
    Ok(u8::from(!r.errors.is_empty()))
}

fn selected(x: &Context<'_>, name: &str, stratum: Option<&str>) -> Result<u8, String> {
    let strata = x.strata()?;
    let set = strata
        .set
        .get(name)
        .ok_or_else(|| format!("strata.toml has no set {name}"))?;
    let rejected: select::Rejected = toml_file(&x.data("rejected.toml"))?;
    let silver = read_lines(&x.root.join("data/eval/silver.jsonl"))?;
    // The parts of the value labels are supplier data and all from paused hosts: never drawn.
    let cases = eval::cases(x.documents.clone(), x.gold.clone(), silver, Vec::new())?;
    let eligible = select::eligible(cases, set, &strata.exclude_hosts, &rejected);
    let mut all = select::candidates(x.cache, &eligible, x.jobs)?;
    toml_file::<select::Corrected>(&x.data("corrected.toml"))?.apply(&mut all);
    println!("{} documents may be drawn for {name}", all.len());
    for r in &rejected.document {
        println!("passed over {}: {}", r.part, r.reason);
    }
    if let Some(s) = stratum {
        let quota = set
            .quota
            .iter()
            .find(|q| q.name == s)
            .ok_or_else(|| format!("{name} has no stratum {s:?}"))?;
        select::order(set, &mut all);
        for c in all.iter().filter(|c| quota.meets(c)).take(20) {
            println!(
                "{} {} {} ({} pages) {:?} {:?}",
                c.doc.sha256, c.doc.manufacturer, c.doc.part, c.doc.pages, c.part, c.pins
            );
        }
        return Ok(0);
    }
    let draw = select::draw(set, all);
    let targets = x.targets()?;
    let mut open = 0;
    for d in &draw.drawn {
        let c = &d.candidate;
        println!(
            "\n{} {} ({} pages)\n  why: {}{}\n  {:?}, pins {:?}, {} packages and {} base numbers in the ordering table\n  {}",
            c.doc.manufacturer,
            c.doc.part,
            c.doc.pages,
            d.quota.as_deref().unwrap_or("fills the set"),
            if d.also.is_empty() {
                String::new()
            } else {
                format!("; also {}", d.also.join(", "))
            },
            c.part,
            c.pins,
            c.packages,
            c.bases,
            x.cache.pdf_path(&c.doc.sha256).display(),
        );
        match targets.case.iter().find(|t| t.sha256 == c.doc.sha256) {
            None => {
                open += 1;
                println!("  NO TARGET in data/truth/{name}.toml");
            }
            Some(t) => {
                let there = t.quoted_on_page(&x.cache.text(&t.sha256)?);
                open += usize::from(!there);
                println!(
                    "  target {}: {} in {} ({} terminals), page {}: {:?}{}",
                    t.case,
                    t.target.part,
                    t.target.package_as_printed,
                    t.target.terminals,
                    t.page,
                    t.text,
                    if there { "" } else { " NOT ON THAT PAGE" }
                );
                t.sample()?;
            }
        }
    }
    println!();
    for (q, have, want) in &draw.short {
        println!("SHORT {q}: {have} of {want}");
    }
    println!(
        "{} drawn, {open} without a target, {} strata short",
        draw.drawn.len(),
        draw.short.len()
    );
    Ok(u8::from(open > 0 || !draw.short.is_empty()))
}

fn differences(x: &Context<'_>, a: &Path, b: &Path, out: Option<&Path>) -> Result<u8, String> {
    let (a, b) = (LabelFile::load(a)?, LabelFile::load(b)?);
    let (mut list, agreement) = diff::diff(&a, &b)?;
    let dir = out.map_or_else(
        || pack::dir(&cache_root(), &a.case).join("diff"),
        Path::to_path_buf,
    );
    // A crop or a decision of an earlier run would pass for one of this run.
    let file = dir.join("decisions.json");
    if file.exists() {
        return Err(format!(
            "{} exists and may hold decisions; move it or use --out",
            file.display()
        ));
    }
    let pdf = x.cache.pdf(&a.document.sha256);
    if let Err(e) = &pdf {
        eprintln!("no cut-outs: {e}");
    }
    for (i, d) in list.iter_mut().enumerate() {
        for (name, side) in [("a", &mut d.a), ("b", &mut d.b)] {
            if let (Some(s), Ok(pdf)) = (side, &pdf)
                && let (Some(page), Some(bbox)) = (s.page, s.bbox)
            {
                let file = format!("{:03}-{name}.png", i + 1);
                pack::write(
                    &dir.join(&file),
                    &pack::crop(pdf, page, bbox, MARGIN, pack::CROP_DPI)?,
                )?;
                s.crop = Some(file);
            }
        }
    }
    let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())? + "\n";
    pack::write(&file, text.as_bytes())?;
    for d in &list {
        println!("{}", d.field);
    }
    println!();
    let (mut same, mut all) = (0, 0);
    for (kind, (ok, n)) in &agreement {
        println!(
            "{kind:<36} {ok:>4} of {n:>4}  {:>5.1} %",
            crate::report::percent((*ok, *n))
        );
        same += ok;
        all += n;
    }
    println!(
        "{:<36} {same:>4} of {all:>4}  {:>5.1} %\n{} decisions: {}",
        "all",
        crate::report::percent((same, all)),
        list.len(),
        file.display()
    );
    Ok(0)
}

fn rights_of(x: &Context<'_>, set: &str) -> Result<u8, String> {
    let hosts = x.strata()?.exclude_hosts;
    let cases = toml_file::<Targets>(&x.data(&format!("{set}.toml")))?.case;
    let net = crate::net::Polite::default();
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let path = x.data("rights.jsonl");
    let mut all: Vec<rights::Record> = if path.exists() {
        read_lines(&path)?
    } else {
        Vec::new()
    };
    let mut reserved = 0;
    for c in &cases {
        let doc = x.document(&c.sha256)?;
        if select::excluded(&doc.url, &hosts) {
            return Err(format!("{}: {} is a paused host", c.case, doc.url));
        }
        let r = rights::record(&net, x.cache, &c.case, &c.sha256, &doc.url, &today)?;
        println!(
            "{}: robots.txt {}, HTTP {:?}, tdmrep {}, kept from {:?}, reservations {:?}",
            r.case, r.robots, r.status, r.tdmrep, r.robots_ai_agents_disallowed, r.reservations
        );
        reserved += usize::from(r.reserved());
        all.retain(|o| o.sha256 != r.sha256);
        all.push(r);
    }
    all.sort_by(|a, b| a.case.cmp(&b.case));
    write_lines(&path, &all)?;
    println!(
        "{} records, {reserved} documents with a reservation: put those into rejected.toml",
        cases.len()
    );
    Ok(u8::from(reserved > 0))
}
