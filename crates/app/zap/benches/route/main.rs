//! `cargo bench -p zap --bench route [-- DRAGS] [BOARD] [TOOL]`: the time of one pointer move of the
//! interactive router on the sensor node and on the generated 500-net board
//!, for all tools or those whose name holds TOOL. The budget is 16 ms at
//! the 95th percentile, on one thread; the exit code says whether every tool keeps it.

use std::io::Write;
use std::process::ExitCode;

use zap_solvers::route::interactive::tune::Shape;

mod boards;
mod drags;

const BUDGET_MS: f64 = 16.0;

fn main() -> ExitCode {
    let (mut drags, mut names) = (100, Vec::new());
    // Cargo passes `--bench`.
    for arg in std::env::args().skip(1).filter(|a| !a.starts_with("--")) {
        match arg.parse() {
            Ok(n) => drags = n,
            Err(_) => names.push(arg),
        }
    }
    let mut out = std::io::stdout().lock();
    match report(drags, &names, &mut out) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(_) => ExitCode::from(2),
    }
}

fn load() -> String {
    std::fs::read_to_string("/proc/loadavg").map_or_else(|_| "unknown".to_owned(), |t| t.trim().to_owned())
}

fn report(count: usize, names: &[String], out: &mut dyn Write) -> std::io::Result<bool> {
    let mut kept = true;
    writeln!(out, "load before: {}", load())?;
    let all = ["sensor-node", "reference"];
    let (boards, tools): (Vec<_>, Vec<_>) = names.iter().map(String::as_str).partition(|n| all.contains(n));
    for name in all {
        if !boards.is_empty() && !boards.contains(&name) {
            continue;
        }
        let bench = if name == "reference" {
            Some(boards::reference())
        } else {
            boards::sensor_node()
        };
        let Some(bench) = bench else {
            writeln!(out, "sensor-node: cannot be read")?;
            kept = false;
            continue;
        };
        writeln!(out, "\n{}: {}", bench.name, bench.summary)?;
        writeln!(
            out,
            "{:<34}{:>7}{:>9}{:>9}{:>9}{:>9}{:>10}   reached/short/blocked, fell back, pushed",
            "tool", "moves", "p50 ms", "p95 ms", "p99 ms", "max ms", "commit"
        )?;
        let shapes = [
            ("tune trombone", Shape::Trombone),
            ("tune accordion", Shape::Accordion),
            ("tune sawtooth", Shape::Sawtooth),
        ];
        for (name, shape) in shapes {
            if !tools.is_empty() && !tools.iter().any(|t| name.contains(t)) {
                continue;
            }
            let (tally, met) = drags::tune(&bench, shape, 10);
            let p95 = tally.percentile(95);
            kept &= p95 <= BUDGET_MS;
            writeln!(
                out,
                "{name:<34}{:>7}{:>9.3}{p95:>9.3}{:>9.3}{:>9.3}{:>10}   {met} met",
                tally.times.len(),
                tally.percentile(50),
                tally.percentile(99),
                tally.percentile(100),
                "-"
            )?;
        }
        let random = drags::TOOLS.map(|(name, tool)| (name.to_owned(), drags::Aim::Random, tool));
        let toward = [
            ("to a pad", drags::Aim::Pad),
            ("in a channel", drags::Aim::Channel),
        ];
        let toward = toward
            .into_iter()
            .flat_map(|(place, aim)| drags::NEW.map(|(name, tool)| (format!("{name}, {place}"), aim, tool)));
        for (name, aim, tool) in random.into_iter().chain(toward) {
            if !tools.is_empty() && !tools.iter().any(|t| name.contains(t)) {
                continue;
            }
            let mut tally = drags::Tally::default();
            let mut commits = drags::Tally::default();
            drags::run(&bench, aim, tool, count, |m| {
                tally.add(&m);
                if tally.times.len() % 60 == 0 {
                    let start = std::time::Instant::now();
                    let _ = m.world.commit(&bench.rules, &m.outcome);
                    commits.times.push(start.elapsed());
                }
            });
            let p95 = tally.percentile(95);
            kept &= p95 <= BUDGET_MS;
            writeln!(
                out,
                "{name:<34}{:>7}{:>9.3}{p95:>9.3}{:>9.3}{:>9.3}{:>10.1}   {}/{}/{}, {}, {}",
                tally.times.len(),
                tally.percentile(50),
                tally.percentile(99),
                tally.percentile(100),
                commits.percentile(95),
                tally.reached,
                tally.short,
                tally.blocked,
                tally.fell_back,
                tally.pushed
            )?;
        }
    }
    writeln!(out, "\nload after: {}", load())?;
    Ok(kept)
}
