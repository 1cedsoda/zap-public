//! What the boards of a context cost (docs 19, "Quotes") as a pinned result: `zap.lock/quote/<root>.toml`.
//!
//! A quote is an explicit solver. A build reads the one that is pinned for its context and says whether it is still for
//! this design; only [`Build::quote`] with an [`Ask`] of somebody makes a new one, for `zap quote` and the editor. The
//! parts are those that were chosen once for the context, for its `plan_quantity`: a quote for another number of boards
//! prices the same parts.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::Nm;
use zap_base::world::Date;
use zap_geom::board::{Board, footprint::resolve};
use zap_geom::footprint::{Footprint, PadKind};
use zap_geom::layers::Side;
use zap_io::gerber::{Assembler, FabInput, StageParts, stage_lines};
use zap_lang::facts::codes::QUOTE_NO_QUANTITY;
use zap_lang::facts::production::{Money as Stated, Production, Stage, StageKind, Stock};
use zap_lang::facts::quote as rules;
use zap_model::{BreakUse, Path};
use zap_solvers::board::pinned::{Asker, Outcome, outcome};
use zap_solvers::quote::{
    Assembled, BoardFacts, Finish, Inbound, OnPanel, Purchase, Quote, QuoteData, QuoteInput, QuoteLine,
    QuoteRequest, QuoteSolver, Range, RuleSheet, Work, published, quotes,
};
use zap_solvers::solver::{Ask, Bounds, Solver, State, pins};
use zap_solvers::supply::{LayerKind, OfferId, PricedLine, priced_apart};

use crate::Build;
use crate::pins::{PIN_STALE, PinWrite, Pinned, UNNAMED, unreadable};
use crate::routed::PIN_MISSING;
use crate::stages::layer_name;
use crate::supply::LockSupplier;

#[cfg(test)]
mod tests;

/// The solver, and its directory in the lock.
pub const QUOTE: &str = QuoteSolver::ID.name;
/// The class of a part in the library of JLCPCB, as an offer tells it.
const LIBRARY: &str = "jlcpcb.library";
const JLCPCB: &str = "Jlcpcb";
const IN_HOUSE: &str = "InHouse";

/// The quotes of the context in force and how they were come by.
#[derive(Clone, Debug)]
pub struct Quoted {
    /// The module that is quoted: the name of the pin file.
    pub subject: String,
    pub context: String,
    /// One for each number of boards, ascending; none for a context without stages.
    pub quotes: Vec<Quote>,
    /// Of a panel: the numbers of the quotes count panels.
    pub panel: Option<OnPanel>,
    pub outcome: Outcome,
    /// Whether the pinned quote is for this board with a drill the router may use, while nothing is routed: nobody
    /// knows the smallest hole yet.
    pub unrouted: bool,
    /// The quotes pinned for the other contexts of the project, as they were made.
    pub others: Vec<(String, Vec<Quote>)>,
}

impl Quoted {
    /// The pin file to write, where it changes.
    pub fn write(&self) -> Option<PinWrite> {
        Some(PinWrite {
            path: pins::path(QUOTE, &self.subject),
            text: self.outcome.file.as_ref()?.to_text(),
        })
    }

    /// Whether some price is older on `today` than its list or offer is good for.
    pub fn is_expired(&self, today: Date) -> bool {
        let days = self.quotes.iter().filter_map(Quote::valid_until);
        days.min().is_some_and(|until| until < today)
    }
}

impl Build {
    /// The quotes of the context in force. With [`Ask::Build`] those that are pinned, or what one would give where none
    /// is; `quantities` in place of those the context states. Lays the board out. `None` without a design and for a
    /// root that is not the project's.
    pub fn quote(&self, ask: &Ask, quantities: Option<&[u64]>) -> Option<Result<Quoted, Diagnostic>> {
        if !self.elaborated().elaborated || !self.is_main() || self.module().is_some() {
            return None;
        }
        let production = self.production()?;
        let root = self.elaborated().design.instance(&Path::root())?;
        let subject = root.type_name().to_owned();
        let mut boards = quantities.unwrap_or(&production.quantity).to_vec();
        boards.sort_unstable();
        boards.dedup();
        if boards.is_empty() || boards.contains(&0) {
            let message = "a quote is for at least one board";
            return Some(Err(Diagnostic::error(QUOTE_NO_QUANTITY, root.span, message)
                .with_hint(
                    "name the numbers of boards to quote in the context: `quantity: 10 | 50`",
                )));
        }
        let pinned = Pinned::load(self, QUOTE, &subject);
        if let Some((file, why)) = &pinned.unreadable
            && *ask != Ask::Fresh(Bounds::All)
        {
            return Some(Err(unreadable(QUOTE, &subject, *file, why)));
        }
        let requests = match self.quote_requests(production, &boards) {
            Ok(requests) => requests,
            Err(problem) => return Some(Err(problem)),
        };
        let context = self.context_name().unwrap_or_else(|| UNNAMED.to_owned());
        let file = pinned.file.as_ref();
        // Another context's quote is no earlier one of this.
        let own = file.filter(|f| f.claims().iter().any(|c| c.used_by.contains(&context)));
        let known = match ask {
            Ask::Build => own,
            _ => file,
        };
        let quoted = |requests: &[QuoteRequest]| {
            let input = QuoteInput {
                requests,
                data: QuoteData { lists: published() },
            };
            // A quote changes nothing about the product: no change class forbids a new one.
            let asker = Asker {
                user: &context,
                frozen: false,
                gap: false,
            };
            outcome(&QuoteSolver, &input, known, ask, asker)
        };
        let (mut answer, mut outcome) = quoted(&requests);
        let mut unrouted = false;
        if outcome.state == State::Stale {
            let fits = self.awaited_drills().into_iter().find_map(|drill| {
                let mut requests = requests.clone();
                for request in &mut requests {
                    let hole = request.board.hole;
                    request.board.hole = Some(hole.map_or(drill, |h| h.min(drill)));
                }
                Some(quoted(&requests)).filter(|(_, outcome)| outcome.state == State::Reused)
            });
            if let Some(fits) = fits {
                (answer, outcome) = fits;
                unrouted = true;
            }
        }
        if let Some(file) = &mut outcome.file {
            let names = self.context_names();
            file.retain_users(|user| user == context || names.iter().any(|n| n == user));
        }
        let mut others = Vec::new();
        for claim in file.iter().flat_map(|f| f.claims()) {
            let Some(result) = claim.read::<QuoteLine>() else {
                continue;
            };
            for user in claim.used_by.iter().filter(|u| **u != context) {
                others.push((user.clone(), quotes(result.results().map(|(_, line)| line))));
            }
        }
        others.sort_by(|a, b| a.0.cmp(&b.0));
        Some(Ok(Quoted {
            quotes: quotes(answer.result.results().map(|(_, line)| line)),
            subject,
            context,
            panel: self.on_panel(),
            outcome,
            unrouted,
            others,
        }))
    }

    /// `pin.stale` of the quote that is pinned for the context in force, or what it lacks to be compared.
    pub(crate) fn quote_findings(&self) -> &[Diagnostic] {
        self.quote_found.get_or_init(|| self.judge_quote())
    }

    fn judge_quote(&self) -> Vec<Diagnostic> {
        let design = &self.elaborated().design;
        let Some(root) = design.instance(&Path::root()) else {
            return Vec::new();
        };
        let context = self.context_name().unwrap_or_else(|| UNNAMED.to_owned());
        let pinned = Pinned::load(self, QUOTE, root.type_name());
        if let Some((file, why)) = &pinned.unreadable {
            return vec![unreadable(QUOTE, root.type_name(), *file, why)];
        }
        let mut claims = pinned.file.iter().flat_map(|f| f.claims());
        if !claims.any(|c| c.used_by.contains(&context)) {
            return Vec::new();
        }
        match self.quote(&Ask::Build, None) {
            Some(Ok(quoted)) if quoted.outcome.state == State::Stale => {
                let message = format!(
                    "the quote of `{}` is for another board, other parts or prices",
                    quoted.subject
                );
                vec![
                    Diagnostic::warning(PIN_STALE, root.span, message)
                        .with_hint(format!("ask again: `zap quote --context {context}`")),
                ]
            }
            Some(Ok(quoted)) if quoted.unrouted => {
                let message = format!(
                    "the quote of `{}` fits as far as the board is known: the vias are missing until it is routed",
                    quoted.subject
                );
                vec![
                    Diagnostic::info(PIN_MISSING, root.span, message)
                        .with_hint("route it and pin the result with `zap solve route`"),
                ]
            }
            Some(Err(problem)) if problem.span != Span::DETACHED => vec![problem],
            _ => Vec::new(),
        }
    }

    /// Every stage for each of `boards`.
    fn quote_requests(
        &self,
        production: &Production,
        boards: &[u64],
    ) -> Result<Vec<QuoteRequest>, Diagnostic> {
        let facts = self.board_facts(production);
        let panel = self.on_panel();
        let supplier = self.supplier()?;
        let stages = named(&production.stages);
        let assembled: Vec<Assembled> = stages.iter().map(|(_, stage)| self.assembled(stage)).collect();
        let mut out = Vec::new();
        for &quantity in boards {
            let mut bought = self.purchases(production, &stages, supplier, quantity);
            let mut at: Option<&str> = None;
            for (i, ((name, stage), assembled)) in stages.iter().zip(&assembled).enumerate() {
                let mut inbound = Vec::new();
                if stage.kind != StageKind::Fab
                    && stage.kind != StageKind::Ship
                    && let Some(from) = at.filter(|from| *from != stage.by)
                {
                    inbound.push(Inbound::Boards(from.to_owned()));
                }
                let purchases = bought.remove(&i).unwrap_or_default();
                if is_sent_parts(stage) && !stage.parts.is_empty() {
                    inbound.push(Inbound::Parts);
                }
                out.push(QuoteRequest {
                    stage: name.clone(),
                    work: work(stage.kind),
                    by: stage.by.clone(),
                    quantity,
                    board: facts.clone(),
                    panel: panel.clone(),
                    assembled: assembled.clone(),
                    per_joint: range(stage.per_joint),
                    rules: self.rules(stage, assembled, &facts, quantity),
                    custom: stage.custom,
                    purchases,
                    inbound,
                    from: at.map(str::to_owned),
                });
                if stage.kind != StageKind::Ship {
                    at = Some(&stage.by);
                }
            }
        }
        Ok(out)
    }

    /// What the price list of the project says of a stage.
    fn rules(&self, stage: &Stage, work: &Assembled, board: &BoardFacts, quantity: u64) -> Option<RuleSheet> {
        let values = self.checked().values(self.outside());
        if !stage.custom && !rules::exists(&values, &stage.by, stage.kind) {
            return None;
        }
        let request = rules::Request {
            quantity,
            sides: u64::from(work.sides),
            layers: u64::from(board.layers),
            parts: work.parts(),
            unique_parts: work.unique_parts,
            joints: work.joints(),
            width: board.width,
            height: board.height,
        };
        let of = rules::rules(&values, self.design()?, &stage.by, stage.kind, &request)?;
        Some(RuleSheet {
            setup: range(of.setup),
            per_board: range(of.per_board),
            per_part: range(of.per_part),
            per_unique_part: range(of.per_unique_part),
            per_joint: range(of.per_joint),
            stencil: range(of.stencil),
            minimum: range(of.minimum),
        })
    }

    fn on_panel(&self) -> Option<OnPanel> {
        let copies = self.boards_per_panel();
        (!copies.is_empty()).then(|| OnPanel {
            designs: copies.len() as u64,
            boards: copies.iter().map(|(_, n)| *n as u64).sum(),
            scored: (self.elaborated().layout.break_lines.iter()).any(|line| line.by == BreakUse::Score),
        })
    }
    fn board_facts(&self, production: &Production) -> BoardFacts {
        let board = &self.layout().board;
        let (width, height) = extent(board);
        let copper = board.stackup.layers().iter().filter(|l| l.copper_use.is_some());
        let footprints = &self.setup().footprints;
        let design = &self.elaborated().design;
        let plated = |path: &Path| {
            let resolved = resolve(design, path, footprints);
            let drills = resolved.footprint.pads.iter().filter_map(|pad| match pad.kind {
                PadKind::Plated(drill) => Some(drill.size.0.min(drill.size.1)),
                _ => None,
            });
            drills.min()
        };
        let of_parts = board.placements.iter().filter_map(|(path, _)| plated(path));
        BoardFacts {
            width,
            height,
            thickness: board.stackup.thickness(),
            layers: u32::try_from(board.stackup.copper_count()).unwrap_or(u32::MAX),
            finish: match production.finish.as_deref() {
                None => Finish::Open,
                Some("Enig") => Finish::Stated("enig".to_owned()),
                Some("HaslLeadFree") => Finish::Stated("hasl_lead_free".to_owned()),
                Some(other) => Finish::Stated(other.to_owned()),
            },
            copper: copper.map(|l| l.thickness).max().unwrap_or(Nm(35_000)),
            hole: board.vias.iter().map(|v| v.drill).chain(of_parts).min(),
            flexible: !board.regions.bends.is_empty(),
        }
    }

    /// What one board takes in `stage`.
    fn assembled(&self, stage: &Stage) -> Assembled {
        let design = &self.elaborated().design;
        let footprints = &self.setup().footprints;
        let placements = &self.layout().board.placements;
        let mut out = Assembled {
            standard: stage.service.as_ref().is_some_and(|s| s.is_standard),
            ..Assembled::default()
        };
        let mut sides: BTreeSet<bool> = BTreeSet::new();
        let mut by_hand: BTreeSet<&Path> = BTreeSet::new();
        for path in &stage.parts {
            let footprint = resolve(design, path, footprints).footprint;
            if footprint.is_mechanical() {
                continue;
            }
            let of_kind = |plated: bool| {
                let pads = footprint.pads.iter().filter(|p| match p.kind {
                    PadKind::Plated(_) => plated,
                    PadKind::Smd | PadKind::SmdFar => !plated,
                    PadKind::Hole(_) => false,
                });
                pads.count() as u64
            };
            let (smd, plated) = (of_kind(false), of_kind(true));
            // A part with both kinds goes through the oven, its shell soldered with the paste in the holes.
            if smd > 0 {
                out.smd_parts += 1;
                out.smt_joints += smd + plated;
            } else if plated > 0 {
                out.tht_parts += 1;
                out.tht_joints += plated;
                by_hand.insert(path);
            } else {
                continue;
            }
            let hidden = has_hidden_joints(&footprint);
            out.hidden_parts += u64::from(hidden);
            out.fine_parts += u64::from(hidden || has_fine_pitch(&footprint));
            if let Some(world) = placements.world(path) {
                sides.insert(world.side == Side::Bottom);
            }
        }
        out.sides = u32::try_from(sides.len()).unwrap_or(0);
        let setup = self.setup();
        let input = FabInput {
            supply: self
                .supplier()
                .ok()
                .flatten()
                .map(|s| s as &dyn zap_io::gerber::bom::BomSupplier),
            ..FabInput::new(self.name(), design, &self.layout().board, &setup.footprints)
        };
        let parts = StageParts {
            by: Assembler::Generic,
            by_hand: true,
            parts: stage.parts.iter().cloned().collect(),
        };
        for line in stage_lines(&input, &Default::default(), &parts) {
            let first = line.references.first().and_then(|r| Path::parse(r));
            out.unique_parts += 1;
            out.unique_tht += u64::from(first.is_some_and(|p| by_hand.contains(&p)));
        }
        out
    }

    /// The parts each stage buys for `boards`, by the place of the stage.
    fn purchases(
        &self,
        production: &Production,
        stages: &[(String, &Stage)],
        supplier: Option<&LockSupplier>,
        boards: u64,
    ) -> BTreeMap<usize, Vec<Purchase>> {
        let mut out: BTreeMap<usize, Vec<Purchase>> = BTreeMap::new();
        let (design, footprints) = (&self.elaborated().design, &self.setup().footprints);
        let stage_of = |path: &str| {
            let path = Path::parse(path)?;
            stages
                .iter()
                .position(|(_, s)| s.parts.binary_search(&path).is_ok())
        };
        if let Some(LockSupplier { lock, supply, .. }) = supplier {
            for (stage, line) in priced_apart(lock, supply, boards, &stage_of) {
                let Some(stage) = stage else { continue };
                let offer = line
                    .references
                    .first()
                    .and_then(|r| lock.parts.get(r)?.offer.as_ref());
                let found = offer.and_then(|o| supply.find(&OfferId::from(o)));
                let record = offer
                    .and_then(|o| lock.layers.get(&o.layer))
                    .or(lock.supply.as_ref());
                let is_jlcpcb = stages.get(stage).is_some_and(|(_, s)| s.by == JLCPCB);
                out.entry(stage).or_default().push(Purchase {
                    part: line.mpn.clone(),
                    offer: format!("{} {}", line.distributor, line.sku).trim().to_owned(),
                    needed: line.needed,
                    on_hand: line.on_hand,
                    ordered: line.ordered,
                    price: in_usd(&line, &production.rates),
                    class: found
                        .filter(|_| is_jlcpcb)
                        .and_then(|o| o.attributes.get(LIBRARY).cloned()),
                    date: record.and_then(|r| Date::parse(&r.date).ok()),
                    in_stock: line.in_stock != Some(false),
                });
            }
        }
        for (i, (_, stage)) in stages.iter().enumerate() {
            let is_chosen = |path: &&Path| {
                let part = supplier.and_then(|s| s.lock.parts.get(&path.to_string()));
                part.is_some_and(|p| !p.mpn.is_empty())
            };
            // A mounting hole or a fiducial is an instance without a part: nobody buys it.
            let is_soldered = |path: &&Path| !resolve(design, path, footprints).footprint.is_mechanical();
            let open = stage.parts.iter().filter(|p| !is_chosen(p) && is_soldered(p));
            let open: Vec<String> = open.map(Path::to_string).collect();
            if !open.is_empty() {
                let needed = (open.len() as u64).saturating_mul(boards);
                out.entry(i).or_default().push(Purchase {
                    part: format!("parts not chosen yet: {}", some(&open)),
                    offer: String::new(),
                    needed,
                    on_hand: 0,
                    ordered: needed,
                    price: Err("no part is chosen: run `zap lock`".to_owned()),
                    class: None,
                    date: None,
                    in_stock: true,
                });
            }
        }
        out
    }
}

/// The first few names.
fn some(names: &[String]) -> String {
    const NAMED: usize = 4;
    match names.len() > NAMED {
        true => format!("{} and {} more", names[..NAMED].join(", "), names.len() - NAMED),
        false => names.join(", "),
    }
}

fn in_usd(line: &PricedLine, rates: &BTreeMap<String, f64>) -> Result<Range, String> {
    if line.on_hand >= line.needed {
        return Ok(Range::ZERO);
    }
    let Some(price) = line.extended_price.and_then(|p| p.to_interval().mid()) else {
        return Err("no offer has a price".to_owned());
    };
    let rate = match line.currency.as_str() {
        "USD" => Some(1.0),
        other => rates.get(other).copied(),
    };
    match rate {
        Some(rate) => Ok(Range::point(price * rate)),
        None => Err(format!(
            "the context has no rate for {}: `rates: {{\"{0}\": ..}}`",
            line.currency
        )),
    }
}

/// The stages with the names their files have: `smt`, and `smt-2` for the second of a kind.
fn named(stages: &[Stage]) -> Vec<(String, &Stage)> {
    let mut of_kind: BTreeMap<&str, usize> = BTreeMap::new();
    let name = |stage: &Stage| {
        let kind = stage.kind.name();
        let count = of_kind.entry(kind).or_default();
        *count += 1;
        match *count {
            1 => kind.to_owned(),
            n => format!("{kind}-{n}"),
        }
    };
    stages.iter().map(name).zip(stages).collect()
}

fn work(kind: StageKind) -> Work {
    match kind {
        StageKind::Fab => Work::Fab,
        StageKind::Smt => Work::Smt,
        StageKind::Tht => Work::Tht,
        StageKind::Hand => Work::Hand,
        StageKind::Test => Work::Test,
        StageKind::Ship => Work::Ship,
    }
}

fn range(of: Stated) -> Range {
    Range::usd(of.min, of.max)
}

/// Whether somebody sends the provider parts for `stage` that are not from its own stock.
fn is_sent_parts(stage: &Stage) -> bool {
    if !stage.kind.assembles() || stage.by == IN_HOUSE {
        return false;
    }
    match &stage.stock {
        Stock::Provider => false,
        Stock::Consigned => true,
        Stock::Layers(layers) => layers.iter().map(layer_name).any(|layer| {
            let own = matches!(layer.kind, LayerKind::Jlcpcb | LayerKind::JlcpcbPrivate);
            !(own && stage.by == JLCPCB)
        }),
    }
}

/// The sides of the box around the outline.
fn extent(board: &Board) -> (Nm, Nm) {
    let outer = &board.outline.outer;
    let span = |of: fn(&zap_base::num::Point2) -> i64| {
        let (low, high) = (outer.iter().map(of).min(), outer.iter().map(of).max());
        Nm(high.unwrap_or(0) - low.unwrap_or(0))
    };
    (span(|p| p.x.0), span(|p| p.y.0))
}

/// Whether a pad lies inside those around it: the exposed pad of a QFN, the balls of a BGA.
fn has_hidden_joints(footprint: &Footprint) -> bool {
    let name = footprint.name.to_ascii_uppercase();
    if ["QFN", "DFN", "BGA", "LGA", "WSON", "WLCSP"]
        .iter()
        .any(|kind| name.contains(kind))
    {
        return true;
    }
    let pads: Vec<_> = footprint
        .pads
        .iter()
        .filter(|p| matches!(p.kind, PadKind::Smd))
        .collect();
    pads.iter().any(|pad| {
        let (x, y) = (pad.center.x.0, pad.center.y.0);
        let (half_x, half_y) = (pad.size.0.0 / 2, pad.size.1.0 / 2);
        pads.iter().any(|o| o.center.x.0 > x + half_x)
            && pads.iter().any(|o| o.center.x.0 < x - half_x)
            && pads.iter().any(|o| o.center.y.0 > y + half_y)
            && pads.iter().any(|o| o.center.y.0 < y - half_y)
    })
}

/// Whether it is a part with many leads close together, as a QFP.
fn has_fine_pitch(footprint: &Footprint) -> bool {
    const LEADS: usize = 16;
    const PITCH: i64 = 650_000;
    let centers: Vec<_> = footprint
        .pads
        .iter()
        .filter(|p| matches!(p.kind, PadKind::Smd))
        .map(|p| p.center)
        .collect();
    let close = centers.iter().enumerate().filter(|(i, a)| {
        let near = |b: &zap_base::num::Point2| (a.x.0 - b.x.0).abs().max((a.y.0 - b.y.0).abs()) <= PITCH;
        centers.iter().enumerate().any(|(j, b)| *i != j && near(b))
    });
    close.count() >= LEADS
}
