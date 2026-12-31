//! `zap solve`: solves what the pins leave open or what no longer fits, with least change, and writes the pin files
//! (docs 20, "Pinned results"). `--fresh` solves as if nothing had been pinned. Everything else that builds a design
//! only reads the pins.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;

use zap_base::world::MemoryWorld;
use zap_build::designate::Made;
use zap_build::pins::PinWrite;
use zap_build::{Build, Outcomes};
use zap_model::Path as DesignPath;
use zap_solvers::board::pinned::{Outcome, Solve, Wanted};
use zap_solvers::solver::{Gap, State};

use crate::cli::Env;
use crate::cli::args::{Common, SolveArgs, SolverName};
use crate::cli::attach::LockWriter;
use crate::cli::commands::{Run, open_session, report};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::{MessageFormat, Tally, write_all};
use crate::cli::supply;

/// How many changed items the summary names.
const NAMED: usize = 12;

pub fn solve(args: &SolveArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let common = Common {
        path: args.project.clone(),
        context: args.context.clone(),
        message_format: MessageFormat::Human,
        deny_warnings: false,
        trust: args.trust.clone(),
    };
    let project = project::open(env, args.project.as_deref())?;
    // Before the pins are read: nobody changes them in between.
    let writer = LockWriter::claim(&project.dir, err)?;
    let dir = project.dir.clone();
    let mut run = open_session(
        project,
        env,
        args.context.as_deref(),
        common.code(),
        writer.seat(),
    )?;
    let analysis = run.analysis();
    if Tally::of(&analysis.diagnostics).fails(false) {
        report(&analysis.sources, &analysis.diagnostics, &common, out, err)?;
        return Ok(1);
    }
    let only = known(&run, args)?;
    if args.solver == Some(SolverName::Select) {
        if supply::supply_is_missing(&run, &common, out, err)? {
            return Ok(1);
        }
        return select(&run, &writer, args, only, out, err);
    }
    let wanted = |solver: SolverName| {
        args.solver.is_none_or(|s| s == solver).then(|| Wanted {
            fresh: args.fresh,
            only: only.clone(),
        })
    };
    let solve = Solve {
        place: wanted(SolverName::Place),
        route: wanted(SolverName::Route),
        arrange: wanted(SolverName::Arrange),
        panel: wanted(SolverName::Panel),
        // Numbers may be printed on boards: they are given anew only by name.
        designators: wanted(SolverName::Designators)
            .filter(|_| !args.fresh || args.solver == Some(SolverName::Designators)),
        gap: args.gap,
        read: false,
    };
    run.build = std::sync::Arc::new(run.rebuilt(|options| options.solve = solve));
    let build = &run.build;
    if args.solver == Some(SolverName::Arrange) {
        return arrange(&run, &writer, args.only.is_empty(), out, err);
    }
    let is_of_boards = build.panel_outcome().is_some() || build.device().is_some();
    if is_of_boards && args.solver != Some(SolverName::Designators) {
        return panel(&run, &writer, args.solver, out, err);
    }
    // Who asks for the numbers does not ask for a pinned board.
    let numbers_only = args.solver == Some(SolverName::Designators);
    let (Some(pins), Some(Outcomes { place, route })) = (build.pins(), &build.layout().pinned) else {
        return Err(CliError::no_pins(dir.display().to_string()));
    };

    let mut text = String::new();
    let mut refused = false;
    for (outcome, asked) in [
        (place, matches!(args.solver, None | Some(SolverName::Place))),
        (route, matches!(args.solver, None | Some(SolverName::Route))),
    ] {
        // Placement runs by itself: routing sees where it put the parts, so what it changed is told too.
        if asked || !numbers_only && !outcome.changed.is_empty() && outcome.state == State::Solved {
            told(&mut text, &pins.subject, outcome);
        }
        refused |= asked && outcome.items > 0 && matches!(outcome.state, State::Stale | State::Provisional);
    }
    if args.solver.is_none() {
        arranged(&mut text, build, |state| state != State::Reused);
    }
    if matches!(args.solver, None | Some(SolverName::Designators)) {
        for made in &build.designators().made {
            refused |= made.items > 0 && matches!(made.state, State::Stale | State::Provisional);
            told_numbers(&mut text, made);
        }
    }
    if refused {
        text.push_str(&format!(
            "nothing written: the change class of the context `{}` keeps what is pinned\n",
            pins.user
        ));
        write_all(err, &text)?;
        return Ok(1);
    }
    let writes = match numbers_only {
        true => build.designator_writes(),
        false => build.pin_writes(),
    };
    write(&writer, &dir, &writes, &mut text)?;
    write_all(out, &text)?;
    Ok(0)
}

/// Tells of the sheets whose arrangement came about in a way that is `worth` a line; `false` if one may not change.
fn arranged(text: &mut String, build: &Build, worth: impl Fn(State) -> bool) -> bool {
    let mut free = true;
    for sheet in build.sheets() {
        let outcome = &build.arrangement(&sheet).outcome;
        free &= outcome.state != State::Stale;
        if outcome.items > 0 && worth(outcome.state) {
            let name = match sheet.is_root() {
                true => "the root sheet".to_owned(),
                false => sheet.to_string(),
            };
            told(text, &name, outcome);
        }
    }
    free
}

/// `zap solve arrange`: the symbols alone, on every sheet, or with `all` unset on those the command line names some of.
fn arrange(
    run: &Run<MemoryWorld>,
    writer: &LockWriter,
    all: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let dir = &run.project.dir;
    if run.build.pins().is_none() {
        return Err(CliError::no_pins(dir.display().to_string()));
    }
    let mut text = String::new();
    if !arranged(&mut text, &run.build, |state| all || state != State::Reused) {
        text.push_str("nothing written: the context allows no change (`allow: Frozen`)\n");
        write_all(err, &text)?;
        return Ok(1);
    }
    write(writer, dir, &run.build.arrangement_writes(), &mut text)?;
    write_all(out, &text)?;
    Ok(0)
}

/// The array of a panel and the boards on it, or the boards of a device, each of which is solved as it is alone.
fn panel(
    run: &Run<MemoryWorld>,
    writer: &LockWriter,
    solver: Option<SolverName>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let build = &run.build;
    let mut text = String::new();
    let mut refused = false;
    let mut tell = |subject: &str, outcome: &Outcome, name: SolverName| {
        let asked = solver.is_none_or(|s| s == name);
        if asked || !outcome.changed.is_empty() && outcome.state == State::Solved {
            told(&mut text, subject, outcome);
        }
        refused |= asked && outcome.items > 0 && matches!(outcome.state, State::Stale | State::Provisional);
    };
    if let Some(outcome) = build.panel_outcome() {
        tell("Panel", outcome, SolverName::Panel);
    }
    for (subject, Outcomes { place, route }) in build.board_outcomes() {
        tell(&subject, place, SolverName::Place);
        tell(&subject, route, SolverName::Route);
    }
    if refused {
        text.push_str("nothing written: the change class of the context keeps what is pinned\n");
        write_all(err, &text)?;
        return Ok(1);
    }
    write(writer, &run.project.dir, &build.pin_writes(), &mut text)?;
    write_all(out, &text)?;
    Ok(0)
}
fn write(writer: &LockWriter, dir: &Path, writes: &[PinWrite], text: &mut String) -> Result<(), CliError> {
    for write in writes {
        writer.write_at(dir, &write.path, &write.text)?;
        text.push_str(&format!("wrote {}\n", write.path));
    }
    if writes.is_empty() {
        text.push_str("the pins are as they were\n");
    }
    Ok(())
}

/// `zap solve select`: the parts alone, against the newest snapshots. `zap lock` also numbers the parts.
fn select(
    run: &Run<MemoryWorld>,
    writer: &LockWriter,
    args: &SolveArgs,
    only: BTreeSet<String>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let dir = &run.project.dir;
    let build = run.rebuilt(|options| options.solve.gap = args.gap);
    let ask = zap_solvers::board::pinned::Wanted::ask(
        Some(&Wanted {
            fresh: args.fresh,
            only,
        }),
        Clone::clone,
    );
    let selection = match build.select(&supply::newest(&build, dir)?, &ask, false) {
        Some(Ok(selection)) => selection,
        Some(Err(problem)) => {
            write_all(err, &format!("error[{}]: {}\n", problem.code, problem.message))?;
            return Ok(1);
        }
        None => return Err(CliError::no_pins(dir.display().to_string())),
    };
    let mut text = String::new();
    told(&mut text, &selection.subject, &selection.outcome);
    if selection.outcome.state == State::Stale {
        text.push_str("nothing written: a context these parts are for allows no change\n");
        write_all(err, &text)?;
        return Ok(1);
    }
    let writes: Vec<PinWrite> = selection.write().into_iter().collect();
    write(writer, dir, &writes, &mut text)?;
    write_all(out, &text)?;
    Ok(0)
}

/// The parts and nets the command line names, as the pins call them: a net goes by any name on it.
fn known(run: &Run<MemoryWorld>, args: &SolveArgs) -> Result<BTreeSet<String>, CliError> {
    let design = &run.build.elaborated().design;
    let netlist = design.netlist();
    let find = |name: &String| {
        let path = DesignPath::parse(name);
        match args.solver {
            Some(SolverName::Route) => netlist
                .nets()
                .iter()
                .find(|n| n.name == *name)
                .or_else(|| netlist.net_of(path.as_ref()?))
                .map(|n| n.name.clone()),
            _ => path
                .filter(|p| design.instances().contains_key(p))
                .map(|p| p.to_string()),
        }
    };
    args.only
        .iter()
        .map(|name| find(name).ok_or_else(|| CliError::solve_unknown(name.clone())))
        .collect()
}
fn state_name(state: State) -> &'static str {
    match state {
        State::Reused => "as pinned",
        State::Solved => "solved",
        State::Stale | State::Provisional | State::Open => "not solved",
    }
}

fn changed_names(text: &mut String, changed: &BTreeSet<String>) {
    let mut names: Vec<&str> = changed.iter().take(NAMED).map(String::as_str).collect();
    if changed.len() > names.len() {
        names.push("..");
    }
    if !names.is_empty() {
        text.push_str(&format!("  changed: {}\n", names.join(", ")));
    }
}

fn told_numbers(text: &mut String, made: &Made) {
    text.push_str(&format!(
        "designators {} ({}): {}, {} of {} items changed\n",
        made.subject,
        made.user,
        state_name(made.state),
        made.changed.len(),
        made.items
    ));
    changed_names(text, &made.changed);
}

fn told(text: &mut String, subject: &str, outcome: &Outcome) {
    let state = state_name(outcome.state);
    text.push_str(&format!(
        "{} {subject}: {state}, {} of {} items changed\n",
        outcome.solver,
        outcome.changed.len(),
        outcome.items
    ));
    changed_names(text, &outcome.changed);
    for line in &outcome.derivation {
        text.push_str(&format!("  {line}\n"));
    }
    for open in outcome.unsolved.iter().chain(&outcome.conflicts) {
        text.push_str(&format!("  open: {}: {}\n", open.item, open.why));
    }
    if let Some(Gap { pinned, fresh }) = &outcome.gap {
        let points = |missed: u64| format!("{}.{:03}", missed / 1000, missed % 1000);
        text.push_str(&format!(
            "  cost {} pinned, {} solved from nothing\n",
            points(pinned.missed),
            points(fresh.missed)
        ));
    }
}
