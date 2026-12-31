//! `zs-eval method`: the contestants of `docs/parts/18-evaluation.typ` side by side (package E6). `client` holds the
//! key, the limits and the kept answers, `run` the methods, `score` and `report` what they are worth.

mod answer;
mod client;
mod config;
mod newer;
mod report;
mod rules;
mod run;
mod score;
#[cfg(test)]
mod tests;

use crate::docs::{Cache, cache_root, read_lines};
use crate::truth::format::{LabelFile, Target};
use crate::truth::sets::{self, Origin};
use crate::truth::{Ask, Asked, Classes, Context, Record, Targets, excluded, toml_file, vocab};
use clap::Subcommand;
use client::{Client, Fault, Key, Limits, Mode, PARALLEL, Spent, whoami};
use config::{Config, ReaderKind};
use report::{Named, Row};
use run::{Checker, Job, Outcome, Prompts, Runner};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(clap::Args)]
pub struct What {
    /// Methods of data/eval/methods.toml, comma separated.
    #[arg(value_delimiter = ',', required = true)]
    methods: Vec<String>,
    /// A set of data/truth: `<set>.toml` with targets, or a directory with label files.
    #[arg(long)]
    set: String,
    /// Only these cases (comma separated).
    #[arg(long, value_delimiter = ',')]
    case: Vec<String>,
    /// A model of methods.toml instead of each method's own.
    #[arg(long)]
    model: Option<String>,
    /// A round of the prompts (`extract-2.md` is round 2) instead of the one in methods.toml.
    #[arg(long)]
    prompts: Option<u32>,
    /// Where report.md and report.json go. Default: ~/.cache/zapsourcing/runs/reports/<set>
    #[arg(long)]
    out: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum Cmd {
    /// The methods and models there are.
    List,
    /// Run methods on a set. Prints the plan first; kept answers are not asked for again.
    Run {
        #[command(flatten)]
        what: What,
        /// Only the plan, no call.
        #[arg(long)]
        dry_run: bool,
        /// At most this many calls, repeated ones included. No default: without it nothing starts.
        #[arg(long)]
        max_calls: Option<u64>,
        /// At most this many tokens, as <input>/<output>. No default either.
        #[arg(long, value_parser = parse_tokens)]
        max_tokens: Option<(u64, u64)>,
    },
    /// The rules the kept answers fail: what `G` would send back. Makes no call.
    Rules {
        #[command(flatten)]
        what: What,
    },
    /// Score the kept answers again. Makes no call.
    Rescore {
        #[command(flatten)]
        what: What,
    },
}

/// The documents of a run, with their labels where there are any.
type Jobs = Vec<(Job, Option<LabelFile>)>;
fn parse_tokens(s: &str) -> Result<(u64, u64), String> {
    let two = s
        .split_once('/')
        .and_then(|(i, o)| Some((i.parse().ok()?, o.parse().ok()?)));
    two.ok_or_else(|| "tokens are <input>/<output>, such as 300000/60000".into())
}

pub fn run(cmd: &Cmd, x: &Context<'_>) -> Result<u8, String> {
    let mut config = Config::load(x.root)?;
    if let Cmd::Run { what, .. } | Cmd::Rescore { what } | Cmd::Rules { what } = cmd
        && let Some(round) = what.prompts
    {
        let dir = x.root.join("data/eval/prompts");
        config.prompts(round, |p| dir.join(p).is_file());
    }
    match cmd {
        Cmd::List => {
            for (name, m) in &config.method {
                let model = config.model_of(name, None)?;
                println!("{name}  {} [{}]", m.title, model.as_deref().unwrap_or("no model"));
            }
            for (name, m) in &config.model {
                println!(
                    "{name}  {} at {}, up to {} output tokens",
                    m.id, m.endpoint, m.max_output
                );
            }
            Ok(0)
        }
        Cmd::Rules { what } => {
            let (runner, jobs) = prepare(x, &config, what, &|_, _| Ok(Mode::Offline))?;
            for (method, i, result) in each(&runner, &what.methods, &jobs)? {
                let job = &jobs[i].0;
                let name = runner.name(&method)?;
                match result {
                    Err(e) => println!("{name} {}: {e}", job.case),
                    Ok(o) => {
                        for f in rules::Rules.check(job, &o.answer) {
                            println!("{name} {}: {f}", job.case);
                        }
                    }
                }
            }
            Ok(0)
        }
        Cmd::Rescore { what } => work(x, &config, what, &|_, _| Ok(Mode::Offline), true),
        Cmd::Run {
            what,
            dry_run,
            max_calls,
            max_tokens,
        } => {
            let planned = plan(x, &config, what)?;
            if *dry_run {
                return Ok(0);
            }
            let limits = limits(planned, *max_calls, *max_tokens)?;
            let load = |base: &str, e: &config::Endpoint| {
                let e = config::Endpoint {
                    base: base.to_owned(),
                    key: e.key.clone(),
                };
                let key = Key::load(&e, &whoami()?, &|n| std::env::var(n).ok())?;
                Ok(Mode::Live { key, limits })
            };
            work(x, &config, what, &load, true)
        }
    }
}

/// A run without limits does not start, nor one that is known to pass them.
fn limits(planned: Spent, calls: Option<u64>, tokens: Option<(u64, u64)>) -> Result<Limits, String> {
    if planned.calls == 0 {
        return Ok(Limits {
            calls: 0,
            input: 0,
            output: 0,
        });
    }
    let (Some(calls), Some((input, output))) = (calls, tokens) else {
        return Err("--max-calls and --max-tokens <input>/<output> are required to make calls".into());
    };
    if planned.calls > calls || planned.input > input || planned.output > output {
        return Err("the plan passes the limits; nothing was started".into());
    }
    Ok(Limits { calls, input, output })
}

type Modes<'a> = dyn Fn(&str, &config::Endpoint) -> Result<Mode, String> + 'a;

fn plan(x: &Context<'_>, config: &Config, what: &What) -> Result<Spent, String> {
    let (runner, jobs) = prepare(x, config, what, &|_, _| Ok(Mode::Plan))?;
    each(&runner, &what.methods, &jobs)?;
    let mut all = Spent::default();
    for c in runner.clients.values() {
        let s = c.spent();
        all.calls += s.calls;
        all.input += s.input;
        all.output += s.output;
    }
    println!(
        "plan: {} calls, up to {} input and {} output tokens (estimates on the high side; a repair of an unreadable \
         answer or a repeat after a limit comes on top)",
        all.calls, all.input, all.output
    );
    Ok(all)
}

fn work(x: &Context<'_>, config: &Config, what: &What, mode: &Modes<'_>, print: bool) -> Result<u8, String> {
    let (runner, jobs) = prepare(x, config, what, mode)?;
    let done = each(&runner, &what.methods, &jobs)?;
    let runs = client::runs(&cache_root());
    let mut rows = Vec::new();
    let mut failed = 0;
    for (method, i, result) in done {
        let (job, label) = &jobs[i];
        if let Ok(o) = &result {
            let path = runner.answer_path(&runs, &method, &job.case)?;
            let json = serde_json::to_vec_pretty(o).map_err(|e| e.to_string())?;
            crate::truth::write_file(&path, &json)?;
        }
        failed += usize::from(result.is_err());
        rows.push(Row {
            method: runner.name(&method)?,
            case: job.case.clone(),
            class: job.class.clone(),
            result: result.map_err(|e| e.to_string()).map(|o| {
                let s = label.as_ref().map(|l| score::score(l, &o, &job.text));
                (o, s)
            }),
        });
    }
    let labellers = labellers(&jobs);
    let mut named = BTreeMap::new();
    for m in &what.methods {
        let family = config
            .model_of(m, what.model.as_deref())?
            .map(|k| config.model[&k].family.clone());
        named.insert(
            runner.name(m)?,
            Named {
                title: config.method(m)?.title.clone(),
                labeller_family: family
                    .as_ref()
                    .is_some_and(|f| labellers.iter().any(|l| l.contains(f.as_str()))),
                family,
            },
        );
    }
    let reports = report::build(&rows, &config.scope, &named);
    let md = report::markdown(&reports, &what.set);
    let out = what
        .out
        .clone()
        .unwrap_or_else(|| runs.join("reports").join(&what.set));
    crate::truth::write_file(&out.join("report.md"), md.as_bytes())?;
    let json = serde_json::to_vec_pretty(&reports).map_err(|e| e.to_string())?;
    crate::truth::write_file(&out.join("report.json"), &json)?;
    if print {
        println!("{md}");
    }
    for (name, c) in &runner.clients {
        let s = c.spent();
        if s.calls > 0 {
            println!(
                "{name}: {} calls, {} input and {} output tokens",
                s.calls, s.input, s.output
            );
        }
    }
    println!("{}", out.join("report.md").display());
    Ok(u8::from(failed > 0))
}

fn labellers(jobs: &Jobs) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for l in jobs.iter().filter_map(|j| j.1.as_ref()) {
        out.extend(l.provenance.labellers.iter().filter_map(|x| x.model.clone()));
        out.extend(l.provenance.decisions.iter().map(|d| d.by.clone()));
    }
    out.into_iter().map(|m| m.to_lowercase()).collect()
}

type Done = Vec<(String, usize, Result<Outcome, Fault>)>;

/// Single methods first: the combinations then find their parts' answers kept.
fn each(runner: &Runner<'_>, methods: &[String], jobs: &Jobs) -> Result<Done, String> {
    let mut phases: [Vec<(String, usize)>; 2] = Default::default();
    for m in methods {
        let combined = runner.config.method(m)?.combine.is_some();
        for i in 0..jobs.len() {
            phases[usize::from(combined)].push((m.clone(), i));
        }
    }
    let mut out = Vec::new();
    for phase in phases {
        let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
        std::thread::scope(|s| {
            for _ in 0..PARALLEL {
                s.spawn(|| {
                    while let Some((m, i)) = phase.get(next.fetch_add(1, Ordering::SeqCst)) {
                        let got = runner.run(m, &jobs[*i].0);
                        if let Err(e) = &got
                            && !matches!(e, Fault::Missing)
                        {
                            eprintln!("{m} {}: {e}", jobs[*i].0.case);
                        }
                        done.lock().expect("done").push((m.clone(), *i, got));
                    }
                });
            }
        });
        let mut part = done.into_inner().expect("done");
        part.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        out.extend(part);
    }
    Ok(out)
}

fn prepare<'a>(
    x: &Context<'_>,
    config: &'a Config,
    what: &What,
    mode: &Modes<'_>,
) -> Result<(Runner<'a>, Jobs), String> {
    // Read once per process, so the plan and the run it allows see the same files.
    let prompts: &'static Prompts = Box::leak(Box::new(Prompts::load(&x.root.join("data/eval/prompts"))?));
    let (cache, jobs) = jobs(x, what)?;
    let mut endpoints = BTreeSet::new();
    let mut sends = false;
    for m in &what.methods {
        if let Some(k) = config.model_of(m, what.model.as_deref())? {
            endpoints.insert(config.model[&k].endpoint.clone());
            let method = config.method(m)?;
            sends |= method.combine.is_some() || method.reader != Some(ReaderKind::None);
        }
    }
    if sends {
        let records: Vec<Record> = read_lines(&x.root.join("data/truth/rights.jsonl"))?;
        let (paused, origin) = (x.paused()?, Origin::load(x.root)?);
        for (j, _) in &jobs {
            may_send(&j.sha256, &origin, &records, &paused).map_err(|e| format!("{}: {e}", j.case))?;
        }
    }
    let runs = client::runs(&cache_root());
    let clients = endpoints
        .into_iter()
        .map(|name| {
            let e = &config.endpoint[&name];
            let base = std::env::var("ZS_MODEL_BASE").unwrap_or_else(|_| e.base.clone());
            let client = Client::new(&name, &base, mode(&base, e)?, runs.clone());
            Ok((name, client))
        })
        .collect::<Result<_, String>>()?;
    let runner = Runner {
        config,
        prompts,
        cache: Box::leak(Box::new(cache)),
        clients,
        model: what.model.clone(),
    };
    Ok((runner, jobs))
}

/// A document goes to a provider only with a record, and only when that holds no
/// reservation. What has no record, such as an upload, is private. An invented document is ours; a changed
/// copy is still a page of its datasheet and goes by that one's record.
fn may_send(sha: &str, origin: &Origin, records: &[Record], paused: &[String]) -> Result<(), String> {
    if origin.invented.contains(sha) {
        return Ok(());
    }
    let sha = origin.copied_from.get(sha).map_or(sha, String::as_str);
    let r = records
        .iter()
        .find(|r| r.sha256 == sha)
        .ok_or("no record in data/truth/rights.jsonl; the document is not sent")?;
    if r.reserved() {
        return Err(format!(
            "reserved ({}); the document is not sent",
            r.reservations.join(", ")
        ));
    }
    if r.robots != "allowed" {
        return Err(format!("robots.txt: {}; the document is not sent", r.robots));
    }
    if [&r.url, &r.final_url].iter().any(|u| excluded(u, paused)) {
        return Err(format!("{} is a paused source; the document is not sent", r.url));
    }
    Ok(())
}

/// The cells a method is asked for, as it is told of them.
fn cell_names(l: &LabelFile) -> Vec<String> {
    newer::asked(l)
        .iter()
        .enumerate()
        .map(|(i, c)| {
            format!(
                "{}. page {}, row {:?}, column {} {:?}",
                i + 1,
                c.table
                    .id
                    .trim_start_matches('p')
                    .split('-')
                    .next()
                    .unwrap_or_default(),
                c.table.rows[c.row].key,
                c.column + 1,
                c.table.columns[c.column].heading
            )
        })
        .collect()
}
fn jobs(x: &Context<'_>, what: &What) -> Result<(Cache, Jobs), String> {
    let mut cache = Cache::new(cache_root());
    let dir = sets::labels(x.root, &cache_root(), &what.set);
    let mut labels: BTreeMap<String, LabelFile> = BTreeMap::new();
    if dir.is_dir() {
        for p in sets::files(&dir)? {
            let l = LabelFile::load(&p)?;
            labels.insert(l.case.clone(), l);
        }
    }
    let targets = x.root.join(format!("data/truth/{}.toml", what.set));
    let classes = Classes::load(x.root)?;
    let mut out = Vec::new();
    let wanted = |case: &str| what.case.is_empty() || what.case.iter().any(|c| c == case);
    let mut push = |case: String,
                    class: String,
                    sha: String,
                    target: Target,
                    asked: Asked,
                    category: Option<String>,
                    sample,
                    label: Option<LabelFile>|
     -> Result<(), String> {
        if let Some(p) = sets::pdf(&cache_root(), &case, &sha) {
            cache.add_source(&sha, &p);
        }
        let text = cache.text(&sha)?;
        let asks = match category.as_deref() {
            Some(c) => vocab::category(c)
                .ok_or_else(|| format!("{case}: taxonomy.toml has no {c}"))?
                .asks
                .clone(),
            None => vec![Ask::Pins, Ask::Ratings],
        };
        let cells = label.as_ref().map(cell_names).unwrap_or_default();
        out.push((
            Job {
                case,
                class,
                sha256: sha,
                target,
                asked,
                asks,
                cells,
                sample,
                text,
            },
            label,
        ));
        Ok(())
    };
    if targets.exists() {
        for c in toml_file::<Targets>(&targets)?.case {
            if wanted(&c.case) {
                let asked = classes.asked(&c.class)?.clone();
                let sample = c.sample()?;
                let label = labels.remove(&c.case);
                // Results are read by category where there is one.
                let class = c.category.clone().unwrap_or(c.class);
                push(
                    c.case, class, c.sha256, c.target, asked, c.category, sample, label,
                )?;
            }
        }
    } else {
        for (case, l) in labels {
            if wanted(&case) {
                let mut asked = Asked::new();
                for r in &l.labels.ratings {
                    let bases = asked.entry(r.quantity.clone()).or_default();
                    if !bases.contains(&r.basis) {
                        bases.push(r.basis);
                    }
                }
                // A copy with another fact changed than a pin samples none: then all are asked for.
                let sample = l.labels.pins_sampled.clone().filter(|s| !s.is_empty());
                let class = sets::class(&l, &classes).unwrap_or_else(|| "unknown".into());
                let (sha, target) = (l.document.sha256.clone(), l.target.clone());
                let category = l.category.clone();
                let class = category.clone().unwrap_or(class);
                push(case, class, sha, target, asked, category, sample, Some(l))?;
            }
        }
    }
    if out.is_empty() {
        return Err(format!("no case of {} is asked for", what.set));
    }
    Ok((cache, out))
}
