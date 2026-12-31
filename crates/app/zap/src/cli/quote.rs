//! `zap quote`: what the boards of a context cost, a table per number of boards, pinned in `zap.lock/quote`. Several
//! contexts are compared side by side.

use std::io::Write;

use zap_base::world::Date;
use zap_build::quote::Quoted;
use zap_solvers::quote::{Quote, QuoteLine, Range};
use zap_solvers::solver::{Ask, Bounds};

use crate::cli::Env;
use crate::cli::args::{Common, QuoteArgs};
use crate::cli::attach::LockWriter;
use crate::cli::commands::{open_session, report};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::{MessageFormat, Tally, write_all};

pub fn quote(args: &QuoteArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let common = Common {
        path: args.path.clone(),
        context: None,
        message_format: MessageFormat::Human,
        deny_warnings: false,
        trust: args.trust.clone(),
    };
    let project = project::open(env, args.path.as_deref())?;
    let dir = project.dir.clone();
    // Before the pins are read: nobody changes them in between.
    let writer = LockWriter::claim(&dir, err)?;
    let contexts: Vec<Option<&str>> = match args.context.is_empty() {
        true => vec![None],
        false => args.context.iter().map(|c| Some(c.as_str())).collect(),
    };
    let quantities = (!args.quantity.is_empty()).then_some(&args.quantity[..]);
    let mut made: Vec<Quoted> = Vec::new();
    for context in contexts {
        // Opened anew for each: the pins of the one before are in the file.
        let project = project::open(env, args.path.as_deref())?;
        let run = open_session(project, env, context, common.code(), writer.seat())?;
        let analysis = run.analysis();
        if Tally::of(&analysis.diagnostics).fails(false) {
            report(&analysis.sources, &analysis.diagnostics, &common, out, err)?;
            return Ok(1);
        }
        let ask = match args.fresh {
            true => Ask::Fresh(Bounds::All),
            false => Ask::Solve(Bounds::All),
        };
        let quoted = match run.build.quote(&ask, quantities) {
            Some(Ok(quoted)) => quoted,
            Some(Err(problem)) => {
                report(&analysis.sources, &[problem], &common, out, err)?;
                return Ok(1);
            }
            None => return Err(CliError::no_pins(dir.display().to_string())),
        };
        let mut text = String::new();
        if quoted.quotes.is_empty() {
            let why = "has no stages: nothing says who makes the boards (`stages: [fab(Jlcpcb), ..]`)";
            write_all(err, &format!("the context `{}` {why}\n", quoted.context))?;
            return Ok(1);
        }
        for quote in &quoted.quotes {
            table(&mut text, &quoted, quote, run.build.date());
        }
        // Other numbers than those of the context are a question, not the quote of the project.
        if quantities.is_none()
            && let Some(write) = quoted.write()
        {
            writer.write_at(&dir, &write.path, &write.text)?;
            text.push_str(&format!("wrote {}\n", write.path));
        }
        write_all(out, &text)?;
        made.push(quoted);
    }
    if made.len() > 1 {
        let mut text = String::new();
        compare(&mut text, &made);
        write_all(out, &text)?;
    }
    Ok(0)
}

/// A range with two decimals, as a price is read.
fn amount(range: Range) -> String {
    let (min, max) = (range.min().cents(), range.max().cents());
    match min == max {
        true => min,
        false => format!("{min} .. {max}"),
    }
}

/// A price of one piece keeps its small decimals.
fn unit(range: Range) -> String {
    let short = |v: f64| match v < 0.1 {
        true => format!("{v:.4}"),
        false => format!("{v:.2}"),
    };
    let (min, max) = (short(range.min().to_f64()), short(range.max().to_f64()));
    match min == max {
        true => min,
        false => format!("{min} .. {max}"),
    }
}

/// Rows in columns; those after the second to the right, the last one as it is.
fn columns(text: &mut String, rows: &[Vec<String>], left: usize) {
    let count = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |i: usize| {
        rows.iter()
            .filter_map(|r| r.get(i))
            .map(|c| c.chars().count())
            .max()
            .unwrap_or(0)
    };
    let widths: Vec<usize> = (0..count).map(width).collect();
    for row in rows {
        let mut line = String::from(" ");
        for (i, (cell, width)) in row.iter().zip(&widths).enumerate() {
            let pad = " ".repeat(width - cell.chars().count());
            line.push(' ');
            match i < left || i + 1 == count {
                true => line.push_str(&format!("{cell}{pad} ")),
                false => line.push_str(&format!("{pad}{cell} ")),
            }
        }
        text.push_str(line.trim_end());
        text.push('\n');
    }
}

fn table(text: &mut String, quoted: &Quoted, quote: &Quote, today: Option<Date>) {
    let boards = match (quote.boards, &quoted.panel) {
        (1, None) => "1 board".to_owned(),
        (n, None) => format!("{n} boards"),
        (1, Some(panel)) => format!("1 panel of {} boards", panel.boards),
        (n, Some(panel)) => format!("{n} panels of {} boards", panel.boards),
    };
    text.push_str(&format!(
        "{} of {}, {boards}, USD\n",
        quoted.context, quoted.subject
    ));
    let head = ["stage", "item", "used", "ordered", "each", "price", "rule"];
    let mut rows = vec![head.map(str::to_owned).to_vec()];
    let row = |line: &QuoteLine| {
        let price = line.price.map_or_else(|| "?".to_owned(), amount);
        let mark = if line.unverified.is_some() { " *" } else { "" };
        vec![
            format!("{} {}", line.stage, line.by),
            format!("{}{mark}", line.item),
            line.qty.to_string(),
            line.ordered.to_string(),
            line.unit().map_or_else(String::new, unit),
            price,
            line.missing.as_ref().unwrap_or(&line.rule).clone(),
        ]
    };
    rows.extend(quote.lines.iter().map(row));
    columns(text, &rows, 2);
    for stage in quote.stages() {
        text.push_str(&format!("  {stage}: {}\n", amount(quote.stage_total(stage))));
    }
    let open = quote.missing().count();
    let without = match open {
        0 => String::new(),
        1 => ", without the line that has no price".to_owned(),
        n => format!(", without {n} lines that have no price"),
    };
    text.push_str(&format!("  total {}{without}\n", amount(quote.total())));
    let on_panel = quoted.panel.as_ref().map_or(1, |p| p.boards);
    if quoted.panel.is_some() {
        text.push_str(&format!("  per panel {}\n", amount(quote.per_board())));
    }
    let each = quote.total().each(quote.boards.saturating_mul(on_panel));
    text.push_str(&format!("  per board {}\n", amount(each)));
    for line in quote.advice().iter().take(3) {
        let price = line.price.map_or_else(|| "?".to_owned(), amount);
        text.push_str(&format!(
            "  expensive: {} ({price}): {}\n",
            line.item,
            line.advice.as_deref().unwrap_or("")
        ));
    }
    for what in quote.assumptions() {
        text.push_str(&format!("  assumed: {what}\n"));
    }
    let mut told: Vec<&str> = Vec::new();
    for (line, why) in quote.unverified() {
        if !told.contains(&why) {
            told.push(why);
            text.push_str(&format!("  * not verified: {}: {why}\n", line.item));
        }
    }
    let mut sources: Vec<&str> = Vec::new();
    for line in quote.lines.iter().filter(|l| l.source.contains("://")) {
        if !sources.contains(&line.source.as_str()) {
            sources.push(&line.source);
        }
    }
    for source in sources {
        text.push_str(&format!("  prices: {source}\n"));
    }
    if let Some(until) = quote.valid_until() {
        let over = today.is_some_and(|t| t > until);
        let note = if over {
            ", which is over: the prices may have changed"
        } else {
            ""
        };
        text.push_str(&format!("  valid until {until}{note}\n"));
    }
    text.push('\n');
}

/// The totals of several contexts, a row per context and stage.
fn compare(text: &mut String, made: &[Quoted]) {
    let mut counts: Vec<u64> = made.iter().flat_map(|q| &q.quotes).map(|q| q.boards).collect();
    counts.sort_unstable();
    counts.dedup();
    let mut head = vec!["boards".to_owned()];
    head.extend(counts.iter().map(u64::to_string));
    let mut rows = vec![head];
    for quoted in made {
        let cell = |boards: &u64| {
            let quote = quoted.quotes.iter().find(|q| q.boards == *boards);
            quote.map_or_else(String::new, |q| {
                let mark = if q.missing().next().is_some() {
                    "at least "
                } else {
                    ""
                };
                format!("{mark}{}", amount(q.total()))
            })
        };
        let mut row = vec![quoted.context.clone()];
        row.extend(counts.iter().map(cell));
        rows.push(row);
    }
    text.push_str("Totals, USD\n");
    columns(text, &rows, 1);
}
