//! `zs`: the command line of ZapSourcing and, with `zs mcp`, its MCP server. No domain logic lives here;
//! every command is a call into [`zs_engine::Engine`] and a rendering of the returned view.

mod looping;
mod mcp;
mod ops;
mod render;
mod value;

use clap::{Args, Parser, Subcommand};
use ops::Found;
use serde::Serialize;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use zs_engine::Engine;
use zs_engine::view::{MentionView, ReviewDecision, ReviewItem, SearchQuery};
use zs_terms::Audience;

const SYNC_ALL: [&str; 4] = ["jlcpcb", "kicad", "librepcb", "jlcparts"];

#[derive(Parser)]
#[command(
    name = "zs",
    version,
    about = "ZapSourcing: parts with provenance, artifacts on demand, supply"
)]
struct Cli {
    /// Data directory (default: $ZS_HOME or ~/.local/share/zapsourcing).
    #[arg(long, global = true, value_name = "DIR")]
    home: Option<PathBuf>,
    /// Audience for licence checks (default: anyone).
    #[arg(long, global = true, value_name = "T")]
    tenant: Option<String>,
    /// Print the view as JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Sync a connection: jlcpcb, kicad, librepcb, jlcparts, or `all` (jlcpcb first).
    Sync {
        connection: String,
        /// Every part of a maker that the library names, not only the parts already here. For kicad.
        #[arg(long)]
        catalogue: bool,
    },
    /// Search parts by text and facets.
    Search {
        text: Vec<String>,
        #[arg(long)]
        package: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        in_stock: bool,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// A part with keys, orderables, values with status and why, conflicts, candidates and artifacts.
    Show {
        part: String,
    },
    /// Ask for an artifact: footprint, symbol, body, pin_map, document, page_text, pin_table, model3d, report.
    Need {
        part: String,
        kind: String,
        /// Run queued jobs until the answer is not pending, at most ROUNDS rounds.
        #[arg(long, value_name = "ROUNDS", num_args = 0..=1, default_missing_value = "10")]
        wait: Option<usize>,
    },
    /// Run queued jobs.
    Work {
        #[arg(long, default_value_t = ops::WORK_LIMIT)]
        limit: usize,
    },
    /// The review queue; interactive without a subcommand.
    Review {
        #[command(subcommand)]
        action: Option<ReviewAction>,
    },
    /// Numbers only datasheets name: list them, look one up at the distributors, confirm or reject it.
    Mentions {
        #[command(subcommand)]
        action: MentionAction,
    },
    /// Offers of a part's orderables, with history.
    Offers {
        part: String,
        /// Fetch live even if the stored offer is fresh.
        #[arg(long)]
        force: bool,
    },
    /// Emit a part through a target and write its files.
    Export {
        part: String,
        #[arg(long, value_parser = target_values())]
        target: String,
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
    },
    /// Write every part as Zap source with an index, where `zap library search --source zapsourcing` and the editor find it.
    Library {
        /// The folder to write (default: `library` in the home).
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
    },
    /// Find the parts of a parts list (CSV, TSV or pasted text) and price it.
    Lists {
        file: PathBuf,
        /// Boards to build.
        #[arg(long, default_value_t = 1)]
        quantity: u64,
        #[arg(long, default_value = "USD")]
        currency: String,
    },
    /// Parts that can stand in for this one, with every difference.
    Alternates {
        part: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// The quality card: what was checked, against what, with which numbers.
    Card {
        part: String,
    },
    /// Write a mirror shard of what the licences allow to redistribute.
    Publish {
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
        #[arg(long, default_value = "poc-1")]
        version: String,
    },
    /// Make a new home from one of the first store. The old home is only read.
    Migrate {
        #[arg(long, value_name = "DIR")]
        from: PathBuf,
        #[arg(long, value_name = "DIR")]
        to: PathBuf,
    },
    /// Delete the files and the cache of a source whose terms no longer allow keeping its data.
    Purge {
        #[arg(long, value_name = "ID")]
        terms: String,
    },
    /// Merge the published shards of another installation into this home.
    Mirror {
        #[command(subcommand)]
        action: MirrorAction,
    },
    Stats,
    Sources,
    Conflicts,
    /// The lineage of an artifact back to its roots.
    Lineage {
        hash: String,
    },
    /// The same-day demo: footprint, symbol, body, datasheet, pin table and report for one part, timed.
    Demo {
        part: String,
        /// Work rounds per step at most.
        #[arg(long, default_value_t = ops::DEFAULT_ROUNDS)]
        rounds: usize,
    },
    /// Serve MCP over stdio.
    Mcp,
    /// Ask for artifacts of every part, with a progress line; `--work` runs the jobs and asks again.
    NeedAll {
        #[arg(
            long,
            value_delimiter = ',',
            default_value = "footprint,symbol,body,document,pin_table,report"
        )]
        kinds: Vec<String>,
        #[arg(long)]
        work: bool,
    },
    /// Sync, need-all, reports and metrics in one run; the regression gate with --replay --baseline.
    Loop(looping::LoopArgs),
    /// Write a report as Markdown: footprints, conflicts, coverage, licences.
    Report {
        #[arg(value_parser = ["footprints", "conflicts", "coverage", "licences"])]
        which: String,
        /// Output file (default: reports/<which>.md).
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum MentionAction {
    List {
        text: Vec<String>,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Ask every distributor; what one of them lists becomes a part.
    LookUp { number: String },
    /// Make the number a part on your word.
    Confirm(MentionArgs),
    /// There is no such part.
    Reject(MentionArgs),
}

#[derive(Args)]
struct MentionArgs {
    number: String,
    #[arg(long)]
    reason: String,
    #[arg(long)]
    author: Option<String>,
}

#[derive(Subcommand)]
enum MirrorAction {
    /// Merge shards from a directory or a URL; unchanged ones are skipped.
    Pull {
        from: String,
        /// Only these manufacturers, and the packages all of them share.
        #[arg(long, value_name = "NAME", num_args = 1..)]
        manufacturer: Vec<String>,
    },
}

#[derive(Subcommand)]
enum ReviewAction {
    /// Take the value of a claim (default: the chosen one).
    Accept(ReviewArgs),
    /// State the correct value.
    Correct(ReviewArgs),
    /// Retract a claim.
    Reject(ReviewArgs),
}

#[derive(Args)]
struct ReviewArgs {
    part: String,
    property: String,
    #[arg(long)]
    claim: Option<u64>,
    /// `3.3V`, `600mA`, `-40..85C`, else text.
    #[arg(long)]
    value: Option<String>,
    #[arg(long)]
    reason: String,
    #[arg(long)]
    author: Option<String>,
}

struct Out {
    json: bool,
}

impl Out {
    fn show<T: Serialize>(&self, view: &T, text: impl FnOnce() -> String) -> Result<(), String> {
        if self.json {
            println!(
                "{}",
                serde_json::to_string_pretty(view).map_err(|e| e.to_string())?
            );
        } else {
            print!("{}", text());
        }
        Ok(())
    }
}

fn target_values() -> Vec<clap::builder::PossibleValue> {
    zs_target::targets()
        .iter()
        .map(|t| {
            let d = t.descriptor();
            let help = format!("{} ({}), {}", d.label, d.format, ops::target_state(&d));
            clap::builder::PossibleValue::new(t.id()).help(help)
        })
        .collect()
}
fn main() -> ExitCode {
    let cli = Cli::parse();
    // The loop picks its own home, and must not touch the default one on the way.
    if let Command::Loop(args) = cli.command {
        return looping::main(args, cli.home, cli.json);
    }
    let home = cli.home.clone().unwrap_or_else(zs_engine::home);
    let audience = match &cli.tenant {
        Some(t) => Audience::Tenant(t.clone()),
        None => Audience::Anyone,
    };
    let out = Out { json: cli.json };
    // Before the engine opens: its home is not part of this.
    if let Command::Migrate { from, to } = &cli.command {
        return match zs_engine::migrate(from, to).and_then(|m| out.show(&m, || render::migration(&m))) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("zs: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let mut engine = match Engine::open(&home) {
        Ok(engine) => engine,
        Err(e) => {
            eprintln!("zs: cannot open {}: {e}", home.display());
            return ExitCode::FAILURE;
        }
    };
    match run(&mut engine, cli.command, &audience, &out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("zs: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(engine: &mut Engine, command: Command, audience: &Audience, out: &Out) -> Result<(), String> {
    match command {
        Command::Sync {
            connection,
            catalogue,
        } => sync(engine, &connection, catalogue, out),
        Command::Search {
            text,
            package,
            category,
            source,
            in_stock,
            limit,
        } => {
            let query = SearchQuery {
                text: text.join(" "),
                package,
                category,
                source,
                in_stock,
                limit,
                ..Default::default()
            };
            let (parts, mentions) = (engine.search(&query), engine.search_mentions(&query));
            let view = serde_json::json!({ "parts": parts, "mentions": mentions });
            out.show(&view, || render::hits(&parts, &mentions))
        }
        Command::Show { part } => {
            let id = match ops::find(engine, &part)? {
                Found::Part(id) => id,
                Found::Mention(m) => return show_mention(&m, out),
            };
            let view = engine.part(&id).ok_or_else(|| format!("{id}: no such part"))?;
            out.show(&view, || render::part(&view))
        }
        Command::Need { part, kind, wait } => {
            let kind = ops::kind(&kind)?;
            let id = match ops::find(engine, &part)? {
                Found::Part(id) => id,
                Found::Mention(m) => return show_mention(&m, out),
            };
            let waited = ops::need_wait(engine, &id, kind, wait.unwrap_or(0));
            let view = serde_json::json!({
                "part": id,
                "kind": kind.name(),
                "answer": waited.answer,
                "rounds": waited.rounds,
                "jobs": waited.jobs,
            });
            out.show(&view, || render::waited(&id, kind, &waited))
        }
        Command::Work { limit } => {
            let jobs = engine.work(limit);
            out.show(&jobs, || {
                if jobs.is_empty() {
                    "no jobs queued\n".into()
                } else {
                    render::jobs(&jobs)
                }
            })
        }
        Command::Mentions { action } => mentions(engine, action, out),
        Command::Review { action: None } => review_interactive(engine, out),
        Command::Review { action: Some(action) } => {
            let decision = decision(engine, action)?;
            let claim = engine.review(decision.clone())?;
            out.show(
                &serde_json::json!({ "claim": claim, "decision": decision }),
                || {
                    format!(
                        "{} {} {}: review claim #{claim}\n",
                        decision.action, decision.subject, decision.property
                    )
                },
            )
        }
        Command::Offers { part, force } => {
            let id = ops::resolve(engine, &part)?;
            let offers = engine.offers(&id, force);
            out.show(&offers, || render::offers(&offers))
        }
        Command::Export {
            part,
            target,
            out: dir,
        } => {
            let id = ops::resolve(engine, &part)?;
            let emission = engine.emit(&id, &target, audience)?;
            let written = ops::write_files(engine, &emission.files, &dir, audience)?;
            out.show(&emission, || render::emission(&emission, &written))
        }
        Command::Library { out: dir } => {
            let dir = dir.unwrap_or_else(|| engine.home.join("library"));
            let all = SearchQuery {
                limit: 1_000_000,
                ..Default::default()
            };
            let ids: Vec<_> = engine.search(&all).into_iter().map(|hit| hit.id).collect();
            let library = engine.emit_library(&ids, "zap", audience)?;
            ops::replace_dir(&dir, &library.files)?;
            out.show(&library, || render::library(&library, ids.len(), &dir))
        }
        Command::Lists {
            file,
            quantity,
            currency,
        } => {
            let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let text = zs_bom::decode(&bytes);
            let currency = currency.to_uppercase();
            let list = engine.price_list(&text, &Default::default(), quantity, &currency)?;
            out.show(&list, || render::list(&list))
        }
        Command::Alternates { part, limit } => {
            let id = ops::resolve(engine, &part)?;
            let mut found = engine.alternates(&id)?;
            found.alternates.truncate(limit);
            found.rejected.truncate(limit);
            out.show(&found, || render::alternates(&found))
        }
        Command::Card { part } => {
            let id = ops::resolve(engine, &part)?;
            let card = ops::card(engine, &id);
            out.show(&card, || render::card(&card))
        }
        Command::Publish { out: dir, version } => {
            let report = engine.publish(&dir, &version)?;
            out.show(&report, || render::publish(&report))
        }
        Command::Migrate { .. } => Err("migrate runs without a store".into()),
        Command::Purge { terms } => {
            let files = engine.store.purge(&terms).map_err(|e| e.to_string())?;
            out.show(&serde_json::json!({ "terms": terms, "files": files }), || {
                format!(
                    "{files} files of {terms} and the cache deleted; its claims stay in the log, unread\n"
                )
            })
        }
        Command::Mirror {
            action: MirrorAction::Pull { from, manufacturer },
        } => {
            let report = engine.pull(&from, &manufacturer)?;
            out.show(&report, || render::pull(&report))
        }
        Command::Stats => {
            let stats = engine.stats();
            out.show(&stats, || render::stats(&stats))
        }
        Command::Sources => {
            let sources = engine.sources();
            out.show(&sources, || render::sources(&sources))
        }
        Command::Conflicts => {
            let conflicts = engine.conflicts();
            out.show(&conflicts, || render::conflicts(&conflicts))
        }
        Command::Lineage { hash } => {
            let lineage = engine.lineage(&ops::hash(&hash));
            out.show(&lineage, || render::lineage(&lineage))
        }
        Command::Demo { part, rounds } => {
            let json = out.json;
            if !json {
                println!("demo {part}");
            }
            let report = ops::demo(engine, &part, rounds, |step| {
                if !json {
                    println!("{}", render::demo_step(step));
                }
            })?;
            out.show(&report, || render::demo_summary(&report))
        }
        Command::Mcp => mcp::serve(engine, audience),
        Command::Loop(_) => unreachable!("handled before a store is opened"),
        Command::NeedAll { kinds, work } => {
            let kinds = kinds
                .iter()
                .map(|k| ops::kind(k))
                .collect::<Result<Vec<_>, _>>()?;
            let json = out.json;
            let report = engine.need_all(&kinds, work, |done, total, id| {
                if !json {
                    eprint!("\r[{done}/{total}] {id}        ");
                    let _ = std::io::stderr().flush();
                }
            });
            if !json {
                eprintln!();
            }
            out.show(&report, || report.to_markdown())
        }
        Command::Report { which, out: path } => {
            let path = path.unwrap_or_else(|| PathBuf::from(format!("reports/{which}.md")));
            let (markdown, view) = match which.as_str() {
                "footprints" => {
                    let r = engine.report_footprints();
                    (
                        r.to_markdown(),
                        serde_json::to_value(&r).map_err(|e| e.to_string())?,
                    )
                }
                "conflicts" => {
                    let r = engine.report_conflicts();
                    (
                        r.to_markdown(),
                        serde_json::to_value(&r).map_err(|e| e.to_string())?,
                    )
                }
                "coverage" => {
                    let r = engine.report_coverage();
                    (
                        r.to_markdown(),
                        serde_json::to_value(&r).map_err(|e| e.to_string())?,
                    )
                }
                _ => {
                    let r = engine.report_licences();
                    (
                        r.to_markdown(),
                        serde_json::to_value(&r).map_err(|e| e.to_string())?,
                    )
                }
            };
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::write(&path, &markdown).map_err(|e| format!("{}: {e}", path.display()))?;
            out.show(&view, || {
                format!("{which} report written to {}\n", path.display())
            })
        }
    }
}

fn show_mention(m: &MentionView, out: &Out) -> Result<(), String> {
    out.show(&ops::mention_answer(m), || render::mention(m))
}

fn mentions(engine: &mut Engine, action: MentionAction, out: &Out) -> Result<(), String> {
    let (action, args) = match action {
        MentionAction::List { text, limit } => {
            let found = engine.search_mentions(&SearchQuery {
                text: text.join(" "),
                limit,
                ..Default::default()
            });
            return out.show(&found, || render::mentions(&found));
        }
        MentionAction::LookUp { number } => {
            let id = ops::mention(engine, &number)?.id;
            let found = engine.look_up(&id)?;
            return out.show(&found, || render::look_up(&found));
        }
        MentionAction::Confirm(args) => ("accept", args),
        MentionAction::Reject(args) => ("reject", args),
    };
    let m = ops::mention(engine, &args.number)?;
    let decision = ReviewDecision {
        subject: m.id.clone(),
        property: "mention".into(),
        action: action.into(),
        claim: None,
        value: None,
        author: args.author.unwrap_or_else(default_author),
        reason: args.reason,
    };
    let claim = engine.review(decision.clone())?;
    out.show(
        &serde_json::json!({ "claim": claim, "decision": decision }),
        || match action {
            "accept" => format!("{} is a part now: {}\n", m.number, m.id),
            _ => format!("{} is rejected\n", m.number),
        },
    )
}
fn sync(engine: &mut Engine, connection: &str, catalogue: bool, out: &Out) -> Result<(), String> {
    let connections: Vec<&str> = if connection == "all" {
        let mut all = SYNC_ALL.to_vec();
        if let Some(why) = zs_connect::http::paused(zs_connect::providers::jlcpcb::URL) {
            eprintln!("zs: sync jlcpcb left out: {why}");
            all.retain(|c| *c != zs_connect::providers::jlcpcb::ID);
        }
        all
    } else {
        vec![connection]
    };
    let mut reports = Vec::new();
    let mut failed = Vec::new();
    for c in connections {
        let synced = match catalogue && c == zs_connect::providers::kicad::ID {
            true => engine.sync_catalogue(c),
            false => engine.sync(c),
        };
        match synced {
            Ok(report) => {
                if !out.json {
                    print!("{}", render::sync(&report));
                }
                reports.push(report);
            }
            Err(e) => {
                eprintln!("zs: sync {c}: {e}");
                failed.push(c);
            }
        }
    }
    if out.json {
        match reports.as_slice() {
            [one] if connection != "all" => out.show(one, String::new)?,
            all => out.show(&all, String::new)?,
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("sync failed for {}", failed.join(", ")))
    }
}

fn default_author() -> String {
    std::env::var("USER")
        .ok()
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "cli".into())
}

fn decision(engine: &Engine, action: ReviewAction) -> Result<ReviewDecision, String> {
    let (name, args) = match action {
        ReviewAction::Accept(a) => ("accept", a),
        ReviewAction::Correct(a) => ("correct", a),
        ReviewAction::Reject(a) => ("reject", a),
    };
    match name {
        "correct" if args.value.is_none() => return Err("correct needs --value".into()),
        "reject" if args.claim.is_none() => return Err("reject needs --claim".into()),
        _ => {}
    }
    if args.reason.trim().is_empty() {
        return Err("a review needs a --reason".into());
    }
    let subject = ops::resolve(engine, &args.part)?;
    let claim = match (name, args.claim) {
        ("accept", None) => Some(chosen_claim(engine, &subject, &args.property)?),
        (_, claim) => claim,
    };
    Ok(ReviewDecision {
        subject,
        property: args.property,
        action: name.into(),
        claim,
        value: args.value.as_deref().map(value::parse_value),
        author: args.author.unwrap_or_else(default_author),
        reason: args.reason,
    })
}

fn chosen_claim(engine: &Engine, part: &zs_model::Id, property: &str) -> Result<u64, String> {
    let view = engine.part(part).ok_or_else(|| format!("{part}: no such part"))?;
    view.properties
        .iter()
        .find(|p| p.property == property)
        .map(|p| p.reduced.chosen)
        .ok_or_else(|| format!("{part} has no property {property}; pass --claim"))
}

fn prompt(
    lines: &mut impl Iterator<Item = std::io::Result<String>>,
    text: &str,
) -> Result<Option<String>, String> {
    print!("{text}");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    match lines.next() {
        Some(line) => Ok(Some(line.map_err(|e| e.to_string())?.trim().to_owned())),
        None => Ok(None),
    }
}

fn review_interactive(engine: &mut Engine, out: &Out) -> Result<(), String> {
    let queue: Vec<ReviewItem> = engine.review_queue();
    if out.json {
        return out.show(&queue, String::new);
    }
    if queue.is_empty() {
        println!("review queue is empty");
        return Ok(());
    }
    let author = default_author();
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let n = queue.len();
    let mut decided = 0;
    'items: for (i, item) in queue.iter().enumerate() {
        print!("{}", render::review_item(i, n, item));
        loop {
            let Some(answer) = prompt(
                &mut lines,
                "accept [claim] | correct <value> | reject <claim> | skip | quit > ",
            )?
            else {
                break 'items;
            };
            let (verb, rest) = answer
                .split_once(' ')
                .map_or((answer.as_str(), ""), |(v, r)| (v, r.trim()));
            let chosen = item.claims.iter().find(|c| c.chosen).map(|c| c.claim.id);
            let (action, claim, value) = match verb {
                "a" | "accept" => match rest.parse::<u64>().ok().or(chosen) {
                    Some(c) => ("accept", Some(c), None),
                    None => {
                        println!("  no chosen claim, give a claim id");
                        continue;
                    }
                },
                "c" | "correct" if !rest.is_empty() => ("correct", None, Some(value::parse_value(rest))),
                "r" | "reject" => match rest.parse::<u64>() {
                    Ok(c) => ("reject", Some(c), None),
                    Err(_) => {
                        println!("  reject needs a claim id");
                        continue;
                    }
                },
                "s" | "skip" | "" => continue 'items,
                "q" | "quit" => break 'items,
                _ => {
                    println!("  ?");
                    continue;
                }
            };
            if let Some(v) = &value {
                println!("  value: {v}");
            }
            let Some(reason) = prompt(&mut lines, "reason > ")? else {
                break 'items;
            };
            if reason.is_empty() {
                println!("  a review needs a reason");
                continue;
            }
            let decision = ReviewDecision {
                subject: item.subject.clone(),
                property: item.property.clone(),
                action: action.into(),
                claim,
                value,
                author: author.clone(),
                reason,
            };
            match engine.review(decision) {
                Ok(id) => {
                    println!("  recorded review claim #{id}");
                    decided += 1;
                    continue 'items;
                }
                Err(e) => println!("  refused: {e}"),
            }
        }
    }
    println!("{decided} of {n} decided");
    Ok(())
}
