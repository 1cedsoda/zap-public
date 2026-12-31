//! `zs loop`: where the loop's homes, replay sets and baselines lie, and what its exit codes mean. The loop
//! itself is `zs-loop`.

use clap::Args;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use zs_connect::replay::{Manifest, ReplaySet, Unanswered};
use zs_engine::Engine;
use zs_loop::{Accepted, Metrics, Rules};

/// Could not run at all, as opposed to 1: ran and found a regression.
const BROKEN: u8 = 2;

#[derive(Args)]
pub struct LoopArgs {
    /// Serve recorded source answers from DIR (default: ~/.cache/zapsourcing/replay/poc). The home is then
    /// a fresh one below tmp/loop unless --home names another.
    #[arg(long, value_name = "DIR", num_args = 0..=1)]
    replay: Option<Option<PathBuf>>,
    /// Ask the live sources for what the replay set lacks, add it, and write the set's manifest.
    #[arg(long, requires = "replay")]
    record: bool,
    /// With --record: take documents from a copy of a store instead of downloading them. The store is
    /// opened for writing, so never name the live one.
    #[arg(long, value_name = "HOME", requires = "record")]
    from: Option<PathBuf>,
    /// Compare with FILE (default: data/loop/baseline.json); exit 1 on a regression. The tolerances, the
    /// accepted changes and the replay manifest lie next to it.
    #[arg(long, value_name = "FILE", num_args = 0..=1)]
    baseline: Option<Option<PathBuf>>,
    /// Make this run the baseline.
    #[arg(long)]
    write_baseline: bool,
}

pub fn main(args: LoopArgs, home: Option<PathBuf>, json: bool) -> ExitCode {
    match run(args, home, json) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("zs loop: {e}");
            ExitCode::from(BROKEN)
        }
    }
}

fn replay_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"))
        .join("zapsourcing/replay/poc")
}

fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// A set that differs from the committed manifest makes every difference to the baseline meaningless.
fn check_manifest(set: &ReplaySet, path: &Path) -> Result<(), String> {
    let want: Manifest = read_json(path)?;
    let have = set.manifest()?;
    if want == have {
        return Ok(());
    }
    let missing = want
        .answers
        .iter()
        .filter(|(k, v)| have.answers.get(*k) != Some(v))
        .count();
    let extra = have
        .answers
        .keys()
        .filter(|k| !want.answers.contains_key(*k))
        .count();
    Err(format!(
        "the replay set is not the one of {}: {missing} answers missing or different, {extra} more, upstream {}",
        path.display(),
        if want.upstream == have.upstream {
            "equal"
        } else {
            "different"
        }
    ))
}

fn run(args: LoopArgs, home: Option<PathBuf>, json: bool) -> Result<bool, String> {
    let baseline = args
        .baseline
        .clone()
        .flatten()
        .unwrap_or_else(|| PathBuf::from("data/loop/baseline.json"));
    let data = baseline.parent().unwrap_or(Path::new("")).to_path_buf();
    let manifest = data.join("replay.json");
    let own_home = home.is_none() && args.replay.is_some();
    let home = match home {
        Some(h) => h,
        None if own_home => PathBuf::from(format!("tmp/loop/{}", std::process::id())),
        None => zs_engine::home(),
    };
    if args.write_baseline && home.join("store").exists() {
        return Err(format!(
            "{} is not fresh; a baseline comes from an empty home",
            home.display()
        ));
    }
    let set = match args.replay {
        None => None,
        Some(dir) => {
            let dir = dir.unwrap_or_else(replay_dir);
            let set = if args.record {
                ReplaySet::create(&dir)?
            } else {
                ReplaySet::open(&dir).map_err(|e| {
                    format!(
                        "{e}; record one with `zs loop --replay {} --record`",
                        dir.display()
                    )
                })?
            };
            if !args.record && (args.baseline.is_some() || args.write_baseline) {
                check_manifest(&set, &manifest)?;
            }
            Some(set)
        }
    };
    let engine_of = || -> Result<(Engine, Unanswered), String> {
        match &set {
            None => Ok((Engine::open(&home)?, Unanswered::default())),
            Some(set) if args.record => {
                let from = args.from.clone().unwrap_or_else(zs_engine::home);
                set.record_upstream(&from.join("upstream"))?;
                if args.from.is_some() {
                    let n = zs_loop::import_store(&Engine::open(&from)?, set)?;
                    eprintln!("{n} answers taken from {}", from.display());
                }
                zs_loop::recording_engine(&home, set)
            }
            Some(set) => zs_loop::replay_engine(&home, set),
        }
    };
    let started = std::time::Instant::now();
    let (mut engine, unanswered) = engine_of()?;
    eprintln!("open: {:.1} s", started.elapsed().as_secs_f64());
    let result = zs_loop::run(&mut engine, &home.join("mirror"), &|line| eprintln!("{line}"));
    drop(engine);
    let metrics_path = if own_home {
        // Everything else in a throwaway home can be made again.
        let _ = std::fs::remove_dir_all(&home);
        PathBuf::from("tmp/loop/metrics.json")
    } else {
        home.join("metrics.json")
    };
    let metrics = result?;
    write_json(&metrics_path, &metrics)?;

    let open = unanswered.list();
    for u in &open {
        eprintln!("no answer: {u}");
    }
    if !open.is_empty() {
        let hint = if args.record {
            "run --record again"
        } else {
            "the code asks for something new; add it with --record"
        };
        return Err(format!("{} requests without an answer: {hint}", open.len()));
    }
    if args.record
        && let Some(set) = &set
    {
        write_json(&manifest, &set.manifest()?)?;
        eprintln!("manifest written to {}", manifest.display());
    }

    let comparison = match args.baseline {
        None => None,
        Some(_) => Some(zs_loop::compare(
            &read_json::<Metrics>(&baseline)?,
            &metrics,
            &Rules::load(&data.join("tolerances.toml"))?,
            &Accepted::load(&data.join("accepted.toml"))?,
        )),
    };
    if json {
        let view = serde_json::json!({ "metrics": metrics, "comparison": comparison });
        println!(
            "{}",
            serde_json::to_string_pretty(&view).map_err(|e| e.to_string())?
        );
    } else {
        print!("{}", metrics.summary());
        println!("metrics: {}", metrics_path.display());
        if let Some(c) = &comparison {
            print!("{}", c.to_text());
        }
    }
    if args.write_baseline {
        write_json(&baseline, &metrics.without_timings())?;
        eprintln!("baseline written to {}", baseline.display());
        return Ok(true);
    }
    Ok(!comparison.is_some_and(|c| c.failed()))
}
