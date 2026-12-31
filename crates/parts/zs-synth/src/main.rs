//! `zs-synth`: the synthetic evaluation set (`docs/parts/18-evaluation.typ`, package E2).

mod build;
mod changed;
mod doc;
mod facts;
mod label;
mod layouts;
mod names;
mod package;
mod part;
mod rng;
mod train;

mod scan;
mod score;
mod typeset;
mod wear;

// The split of the evaluation itself, so that no held-out document can slip in through a second definition.
#[path = "../../zs-eval/src/split.rs"]
#[allow(dead_code)]
mod split;

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

/// Raised with every change of what a seed gives.
pub const VERSION: &str = "zs-synth 2";

#[derive(Parser)]
#[command(about = "Invented datasheets with labels by construction")]
struct Cli {
    /// The root of the repository.
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Typeset the 200 documents, prove every fact, write labels and manifest.
    Build {
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Documents; `~/.cache/zapsourcing/truth` by default.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Labels and manifest; `data/truth` of the repository by default.
        #[arg(long)]
        labels: Option<PathBuf>,
        /// Only cases whose id or layout contains this; the manifest is not written.
        #[arg(long)]
        only: Option<String>,
    },
    /// Changed copies of real pages of the `dev` split. They stay in the cache.
    Changed {
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value_t = 40)]
        count: usize,
    },
    /// Typeset the training sheets and the small set of the two reserved styles.
    Train {
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Documents, and the labels of a partial run; `~/.cache/zapsourcing/truth` by default.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Labels and manifests of a full run; `data/truth` of the repository by default.
        #[arg(long)]
        data: Option<PathBuf>,
        /// Only a case, a style, a class or a language; the manifests are not written.
        #[arg(long)]
        only: Option<String>,
        /// Only the first so many of them.
        #[arg(long)]
        count: Option<usize>,
    },
    /// The real documents that may be looked at while a layout is modelled: manufacturer, part, file.
    Dev,
    /// Run the extractors of `zs-extract` over a built set and print the score per layout.
    Score {
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        labels: Option<PathBuf>,
        /// Print what was wrong.
        #[arg(long)]
        misses: bool,
        /// The training sheets instead, by style, class, language, damage and length.
        #[arg(long)]
        train: bool,
    },
}

fn cache() -> PathBuf {
    std::env::var_os("ZS_EVAL_CACHE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CACHE_HOME").map(|d| PathBuf::from(d).join("zapsourcing")))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/zapsourcing")))
        .unwrap_or_else(|| PathBuf::from(".cache/zapsourcing"))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let truth = |o: Option<PathBuf>| o.unwrap_or_else(|| cache().join("truth"));
    let data = |o: Option<PathBuf>| o.unwrap_or_else(|| cli.repo.join("data/truth"));
    let done = match cli.command {
        Command::Build {
            seed,
            out,
            labels,
            only,
        } => build::build(seed, &truth(out), &data(labels), only.as_deref()),
        Command::Changed { seed, out, count } => {
            changed::build(seed, &cli.repo, &cache(), &truth(out), count)
        }
        Command::Train {
            seed,
            out,
            data: to,
            only,
            count,
        } => train::build(seed, &truth(out), &data(to), only.as_deref(), count),
        Command::Dev => changed::list_dev(&cli.repo, &cache()),
        Command::Score {
            out,
            labels,
            misses,
            train: true,
        } => score::run_train(&truth(out), &data(labels), misses),
        Command::Score {
            out,
            labels,
            misses,
            train: false,
        } => score::run(&truth(out), &data(labels), misses),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
