//! `zs-eval`: how well the datasheet extractors read, measured on the hand-checked gold set and on
//! silver labels from CAD libraries (`docs/parts/17-model-v2.typ`, "Extraction is measured on data it was not
//! tuned on"). What the sets are and how they are compared: `data/eval/README.md`.

mod bench;
mod calibrate;
mod collect;
mod docs;
mod eval;
mod gather;
mod judge;
mod label;
mod net;
mod props;
mod report;
mod split;
mod truth;
mod upstream;
mod values;

use clap::{Parser, Subcommand};
use docs::{Cache, Document, read_lines};
use eval::{Case, Run, Truth};
use judge::Judgements;
use split::{Split, stable};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use zs_extract::GoldEntry;

/// The documents are not there: nothing was measured, which is neither a pass nor a failure.
const SKIPPED: u8 = 3;
const CALIBRATION: &str = "# Calibration\n\n\
Written by `zs-eval calibrate --write`. Fitted on `dev` with the labels as they are, so an answer that has the \
sheet's word where the label has another counts as wrong here. Every confidence below comes from a model that did \
not see the part's manufacturer (ten folds). What the extractors were told: the part number (`mpn`), also the pin \
count (`count`), also the package (`package`).\n";
/// A dead link must not switch the gate off; more documents missing than this would move the numbers.
const MAX_MISSING_PERCENT: usize = 2;

#[derive(Parser)]
#[command(about = "Measure the datasheet extractors against the gold and the silver set")]
struct Cli {
    /// The repository.
    #[arg(long, global = true, default_value_os_t = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../parts"))]
    root: PathBuf,
    /// Documents worked on at once.
    #[arg(long, global = true, default_value_t = 6)]
    jobs: usize,
    /// Recorded distributor answers (`zs loop --record`): the value labels. Read only.
    #[arg(long, global = true, default_value_os_t = docs::cache_root().join("replay/poc"))]
    replay: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Bring the documents of the manifest into the cache.
    Fetch {
        #[arg(long, default_value_os_t = share().join("store"))]
        store: PathBuf,
        /// Ask the URLs of the gold documents again and report those that serve something else now.
        #[arg(long)]
        verify: bool,
    },
    /// Compare with the accepted numbers. Exit 1 when one dropped, 3 when the documents are missing.
    Check,
    /// Measure and print.
    Run {
        #[arg(long)]
        json: bool,
        /// Rewrite data/eval/RESULTS.md.
        #[arg(long)]
        write: bool,
    },
    /// What went wrong in gold and dev. Held-out misses are never shown.
    Misses {
        #[arg(long, default_value = "count")]
        run: String,
        #[arg(long)]
        metric: Option<String>,
        /// This many silver misses in hash order, not judged yet.
        #[arg(long)]
        sample: Option<usize>,
    },
    /// Fit the confidence of pin tables, packages and pitches on dev.
    Calibrate {
        /// Rewrite data/extract/confidence.toml and data/eval/CALIBRATION.md.
        #[arg(long)]
        write: bool,
        /// Every answer with its confidence, facts and whether it is right.
        #[arg(long)]
        list: bool,
    },
    /// What the extractors see and say for one gold or dev document.
    Dump {
        id: String,
        #[arg(long)]
        page: Option<u32>,
        #[arg(long, default_value = "count")]
        run: String,
    },
    /// Download more datasheets for the silver set and rewrite the manifest and the labels.
    Collect {
        #[arg(long, default_value_os_t = share().join("upstream"))]
        upstream: PathBuf,
        #[arg(long, default_value_t = 60)]
        per_manufacturer: usize,
        #[arg(long, default_value_t = 1500)]
        total: usize,
        /// Only these manufacturers (slugs, comma separated).
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        #[arg(long, default_value_t = 1000)]
        max_pages: usize,
    },
    /// Rebuild the manifest and the labels from the libraries, without any download.
    Label {
        #[arg(long, default_value_os_t = share().join("upstream"))]
        upstream: PathBuf,
    },
    /// Readers, extractors and checkers side by side: run, rescore, report.
    Method {
        #[command(subcommand)]
        cmd: bench::Cmd,
    },
    /// The documents of the large training set: search, sort, choose, report.
    Gather {
        #[command(subcommand)]
        cmd: gather::Cmd,
    },
    /// The hand-made labels of real datasheets: select, pack, validate, compare, merge.
    Truth {
        #[command(subcommand)]
        cmd: truth::Cmd,
    },
}

fn share() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(".local/share/zapsourcing")
}

struct Repo {
    root: PathBuf,
    cache: Cache,
    /// The recorded distributor answers, or why there are no value labels.
    values: Result<Vec<(Document, values::Stated)>, String>,
}

impl Repo {
    fn eval(&self, file: &str) -> PathBuf {
        self.root.join("data/eval").join(file)
    }

    fn documents(&self) -> Result<Vec<Document>, String> {
        read_lines(&self.eval("documents.jsonl"))
    }

    fn gold(&self) -> Result<Vec<GoldEntry>, String> {
        let dir = self.root.join("data/gold");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        files.sort();
        files.iter().map(|f| zs_extract::load_gold(f)).collect()
    }

    fn judgements(&self) -> Result<Judgements, String> {
        Judgements::load(&self.eval("judgements.toml"))
    }

    fn cases(&self) -> Result<Vec<Case>, String> {
        let cases = eval::cases(
            self.documents()?,
            self.gold()?,
            read_lines(&self.eval("silver.jsonl"))?,
            self.values.clone().unwrap_or_default(),
        )?;
        let judged = self.judgements()?;
        let outside = judged.outside(|id| {
            // Without the recorded answers these parts are unknown, not held out.
            self.values.is_err() && id.starts_with("jlcpcb:")
                || cases.iter().any(|c| c.id() == id && c.split == Split::Dev)
        });
        if !outside.is_empty() {
            return Err(format!(
                "judgements on parts that are not in dev: {}",
                outside.join(", ")
            ));
        }
        Ok(cases)
    }

    /// The cases whose document is cached, or why nothing can be measured.
    fn cached(&self) -> Result<Result<Vec<Case>, String>, String> {
        let hint = "run `zs-eval fetch`";
        if !self.cache.exists() {
            return Ok(Err(format!("no document cache; {hint}")));
        }
        let cases = self.cases()?;
        let all = cases.len();
        let (have, missing): (Vec<Case>, Vec<Case>) =
            cases.into_iter().partition(|c| self.cache.has(&c.doc.sha256));
        if missing.iter().any(|c| c.set() == "gold") || missing.len() * 100 > all * MAX_MISSING_PERCENT {
            return Ok(Err(format!(
                "{} of {all} documents are not cached; {hint}",
                missing.len()
            )));
        }
        if !missing.is_empty() {
            eprintln!("{} of {all} documents are not cached and left out", missing.len());
        }
        Ok(Ok(have))
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut cache = Cache::new(docs::cache_root());
    let values = values::load(&cli.replay, &mut cache);
    let repo = Repo {
        root: cli.root.clone(),
        cache,
        values,
    };
    match run(&cli, &repo) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("zs-eval: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli, repo: &Repo) -> Result<u8, String> {
    let jobs = cli.jobs.max(1);
    match &cli.cmd {
        Cmd::Fetch { verify: true, .. } => {
            let mut docs = repo.documents()?;
            docs.retain(|d| d.part.starts_with("gold:"));
            let changed = collect::verify(&docs, jobs);
            for (part, why) in &changed {
                println!("{part}: {why}");
            }
            println!(
                "{} of {} gold URLs serve the same document",
                docs.len() - changed.len(),
                docs.len()
            );
            Ok(0)
        }
        Cmd::Fetch { store, .. } => fetch(repo, store, jobs),
        Cmd::Collect {
            upstream,
            per_manufacturer,
            total,
            only,
            max_pages,
        } => {
            let limits = collect::Limits {
                per_manufacturer: *per_manufacturer,
                total: *total,
                jobs,
                max_pages: *max_pages,
            };

            let candidates = candidates(repo, upstream)?;
            let mut wanted = candidates.clone();
            wanted.retain(|c| only.is_empty() || only.contains(&c.silver.manufacturer));
            let attempts = collect::collect(wanted, &repo.cache, &limits)?;
            label(repo, candidates, &attempts)
        }
        Cmd::Label { upstream } => {
            let attempts = read_lines(&repo.cache.attempts())?;
            label(repo, candidates(repo, upstream)?, &attempts)
        }
        Cmd::Dump { id, page, run } => dump(repo, id, *page, run),
        Cmd::Truth { .. } | Cmd::Method { .. } | Cmd::Gather { .. } => {
            let context = truth::Context {
                root: &repo.root,
                cache: &repo.cache,
                documents: repo.documents()?,
                gold: repo.gold()?,
                jobs,
            };
            match &cli.cmd {
                Cmd::Method { cmd } => bench::run(cmd, &context),
                Cmd::Truth { cmd } => truth::run(cmd, &context),
                Cmd::Gather { cmd } => gather::run(cmd, &context),
                _ => unreachable!("matched above"),
            }
        }
        Cmd::Calibrate { write, list } => calibrated(repo, *write, *list, jobs),
        Cmd::Check | Cmd::Run { .. } | Cmd::Misses { .. } => {
            let cases = match repo.cached()? {
                Ok(c) => c,
                Err(why) => {
                    eprintln!("zs-eval: SKIPPED, nothing measured: {why}");
                    return Ok(SKIPPED);
                }
            };
            let judged = repo.judgements()?;
            if let Err(e) = &repo.values {
                eprintln!("zs-eval: no value labels: {e}");
            }
            let path = repo.eval("thresholds.toml");
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut thresholds: report::Thresholds =
                toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            let started = Instant::now();
            let mut results = eval::run(&repo.cache, &cases, &judged, jobs);
            if let Ok(labels) = &repo.values {
                results.distributor_against_gold = {
                    let gold: Vec<_> = cases
                        .iter()
                        .filter_map(|c| match &c.truth {
                            Truth::Gold(g) => Some((c.doc.clone(), (**g).clone())),
                            _ => None,
                        })
                        .collect();
                    values::against_gold(labels, &gold)
                };
            }
            let seconds = started.elapsed().as_secs_f64();
            for f in &results.failed {
                eprintln!("not measured: {f}");
            }
            match &cli.cmd {
                Cmd::Check => {
                    if repo.values.is_err() {
                        thresholds.ratchet.retain(|set, _| !set.starts_with("values_"));
                    }
                    let low = report::check(&results, &thresholds.ratchet);
                    for (what, want, got) in report::goals(&results, &thresholds.goal) {
                        let got = got.map_or("not measured".into(), |g| format!("{g:.1} %"));
                        println!("goal {what}: {got} of {want} %");
                    }
                    for l in &low {
                        println!("DROPPED {l}");
                    }
                    println!(
                        "{} documents in {seconds:.1} s, {} numbers below their threshold",
                        cases.len(),
                        low.len()
                    );
                    Ok(match (low.is_empty(), &repo.values) {
                        (false, _) => 1,
                        (true, Err(_)) => {
                            eprintln!("zs-eval: SKIPPED the value labels, the rest is met");
                            SKIPPED
                        }
                        (true, Ok(_)) => 0,
                    })
                }
                Cmd::Misses { run, metric, sample } => {
                    misses(&results, &judged, run, metric.as_deref(), *sample);
                    Ok(0)
                }
                Cmd::Run { json, write } => {
                    let path = repo.eval("RESULTS.md");
                    let notes = std::fs::read_to_string(&path)
                        .ok()
                        .and_then(|t| t.find(report::NOTES).map(|i| t[i..].to_owned()))
                        .unwrap_or_else(|| format!("{}\n", report::NOTES));
                    let downloads = std::fs::read_to_string(repo.eval("downloads.json"))
                        .ok()
                        .and_then(|t| serde_json::from_str(&t).ok());
                    let md = report::markdown(
                        &results,
                        &judged,
                        downloads.as_ref(),
                        seconds,
                        jobs,
                        &report::goals(&results, &thresholds.goal),
                        &notes,
                    );
                    if *write {
                        std::fs::write(&path, &md).map_err(|e| e.to_string())?;
                    }
                    if *json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&results).map_err(|e| e.to_string())?
                        );
                    } else if !write {
                        println!("{md}");
                    }
                    Ok(0)
                }
                _ => unreachable!("handled above"),
            }
        }
    }
}

fn candidates(repo: &Repo, upstream: &Path) -> Result<Vec<upstream::Candidate>, String> {
    let hosts = upstream::Hosts::load(&repo.eval("manufacturers.toml"))?;
    let mut out = upstream::kicad(upstream, &hosts);
    out.extend(upstream::librepcb(upstream, &hosts));
    if out.is_empty() {
        return Err(format!("no library parts under {}", upstream.display()));
    }
    let makers: std::collections::BTreeSet<&str> =
        out.iter().map(|c| c.silver.manufacturer.as_str()).collect();
    eprintln!("{} library parts of {} manufacturers", out.len(), makers.len());
    Ok(out)
}

/// The gold rows keep their hash: it is the document the entry was checked against.
fn label(
    repo: &Repo,
    candidates: Vec<upstream::Candidate>,
    attempts: &[collect::Attempt],
) -> Result<u8, String> {
    let by_id: BTreeMap<_, _> = candidates
        .into_iter()
        .map(|c| (c.silver.id.clone(), c.silver))
        .collect();
    let mut docs: Vec<Document> = Vec::new();
    for d in repo.documents()? {
        if d.part.starts_with("gold:") {
            docs.push(if repo.cache.has(&d.sha256) {
                collect::document(&repo.cache, &d.sha256, &d.url, &d.manufacturer, &d.part)?
            } else {
                d
            });
        }
    }
    let (silver, labels) = collect::manifest(attempts, &by_id, &repo.cache)?;
    eprintln!("{} gold and {} silver documents", docs.len(), silver.len());
    docs.extend(silver);
    collect::save(&repo.root, &docs, &labels)?;
    let report = collect::report(attempts);
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    std::fs::write(repo.eval("downloads.json"), text + "\n").map_err(|e| e.to_string())?;
    Ok(0)
}

fn fetch(repo: &Repo, store: &Path, jobs: usize) -> Result<u8, String> {
    let docs = repo.documents()?;
    let failed = collect::restore(&docs, &repo.cache, store, jobs);
    for (part, why) in &failed {
        println!("{part}: {why}");
    }
    println!("{} of {} documents cached", docs.len() - failed.len(), docs.len());
    Ok(u8::from(!failed.is_empty()))
}

fn misses(
    results: &eval::Results,
    judged: &Judgements,
    run: &str,
    metric: Option<&str>,
    sample: Option<usize>,
) {
    let mut list: Vec<&eval::Miss> = results
        .misses
        .get(run)
        .map(|m| m.iter().collect())
        .unwrap_or_default();
    list.retain(|m| metric.is_none_or(|x| x == m.metric));
    if let Some(n) = sample {
        let what = |m: &eval::Miss| m.property.clone().unwrap_or(m.metric.to_owned());
        list.retain(|m| {
            !m.id.starts_with("gold:")
                && !judged
                    .judgement
                    .iter()
                    .any(|j| j.id == m.id && (j.metric == what(m) || j.metric == "all"))
        });
        list.sort_by_key(|m| stable(&format!("sample|{}|{}", what(m), m.id)));
        list.truncate(n);
    }
    for m in list {
        println!("{} {} [{}] {}", m.id, m.metric, m.class, m.detail);
    }
}

fn calibrated(repo: &Repo, write: bool, list: bool, jobs: usize) -> Result<u8, String> {
    let cases = repo.cached()??;
    let functional = judge::Functional::load(&repo.eval("functional.toml"))?;
    let examples = calibrate::examples(&repo.cache, &cases, &repo.judgements()?, &functional, jobs);
    let mut models = zs_extract::confidence::Models::new();
    let mut md = String::from(CALIBRATION);
    for (answer, list_of) in &examples {
        let f = calibrate::calibrate(list_of);
        md.push_str(&format!("\n{}", calibrate::describe(answer, &f)));
        if list {
            for (p, e) in &f.unseen {
                println!(
                    "{answer} {} {} {p:.3} {} {:?}",
                    e.run.name(),
                    e.id,
                    e.right,
                    e.facts
                );
            }
        }
        models.insert((*answer).to_owned(), f.model);
    }
    let known = &functional.same;
    md.push_str(&format!(
        "\n{} answers of the pin extractors in dev have the sheet's word where the label has another \
         (`functional.toml`), {} of them seen on the page, the rest compared with the text.\n",
        known.len(),
        known.iter().filter(|s| s.seen == judge::Seen::Pdf).count()
    ));
    if write {
        let to = |p: &Path, t: &str| std::fs::write(p, t).map_err(|e| format!("{}: {e}", p.display()));
        to(
            &repo.root.join("data/extract/confidence.toml"),
            &calibrate::write(&models)?,
        )?;
        to(&repo.eval("CALIBRATION.md"), &md)?;
    } else if !list {
        println!("{md}\n{}", calibrate::write(&models)?);
    }
    Ok(0)
}

fn dump(repo: &Repo, id: &str, page: Option<u32>, run: &str) -> Result<u8, String> {
    let cases = repo.cases()?;
    let case = cases
        .iter()
        .find(|c| c.id() == id)
        .ok_or_else(|| format!("no document for {id}"))?;
    if case.split == Split::HeldOut {
        return Err(format!("{id} is held out: only its numbers are shown"));
    }
    let run = eval::RUNS
        .into_iter()
        .find(|r| r.name() == run)
        .unwrap_or(Run::Count);
    let mut doc = repo.cache.text(&case.doc.sha256)?;
    let got = eval::extract(&repo.cache, &case.doc.sha256, &mut doc, &case.hint(run));
    println!("{}", zs_extract::debug_dump(&doc, page));
    println!("# document\n{:?}", case.doc);
    println!("{}", repo.cache.pdf_path(&case.doc.sha256).display());
    if let Truth::Silver(s) = &case.truth {
        println!("# labels\n{s:?}");
    }
    if let Truth::Values(s) = &case.truth {
        println!("# labels");
        for (p, v, c) in &s.values {
            println!("{p} = {v} {c:?}");
        }
    }
    println!("# extracted");
    for v in &got.values {
        println!("{} = {} (p. {}) {}", v.property, v.value, v.page, v.text);
    }
    println!("# pins");
    for p in &got.pins {
        println!("{} {} (p. {})", p.number, p.name, p.page);
    }
    Ok(0)
}
