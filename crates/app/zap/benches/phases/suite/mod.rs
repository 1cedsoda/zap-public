//! The performance baseline `zap-bench` (`cargo bench -p zap --bench phases`). Native only.
//!
//! Takes synthetic projects of a given size ([`zap_test::designs`]), runs every phase of the pipeline on
//! them separately under a wall clock ([`run`]) and reports median, minimum and maximum per phase as a
//! table or JSON ([`report`]).
//!
//! Output goes to the given writers (`write!`), never through `print!`, as in `zap::cli`.

pub mod error;
pub mod report;
pub mod run;

use std::io::Write;

use inception::Inceptioned;

use error::BenchError;
use run::{Size, measure};

const HELP: &str = "\
zap-bench: wall-clock baseline of every ZapDesigner phase on synthetic projects

usage: cargo bench -p zap --bench phases -- [--size NAME]... [--blocks N [--files M]] [--repeat K] [--json]

  --size NAME   small (~50 instances), medium (~500), large (~5000), or all; repeatable or
                comma-separated (default: all)
  --blocks N    also measure a custom project of N blocks (49 instances each) ...
  --files M     ... spread over M block modules (default: N / 7, at least 1)
  --repeat K    repetitions per size (default: 5); median, min and max are over these
  --lang        only the queries of the language: check, build, land patterns and drawings
  --json        one JSON object instead of the table
  --write DIR   write each size's project to DIR/<size>/ (zap.toml, src/) instead of measuring, to open it
                in `zap edit` or zap-desktop (the edit-to-screen measurement)
  --help        this text

`cargo bench` builds with optimizations: debug timings mean nothing.
";

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub sizes: Vec<Size>,
    pub repeat: usize,
    pub json: bool,
    pub help: bool,
    /// Only the queries of the language.
    pub lang: bool,
    /// Write the projects here instead of measuring.
    pub write: Option<String>,
}

impl Args {
    /// Parses the arguments after the program name.
    pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Args, BenchError> {
        let mut names: Vec<String> = Vec::new();
        let mut blocks: Option<usize> = None;
        let mut files: Option<usize> = None;
        let mut repeat = 5;
        let mut json = false;
        let mut help = false;
        let mut lang = false;
        let mut write = None;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let (flag, inline) = match arg.split_once('=') {
                Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
                _ => (arg.clone(), None),
            };
            let mut value = || {
                inline
                    .clone()
                    .or_else(|| args.next())
                    .ok_or_else(|| BenchError::args(format!("{flag} needs a value")))
            };
            match flag.as_str() {
                "--size" => names.extend(value()?.split(',').map(str::to_owned)),
                "--blocks" => blocks = Some(number(&flag, &value()?)?),
                "--files" => files = Some(number(&flag, &value()?)?),
                "--repeat" => repeat = number(&flag, &value()?)?.max(1),
                "--json" => json = true,
                "--lang" => lang = true,
                // `cargo bench` adds it.
                "--bench" => {}
                "--write" => write = Some(value()?),
                "--help" | "-h" => help = true,
                _ => return Err(BenchError::args(arg)),
            }
        }
        let mut sizes = Vec::new();
        if names.is_empty() && blocks.is_none() {
            names.push("all".to_owned());
        }
        for name in names {
            match name.as_str() {
                "all" => sizes.extend([Size::small(), Size::medium(), Size::large()]),
                other => sizes.push(Size::named(other).ok_or_else(|| BenchError::args(other.to_owned()))?),
            }
        }
        match (blocks, files) {
            (Some(n), m) => sizes.push(Size::custom(n, m.unwrap_or(n / 7))),
            (None, Some(_)) => return Err(BenchError::args("--files needs --blocks".to_owned())),
            (None, None) => {}
        }
        Ok(Args {
            sizes,
            repeat,
            json,
            help,
            lang,
            write,
        })
    }
}

fn number(flag: &str, text: &str) -> Result<usize, BenchError> {
    text.parse()
        .map_err(|_| BenchError::args(format!("{flag} {text}: not a number")))
}

/// Runs the benchmark for `args` (without the program name) and returns the exit code: 0 measured
/// without errors, 1 some phase reported errors, 2 the run could not happen.
pub fn main_with<I: IntoIterator<Item = String>>(args: I, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match run_cli(args, out, err) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "zap-bench: {error}");
            2
        }
    }
}

fn run_cli<I: IntoIterator<Item = String>>(
    args: I,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, BenchError> {
    let io = |e: std::io::Error| BenchError::io(Inceptioned::new(e));
    let args = Args::parse(args)?;
    if args.help {
        out.write_all(HELP.as_bytes()).map_err(io)?;
        return Ok(0);
    }
    if let Some(dir) = &args.write {
        for size in &args.sizes {
            let project = zap_test::designs::blocks(&size.shape);
            let base = std::path::Path::new(dir).join(&size.name);
            let file = |path: std::path::PathBuf, text: &str| -> Result<(), BenchError> {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(io)?;
                }
                std::fs::write(&path, text).map_err(io)
            };
            file(
                base.join("zap.toml"),
                &format!("[package]\nname = \"bench-{}\"\n", size.name),
            )?;
            for (path, text) in &project.files {
                file(base.join("src").join(path), text)?;
            }
            writeln!(err, "wrote {} ({} files)", base.display(), project.files.len()).map_err(io)?;
        }
        return Ok(0);
    }
    let mut measurements = Vec::new();
    for size in &args.sizes {
        writeln!(
            err,
            "measuring {} ({} blocks, ~{} instances), {} repetition(s)",
            size.name,
            size.shape.blocks,
            size.shape.instances(),
            args.repeat
        )
        .map_err(io)?;
        measurements.push(measure(size, args.repeat, args.lang)?);
    }
    let text = if args.json {
        report::json(&measurements)
    } else {
        report::table(&measurements)
    };
    out.write_all(text.as_bytes()).map_err(io)?;
    Ok(u8::from(measurements.iter().any(|m| !m.errors.is_empty())))
}
