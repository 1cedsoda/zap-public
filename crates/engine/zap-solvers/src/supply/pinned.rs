//! Part selection on the solver contract ([`crate::solver`]): which part every instance is built with, one item per
//! instance, for one context or for several that are ordered together.
//!
//! A campaign buys the *union* of what its contexts need: an instance that several contexts have at the same path, asked
//! for in the same way, is one line of the demand with their boards added up, so they get the same part for it and reach
//! the price breaks together. It is the item `r1`; where contexts ask for something else at one path, there is an item
//! for each, `Series:r1`.
//!
//! The search itself is a [`Selector`], which can be replaced. What this module adds is what every selector has to keep
//! to: a part that still fits stays, a choice that breaks a check of the design is taken back, and the change class of the
//! context bounds what may take its place.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::Diagnostic;
use zap_base::num::{Decimal, round::round_f64_to_i64};
use zap_geom::board::fingerprint::Fingerprint;
use zap_model::field::ValueSet;
use zap_model::{Design, Path};

use super::layers::{Draw, Supply};
use super::lock::{
    Facts, Lock, LockSupply, LockedPart, PartOrigin, Substitute, VIOLATED, entry, facts, locked_fields,
    misfit, part_instances,
};
use super::select::change::{Change, ChangeClass, classify};
use super::select::demand::{pin_of, wants};
use super::select::joint::holds_with;
use super::select::verify::named;
use super::select::{Demand, Narrowed, Profile, Resolved, SelectInput, Selector, Verifier, resolve};
use crate::parts::Catalog;
use crate::solver::objective::FULL;
use crate::solver::{
    Bounds, Budget, Conflict, Measure, Objective, Pin, Pins, RunClass, Solved, Solver, SolverId,
};

/// Between the context and the path in the name of an item that not all contexts share.
const OF: char = ':';
/// What one point of a wish is worth: a thousandth of the currency, so that whole weights say the penalties of a profile.
const POINT: i32 = -3;

/// What a result was made from, as the pin file tells it.
mod from {
    pub const BOARDS: &str = "boards";
    pub const PROFILE: &str = "profile";
    pub const SELECTOR: &str = "selector";
    /// [`Supply::checksum`](super::Supply::checksum).
    pub const SUPPLY: &str = "supply";
    /// Before the name of a supply layer; its value is the file, the date and the checksum of its snapshot.
    pub const LAYER: &str = "layer ";
    pub const SNAPSHOT: &str = "snapshot";
    pub const DATE: &str = "date";
    pub const CHECKSUM: &str = "checksum";
    pub const OBJECTIVE: &str = "objective";
}

/// A context that parts are bought for.
#[derive(Clone, Copy)]
pub struct Buyer<'a> {
    pub context: &'a str,
    pub design: &'a Design,
    /// The footprint name of an instance.
    pub footprint: &'a dyn Fn(&Path) -> Option<String>,
    /// Who assembles an instance and the supply layers its part may come from; `None`: all there is.
    pub draw: &'a dyn Fn(&Path) -> Option<Draw>,
    /// What can be bought in the place of the part an instance names.
    pub substitutes: &'a dyn Fn(&Path) -> Vec<Substitute>,
    pub boards: u64,
}

impl std::fmt::Debug for Buyer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Buyer")
            .field("context", &self.context)
            .field("boards", &self.boards)
            .finish_non_exhaustive()
    }
}
/// An instance that needs a part, in every context that asks for it in the same way.
#[derive(Clone, Debug)]
pub struct Wanted<'a> {
    pub item: String,
    /// The contexts, by their place among the buyers, with the instance there.
    pub uses: Vec<(usize, &'a Path)>,
    /// The boards of all of them.
    pub boards: u64,
    /// Who assembles it from which layers, which is the same in all of them.
    pub draw: Option<Draw>,
    facts: Facts,
    wishes: String,
}

impl Wanted<'_> {
    /// The fields that the part to be chosen decides; none for an instance that names its part.
    pub fn decides(&self) -> &'static [&'static str] {
        match (&self.facts.curated, &self.facts.requirement) {
            (None, Some(requirement)) => requirement.kind.decides(),
            _ => &[],
        }
    }
}
/// What `buyers` need together, in path order.
pub fn wanted<'a>(buyers: &[Buyer<'a>]) -> Vec<Wanted<'a>> {
    let mut by_path: BTreeMap<&'a Path, Vec<(&'a str, Wanted<'a>)>> = BTreeMap::new();
    for (at, buyer) in buyers.iter().enumerate() {
        let root = buyer.design.instance(&Path::root()).map_or("", |i| i.type_name());
        for path in part_instances(buyer.design) {
            let Some(facts) = facts(buyer.design, path, buyer.footprint) else {
                continue;
            };
            let facts = Facts {
                substitutes: (buyer.substitutes)(path),
                ..facts
            };
            let wishes = wants(buyer.design, path);
            let draw = (buyer.draw)(path);
            let here = by_path.entry(path).or_default();
            let same = here.iter_mut().find(|(of, w)| {
                *of == root
                    && w.facts.inputs == facts.inputs
                    && w.facts.substitutes == facts.substitutes
                    && w.wishes == wishes
                    && w.draw == draw
            });
            match same {
                Some((_, wanted)) => {
                    wanted.uses.push((at, path));
                    wanted.boards = wanted.boards.saturating_add(buyer.boards);
                }
                None => here.push((
                    root,
                    Wanted {
                        item: path.to_string(),
                        uses: vec![(at, path)],
                        boards: buyer.boards,
                        draw,
                        facts,
                        wishes,
                    },
                )),
            }
        }
    }
    let mut out = Vec::new();
    for here in by_path.into_values() {
        let apart = here.len() > 1;
        for (_, mut wanted) in here {
            if apart && let Some(buyer) = wanted.uses.first().and_then(|(at, _)| buyers.get(*at)) {
                wanted.item = format!("{}{OF}{}", buyer.context, wanted.item);
            }
            out.push(wanted);
        }
    }
    out
}

/// The path in the name of an item, as `now` gives it.
pub fn rename(item: &str, mut now: impl FnMut(&str) -> String) -> String {
    match item.split_once(OF) {
        Some((context, path)) => format!("{context}{OF}{}", now(path)),
        None => now(item),
    }
}

/// Everything selection reads.
#[derive(Clone, Copy)]
pub struct SelectionInput<'a> {
    pub buyers: &'a [Buyer<'a>],
    /// [`wanted`] of the buyers.
    pub wanted: &'a [Wanted<'a>],
    /// What parts can be had from: the layers of all buyers.
    pub supply: &'a Supply,
    pub catalog: &'a Catalog,
    pub profile: &'a Profile,
    pub selector: &'a dyn Selector,
    /// The checks of the design with the parts in place, by item.
    pub verifier: Option<&'a dyn Verifier>,
    /// How far a part that is chosen already may change.
    pub allow: ChangeClass,
    /// What is chosen already. Only `allow` is judged by it; what a search starts from it is given apart.
    pub pinned: Option<&'a Pins<LockedPart>>,
}

impl std::fmt::Debug for SelectionInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SelectionInput")
            .field("buyers", &self.buyers)
            .field("wanted", &self.wanted)
            .field("selector", &self.selector.name())
            .finish_non_exhaustive()
    }
}
impl SelectionInput<'_> {
    /// What an earlier result has for `wanted`, under this name or one it had among other contexts.
    fn earlier<'p>(&self, of: &'p Pins<LockedPart>, wanted: &Wanted<'_>) -> Option<&'p Pin<LockedPart>> {
        let path = wanted.uses.first()?.1.to_string();
        let names = wanted.uses.iter().filter_map(|(at, path)| {
            let buyer = self.buyers.get(*at)?;
            Some(format!("{}{OF}{path}", buyer.context))
        });
        std::iter::once(wanted.item.clone())
            .chain(names)
            .chain([path])
            .find_map(|name| of.items.get(&name).filter(|pin| pin.result.is_some()))
    }

    fn previous<'p>(&self, of: &'p Pins<LockedPart>, wanted: &Wanted<'_>) -> Option<&'p LockedPart> {
        self.earlier(of, wanted)?.result.as_ref()
    }

    fn demand(&self, keep: impl Fn(&Wanted<'_>) -> Option<LockedPart>) -> Demand {
        let lines = self.wanted.iter().filter_map(|wanted| {
            let (at, path) = wanted.uses.first()?;
            let design = self.buyers.get(*at)?.design;
            let (facts, draw) = (&wanted.facts, wanted.draw.clone());
            let mut line =
                super::select::demand::line(design, path, facts, self.catalog, wanted.boards, draw);
            line.path.clone_from(&wanted.item);
            if let Some(locked) = keep(wanted) {
                line.pinned = pin_of(&line, &wanted.facts, &locked, self.catalog);
            }
            Some(line)
        });
        Demand {
            lines: lines.collect(),
        }
    }

    /// Takes away the candidates that the change class does not allow in the place of `old`.
    fn bound(&self, line: &mut super::select::Line, old: &LockedPart) {
        if line.stays() || old.mpn.is_empty() {
            return;
        }
        for (i, candidate) in line.candidates.iter().enumerate() {
            let same = candidate.component == old.component
                && (super::snapshot::mpn_matches(&candidate.part.mpn, &old.mpn)
                    || candidate.part.mpn.eq_ignore_ascii_case(&old.mpn));
            let allowed = match self.allow {
                ChangeClass::Unchanged | ChangeClass::Sourcing => same,
                ChangeClass::DropIn | ChangeClass::Compatible => same || candidate.package == old.package,
                ChangeClass::Breaking => true,
            };
            if !allowed {
                line.excluded.insert(i);
            }
        }
        if line.excluded.len() == line.candidates.len() && !line.candidates.is_empty() {
            line.note = format!(
                "the change class of the context allows no other part for {}",
                old.mpn
            );
        }
    }

    /// The fields of the parts in `result`, for the checks.
    fn narrowed(&self, result: &Pins<LockedPart>) -> Vec<Narrowed> {
        let of = |(item, part): (&str, &LockedPart)| {
            let fields = locked_fields(self.catalog, part).unwrap_or_default();
            (!fields.is_empty() || !part.component.is_empty()).then(|| Narrowed {
                instance: item.to_owned(),
                part: named(&part.component, &part.manufacturer, &part.mpn),
                fields,
                component: part.component.clone(),
            })
        };
        result.results().filter_map(of).collect()
    }

    /// The items that break a check of the design, with what they break.
    fn blamed(&self, result: &Pins<LockedPart>) -> BTreeMap<String, Vec<Diagnostic>> {
        let mut out: BTreeMap<String, Vec<Diagnostic>> = BTreeMap::new();
        let Some(verifier) = self.verifier else { return out };
        let all = self.narrowed(result);
        // What several parts have to hold together does not hold as long as it is open.
        let mut joint = Vec::new();
        for relation in verifier.relations() {
            let field = |item: &str, name: &str| all.iter().find(|n| n.instance == item)?.fields.get(name);
            if let Some(Err(fault)) = holds_with(&**relation, field) {
                let items: BTreeSet<&String> = relation.reads().iter().map(|(item, _)| item).collect();
                for item in items {
                    out.entry(item.clone()).or_default().push(fault.clone());
                }
                joint.push((fault.code, fault.span));
            }
        }
        let mut left = match all.is_empty() {
            true => Vec::new(),
            false => verifier.verify(&all),
        };
        // What the second sources around a part ask of it is said of that part.
        left.retain(|d| match &d.path {
            Some(item) if d.code == VIOLATED => {
                out.entry(item.clone()).or_default().push(d.clone());
                false
            }
            _ => !joint.contains(&(d.code, d.span)),
        });
        if left.is_empty() {
            return out;
        }
        for one in &all {
            let own = verifier.verify(std::slice::from_ref(one));
            if !own.is_empty() {
                left.retain(|d| !own.iter().any(|o| (o.code, o.span) == (d.code, d.span)));
                out.entry(one.instance.clone()).or_default().extend(own);
            }
        }
        // What only several parts break together is said of each that has a share in it.
        if !left.is_empty() {
            let mut shared = Vec::new();
            for (i, one) in all.iter().enumerate() {
                let mut others = all.clone();
                others.remove(i);
                let without = verifier.verify(&others);
                let gone = |d: &&Diagnostic| !without.iter().any(|o| (o.code, o.span) == (d.code, d.span));
                let own: Vec<Diagnostic> = left.iter().filter(gone).cloned().collect();
                if !own.is_empty() {
                    shared.push((one.instance.clone(), own));
                }
            }
            if shared.is_empty() {
                shared.extend(all.iter().map(|one| (one.instance.clone(), left.clone())));
            }
            for (item, own) in shared {
                out.entry(item).or_default().extend(own);
            }
        }
        out
    }

    fn told(&self) -> BTreeMap<String, String> {
        let boards = match self.buyers {
            [one] => one.boards.to_string(),
            several => {
                let each = several.iter().map(|b| format!("{} {}", b.context, b.boards));
                each.collect::<Vec<_>>().join(", ")
            }
        };
        let mut out = BTreeMap::from([
            (from::BOARDS.to_owned(), boards),
            (from::PROFILE.to_owned(), self.profile.name.clone()),
            (from::SELECTOR.to_owned(), self.selector.name().to_owned()),
        ]);
        if self.supply.is_known() {
            out.insert(from::SUPPLY.to_owned(), self.supply.checksum());
        }
        let (flat, layers) = self.supply.records();
        record_supply(&mut out, flat.as_ref(), &layers);
        out
    }
}

/// What a part puts in the fields of its instance; nothing for one whose family is not known.
pub fn values_of(catalog: &Catalog, part: &LockedPart) -> BTreeMap<String, ValueSet> {
    locked_fields(catalog, part).unwrap_or_default()
}
/// Writes the snapshots of a lock into what a result was made from; [`supply_of_result`] reads them again.
pub fn record_supply(
    into: &mut BTreeMap<String, String>,
    flat: Option<&LockSupply>,
    layers: &BTreeMap<String, LockSupply>,
) {
    if let Some(flat) = flat {
        into.insert(from::SNAPSHOT.to_owned(), flat.snapshot.clone());
        into.insert(from::DATE.to_owned(), flat.date.clone());
        into.insert(from::CHECKSUM.to_owned(), flat.checksum.clone());
    }
    for (name, layer) in layers {
        let text = format!("{} {} {}", layer.snapshot, layer.date, layer.checksum);
        into.insert(format!("{}{name}", from::LAYER), text);
    }
}

/// The snapshots a result was made from, as [`Lock::supply`] and [`Lock::layers`] have them.
pub fn supply_of_result(
    from: &BTreeMap<String, String>,
) -> (Option<LockSupply>, BTreeMap<String, LockSupply>) {
    let flat = from.get(from::SNAPSHOT).map(|snapshot| LockSupply {
        snapshot: snapshot.clone(),
        date: from.get(from::DATE).cloned().unwrap_or_default(),
        checksum: from.get(from::CHECKSUM).cloned().unwrap_or_default(),
    });
    let layers = from.iter().filter_map(|(key, value)| {
        // Only the name of the file may have a space in it.
        let mut parts = value.rsplitn(3, ' ');
        let (checksum, date, snapshot) = (parts.next()?, parts.next()?, parts.next()?);
        let layer = LockSupply {
            snapshot: snapshot.to_owned(),
            date: date.to_owned(),
            checksum: checksum.to_owned(),
        };
        Some((key.strip_prefix(from::LAYER)?.to_owned(), layer))
    });
    (flat, layers.collect())
}

/// How the parts of one buyer are bought: its part of `result`, by its own paths.
pub fn lock_of(result: &Pins<LockedPart>, wanted: &[Wanted<'_>], buyers: &[Buyer<'_>], buyer: usize) -> Lock {
    let mut out = Lock::new(buyers.get(buyer).map_or(1, |b| b.boards));
    out.profile = result.from.get(from::PROFILE).cloned().unwrap_or_default();
    (out.supply, out.layers) = supply_of_result(&result.from);
    // Two assemblers buy apart, whatever they buy.
    let bought = |w: &Wanted<'_>, part: &LockedPart| {
        let offer = part.offer.as_ref();
        (
            w.draw.as_ref().map(|d| d.by.clone()),
            (part.manufacturer.clone(), part.mpn.clone()),
            offer.map(|o| (o.layer.clone(), o.distributor.clone(), o.sku.clone())),
        )
    };
    let mut pieces = BTreeMap::new();
    if buyers.len() > 1 {
        for w in wanted {
            if let Some(part) = result.items.get(&w.item).and_then(|p| p.result.as_ref()) {
                let on_hand = part
                    .shelves
                    .values()
                    .fold(0, |all: u64, n| all.saturating_add(*n));
                *pieces.entry(bought(w, part)).or_insert(0u64) += w.boards.saturating_sub(on_hand);
            }
        }
    }
    for w in wanted {
        let Some((_, path)) = w.uses.iter().find(|(at, _)| *at == buyer) else {
            continue;
        };
        let Some(pin) = result.items.get(&w.item) else {
            continue;
        };
        let Some(mut part) = pin.result.clone() else {
            continue;
        };
        part.inputs.clone_from(&pin.asked);
        if part.origin != PartOrigin::Open {
            part.breaks.extend(pin.unsolved.clone());
        }
        if let Some(n) = pieces.get(&bought(w, &part)) {
            out.pooled.insert(path.to_string(), *n);
        }
        let boards = |at: usize| buyers.get(at).map_or(0, |b| b.boards);
        let before = w.uses.iter().map(|(at, _)| *at).take_while(|at| *at != buyer);
        part.shelves = part.shelves_of(before.map(boards).sum(), boards(buyer));
        out.parts.insert(path.to_string(), part);
    }
    out
}

/// The items of `result` that count on pieces of a shelf others use up, with the reason.
pub fn overclaimed(result: &Pins<LockedPart>, supply: &Supply) -> Vec<(String, String)> {
    supply.overclaimed(result.results())
}
/// What `after` changes against `before`, item by item.
pub fn changes(catalog: &Catalog, before: &Pins<LockedPart>, after: &Pins<LockedPart>) -> Vec<Change> {
    let mut out = Vec::new();
    for (item, pin) in &after.items {
        let old = before.items.get(item).and_then(|p| p.result.as_ref());
        let (Some(old), Some(new)) = (old, pin.result.as_ref()) else {
            continue;
        };
        // Two makers may use one number.
        let is_same_number = old.mpn == new.mpn && old.manufacturer != new.manufacturer;
        let told = |part: &LockedPart| match is_same_number {
            true => format!("{} {}", part.manufacturer, part.mpn),
            false => part.mpn.clone(),
        };
        let breaks: Vec<String> = match new.origin {
            PartOrigin::Open => Vec::new(),
            _ => pin.unsolved.iter().cloned().collect(),
        };
        let fields = (locked_fields(catalog, old), locked_fields(catalog, new));
        let (class, why) = classify(old, new, fields.0.as_ref(), fields.1.as_ref(), &breaks);
        if class != ChangeClass::Unchanged {
            out.push(Change {
                path: item.clone(),
                class,
                from: told(old),
                to: told(new),
                why,
            });
        }
    }
    out
}

/// The solver. It keeps the whole answer of the last search beside the result, for whoever explains it.
#[derive(Debug, Default)]
pub struct SelectSolver {
    pub last: RefCell<Option<Resolved>>,
}

impl Solver for SelectSolver {
    const ID: SolverId = SolverId {
        name: "select",
        version: 1,
    };
    const CLASS: RunClass = RunClass::Explicit;
    type Input<'a> = SelectionInput<'a>;
    type Item = LockedPart;

    fn inputs(&self, input: &SelectionInput<'_>) -> Fingerprint {
        let mut read = Fingerprint::new();
        for wanted in input.wanted {
            read.part(wanted.item.as_bytes())
                .part(wanted.facts.inputs.as_bytes())
                .part(wanted.wishes.as_bytes())
                .debug(&wanted.facts.substitutes)
                .debug(&wanted.draw)
                .write(&wanted.boards.to_le_bytes());
        }
        // The same demand of other contexts is another campaign: its items may carry their names.
        if input.buyers.len() > 1 {
            read.debug(&input.buyers.iter().map(|b| b.context).collect::<Vec<_>>());
        }
        read.part(input.supply.checksum().as_bytes())
            .debug(&Profile {
                name: String::new(),
                ..input.profile.clone()
            })
            .part(input.selector.name().as_bytes());
        for relation in input.verifier.map(Verifier::relations).unwrap_or_default() {
            read.part(relation.key().as_bytes());
        }
        for family in &input.catalog.families {
            family.fingerprint(&mut read);
        }
        read
    }

    /// Prices and fees are the cost. Of the rest every wish names one kind of penalty of the profile, its weight the most
    /// that this demand can lose by it.
    fn objective(&self, input: &SelectionInput<'_>) -> Objective {
        let most = Most::of(input);
        let weight = |money: f64| {
            let points = round_f64_to_i64(money * 1000.0).unwrap_or(i64::MAX).max(0);
            u32::try_from(points).unwrap_or(u32::MAX)
        };
        Objective {
            wishes: most
                .terms()
                .map(|(name, money)| (name.to_owned(), weight(money)))
                .into(),
            rate: Decimal::try_new(1, 0).and_then(|one| one.checked_shift(POINT)),
        }
    }

    fn solve(
        &self,
        input: &SelectionInput<'_>,
        previous: Option<&Pins<LockedPart>>,
        _: &Objective,
        bounds: &Bounds,
        _: Budget,
    ) -> Solved<LockedPart> {
        let before = |wanted: &Wanted<'_>| previous.and_then(|p| input.previous(p, wanted));
        // A part that breaks a check of the design does not fit any more, whatever its own fields say.
        let broken = previous
            .map(|p| input.blamed(&self.follow(input, p)))
            .unwrap_or_default();
        let fits = |wanted: &Wanted<'_>| !(broken.contains_key(&wanted.item) && bounds.allows(&wanted.item));
        let mut demand = input.demand(|w| before(w).filter(|_| fits(w)).cloned());
        let relations = input.verifier.map(Verifier::relations).unwrap_or_default();
        let joined: BTreeSet<&String> = relations
            .iter()
            .flat_map(|r| r.reads())
            .map(|(item, _)| item)
            .collect();
        for (line, wanted) in demand.lines.iter_mut().zip(input.wanted) {
            // The others of its group may need it to change.
            if joined.contains(&wanted.item)
                && bounds.allows(&wanted.item)
                && let Some(old) = before(wanted)
            {
                line.earlier = pin_of(line, &wanted.facts, old, input.catalog);
            }
            if let Some(old) = input.pinned.and_then(|p| input.previous(p, wanted)) {
                input.bound(line, old);
            }
        }
        let mut resolved = resolve(
            demand,
            input.selector,
            input.supply,
            input.profile,
            input.verifier,
        );
        for wanted in input.wanted {
            let barred = wanted.facts.substitutes.iter().filter_map(|s| {
                let part = named(&s.component, &s.part.manufacturer, &s.part.mpn);
                Some((wanted.item.clone(), part, s.barred()?))
            });
            resolved.excluded.extend(barred);
        }
        let mut result = Pins {
            from: input.told(),
            ..Pins::default()
        };
        let objective = resolved.assignment.total.text();
        result.from.insert(from::OBJECTIVE.to_owned(), objective);
        let lines = resolved.demand.lines.iter().zip(&resolved.assignment.lines);
        for (wanted, (line, assigned)) in input.wanted.iter().zip(lines) {
            let old = before(wanted);
            let fixed = !bounds.allows(&wanted.item) && line.pinned.is_none();
            if let (true, Some(old)) = (fixed, old) {
                let why = misfit(&wanted.facts, old, input.catalog)
                    .unwrap_or_else(|| "it is not among the parts that fit".to_owned());
                let mut pin = Pin::solved(wanted.facts.inputs.clone(), old.clone());
                pin.unsolved = Some(why);
                result.items.insert(wanted.item.clone(), pin);
                continue;
            }
            let mut part = entry(&wanted.facts, line, assigned, old, &resolved, input.supply);
            part.inputs.clear();
            let breaks = std::mem::take(&mut part.breaks);
            let mut pin = Pin::solved(wanted.facts.inputs.clone(), part);
            pin.unsolved = match (breaks.is_empty(), &assigned.choice) {
                (false, _) => Some(breaks.join("; ")),
                (true, None) => Some(assigned.reason.clone()),
                (true, Some(_)) => None,
            };
            result.items.insert(wanted.item.clone(), pin);
        }
        if !resolved.together.is_empty() {
            for (item, broken) in input.blamed(&result) {
                if let Some(pin) = result.items.get_mut(&item).filter(|p| p.unsolved.is_none()) {
                    pin.unsolved = Some(said(&broken));
                }
            }
        }
        let mut derivation: Vec<String> = previous
            .map(|p| changes(input.catalog, p, &result))
            .unwrap_or_default()
            .iter()
            .map(|c| {
                format!(
                    "{}: {} {} → {} ({})",
                    c.path,
                    c.class,
                    or_none(&c.from),
                    or_none(&c.to),
                    c.why
                )
            })
            .collect();
        let excluded = resolved.excluded.iter();
        derivation.extend(excluded.map(|(item, mpn, why)| format!("{item}: {mpn} not taken, {why}")));
        *self.last.borrow_mut() = Some(resolved);
        Solved { result, derivation }
    }

    fn verify(&self, input: &SelectionInput<'_>, result: &Pins<LockedPart>) -> Vec<Conflict> {
        let mut out = Vec::new();
        let mut told = BTreeSet::new();
        for wanted in input.wanted {
            let pin = result.items.get(&wanted.item);
            let why = match pin {
                Some(pin) if pin.unsolved.is_some() => continue,
                Some(pin) => match &pin.result {
                    Some(part) => misfit(&wanted.facts, part, input.catalog),
                    None => Some("no part is chosen".to_owned()),
                },
                None => Some("no part is chosen".to_owned()),
            };
            if let Some(why) = why {
                told.insert(wanted.item.clone());
                out.push(Conflict {
                    item: wanted.item.clone(),
                    why,
                });
            }
        }
        let open = |item: &String| result.items.get(item).is_some_and(|p| p.unsolved.is_some());
        for (item, broken) in input.blamed(result) {
            if !open(&item) && told.insert(item.clone()) {
                out.push(Conflict {
                    why: said(&broken),
                    item,
                });
            }
        }
        for (item, why) in overclaimed(result, input.supply) {
            if told.insert(item.clone()) {
                out.push(Conflict { item, why });
            }
        }
        out
    }

    fn follow(&self, input: &SelectionInput<'_>, previous: &Pins<LockedPart>) -> Pins<LockedPart> {
        // Each with the hash it was chosen for, which tells what changed since.
        let items = input.wanted.iter().filter_map(|wanted| {
            let pin = input.earlier(previous, wanted)?;
            Some((wanted.item.clone(), pin.clone()))
        });
        Pins {
            items: items.collect(),
            ..previous.clone()
        }
    }

    fn measure(&self, input: &SelectionInput<'_>, result: &Pins<LockedPart>) -> Measure {
        // A selector that may change nothing says what the choice comes to.
        let demand = input.demand(|w| result.items.get(&w.item)?.result.clone());
        let assignment = input.selector.select(&SelectInput {
            demand: &demand,
            supply: input.supply,
            profile: input.profile,
        });
        let total = &assignment.total;
        let distinct = assignment.purchases.len() as f64 * input.profile.distinct_part;
        let lost = Most {
            available: total.unavailable,
            distinct,
            policy: total.policy,
            prefer: total.prefer,
            stock: total.stock,
        };
        let most = Most::of(input);
        let scores = most
            .terms()
            .into_iter()
            .zip(lost.terms())
            .map(|((name, most), (_, lost))| {
                let met = if most > 0.0 {
                    1.0 - (lost / most).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let of_full = round_f64_to_i64(met * f64::from(FULL)).unwrap_or(0);
                (name.to_owned(), u32::try_from(of_full).unwrap_or(0))
            });
        let cents = round_f64_to_i64((total.price + (total.parts - distinct).max(0.0)) * 10_000.0);
        Measure {
            cost: cents
                .and_then(|c| Decimal::try_new(i128::from(c), 0))
                .and_then(|c| c.checked_shift(-4)),
            scores: scores.collect(),
        }
    }
}

/// The penalties of a profile in money, by the wish they stand for.
struct Most {
    available: f64,
    distinct: f64,
    policy: f64,
    prefer: f64,
    stock: f64,
}

impl Most {
    /// The most this demand can lose: every instance with a part of its own that is as bad as it gets.
    fn of(input: &SelectionInput<'_>) -> Most {
        let lines = input.wanted.len() as f64;
        let profile = input.profile;
        let boards: f64 = input.wanted.iter().map(|w| w.boards as f64).sum();
        Most {
            available: 2.0 * profile.unavailable * lines,
            distinct: profile.distinct_part * lines,
            policy: 2.0 * profile.non_preferred * lines,
            prefer: profile.prefer * boards,
            stock: profile.stock * lines,
        }
    }

    fn terms(&self) -> [(&'static str, f64); 5] {
        [
            ("available", self.available),
            ("few parts", self.distinct),
            ("preferred values", self.prefer),
            ("preferred sources", self.policy),
            ("stock", self.stock),
        ]
    }
}

fn said(broken: &[Diagnostic]) -> String {
    let each = broken.iter().map(|d| format!("{}: {}", d.code.0, d.message));
    each.collect::<Vec<_>>().join("; ")
}

fn or_none(mpn: &str) -> &str {
    if mpn.is_empty() { "(none)" } else { mpn }
}
