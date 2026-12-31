//! The parts of a design against its supply: how they are bought ([`LockSupplier`]) and the lock a
//! design gets ([`Build::lock`]), its choices checked in the design itself.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_base::files::LOCK_PARTS;
use zap_base::world::Root;
use zap_io::gerber::bom::{BomSupplier, BomSupply, Chosen, PartName};
use zap_lang::facts::production::SupplyLayer;
use zap_model::Path;
use zap_solvers::solver::{Ask, Bounds, State};
use zap_solvers::supply::{
    Layer, LayerKind, LayerName, Lock, Locked, LockedOffer, LockedPart, OfferId, Profile, SUPPLY_DIR, Supply,
    SupplyError, priced,
};

use crate::Build;
use crate::pins::PinWrite;
use crate::selection::Selection;
use crate::stages::layer_name;
use crate::target::{SUPPLY_MISSING, snapshot};

/// The pinned parts and the snapshots they were chosen from, as the supplier of the BOM's purchase columns.
#[derive(Clone, Debug)]
pub struct LockSupplier {
    pub lock: Lock,
    pub supply: Supply,
    /// The parts that the source names, by instance: a second source stands in their place in the design.
    pub named: BTreeMap<String, PartName>,
}

impl BomSupplier for LockSupplier {
    fn supply(&self, references: &[String]) -> Option<BomSupply> {
        let line = zap_solvers::supply::supply_of(&self.lock, &self.supply, references, self.lock.boards)?;
        let on_shelves = || {
            let parts = references.iter().filter_map(|r| self.lock.parts.get(r));
            let names: BTreeSet<&str> = parts.flat_map(|p| p.shelves.keys().map(String::as_str)).collect();
            names.into_iter().collect::<Vec<_>>().join(", ")
        };
        Some(BomSupply {
            manufacturer: line.manufacturer,
            mpn: line.mpn,
            distributor: match line.distributor.is_empty() {
                true => on_shelves(),
                false => line.distributor,
            },
            sku: line.sku,
            ordered: line.ordered,
            currency: line.currency,
            unit_price: line.unit_price.map(|p| p.to_string()),
            extended_price: line.extended_price.map(|p| p.to_string()),
            alternates: shared_alternates(&self.lock, references),
        })
    }

    fn chosen(&self, reference: &str) -> Option<Chosen> {
        let part = self.lock.parts.get(reference).filter(|p| !p.mpn.is_empty())?;
        let offer = part.offer.as_ref();
        Some(Chosen {
            part: name_of(part),
            named: self.named.get(reference).cloned(),
            source: offer.map_or_else(String::new, |o| {
                format!("{} {} {}", o.layer, o.distributor, o.sku)
            }),
        })
    }
}

/// The alternates every one of `references` has in the lock, in the first one's order, as
/// `Manufacturer MPN`.
fn shared_alternates(lock: &Lock, references: &[String]) -> Vec<String> {
    let alternates = |r: &String| -> Vec<String> {
        lock.parts
            .get(r)
            .map(|p| {
                p.alternates
                    .iter()
                    .map(|a| format!("{} {}", a.manufacturer, a.mpn))
                    .collect()
            })
            .unwrap_or_default()
    };
    let Some((first, rest)) = references.split_first() else {
        return Vec::new();
    };
    let mut shared = alternates(first);
    for r in rest {
        let own = alternates(r);
        shared.retain(|a| own.contains(a));
    }
    shared
}

/// What a lock is made from besides the design.
#[derive(Clone, Debug)]
pub struct LockRequest {
    /// The lock to honour.
    pub previous: Option<Lock>,
    /// What parts can be had from ([`Build::context_supply`], or one snapshot).
    pub supply: Supply,
    /// Which instances are chosen again although their locked part fits ([`LockOptions::update`]).
    pub update: Option<Vec<Path>>,
    pub boards: u64,
    pub profile: Profile,
}

/// A new lock.
#[derive(Debug)]
pub struct NewLock {
    pub locked: Locked,
    /// How the parts were chosen. Its lock, changes and search are those of `locked`, whose search and changes go by
    /// [`Selection::items`].
    pub selection: Selection,
    /// The pin files of the designators.
    designators: Vec<PinWrite>,
}

impl NewLock {
    /// The files of the lock: the pin files of the parts and of the designators, and `parts.toml` with the modules.
    pub fn writes(&self) -> Result<Vec<PinWrite>, SupplyError> {
        let rest = Lock {
            modules: self.locked.lock.modules.clone(),
            ..Lock::new(0)
        };
        let rest = PinWrite {
            path: LOCK_PARTS.to_owned(),
            text: rest.to_toml()?,
        };
        let pinned = self.selection.write().into_iter();
        Ok(pinned.chain(self.designators.clone()).chain([rest]).collect())
    }

    /// The name of the instance at `path` in the search.
    pub fn item<'a>(&'a self, path: &'a str) -> &'a str {
        self.selection.items.get(path).map_or(path, String::as_str)
    }
}

impl Build {
    /// How the context in force weighs offers, as the profile of a selection; `None` without a design. The rest of the
    /// objective keeps its defaults.
    pub fn selection_profile(&self) -> Option<Profile> {
        let production = self.production()?;
        let of = &production.selection;
        Some(Profile {
            name: production
                .context
                .clone()
                .unwrap_or_else(|| Profile::default().name),
            prefer: of.rate,
            distributors: of.distributors.clone(),
            fees: of.fees.clone(),
            ..Profile::default()
        })
    }
    /// The supply layers of the context in force, each with its newest snapshot, and the errors about those that have
    /// none or cannot be read; `None` where the context states no `supply`.
    pub fn context_supply(&self) -> Option<(Supply, Vec<Diagnostic>)> {
        let production = self.production().filter(|p| !p.supply.is_empty())?;
        let at = production.supply_at.unwrap_or(Span::DETACHED);
        let newest = self.newest_snapshots();
        let mut problems = Vec::new();
        let mut layers: Vec<Layer> = Vec::new();
        for stated in &production.supply {
            let name = layer_name(stated);
            if layers.iter().any(|l| l.name.as_ref() == Some(&name)) {
                continue;
            }
            let Some(file) = newest.get(&name.dir()) else {
                let message = format!(
                    "the supply layer `{name}` has no data: no `{}/<date>.json`",
                    name.dir()
                );
                problems.push(Diagnostic::error(SUPPLY_MISSING, at, message).with_hint(how_to_get(&name)));
                continue;
            };
            match snapshot(self.world(), file) {
                Ok(Some(snapshot)) => layers.push(Layer {
                    name: Some(name),
                    only: only(stated),
                    file: file.clone(),
                    snapshot,
                }),
                Ok(None) => {}
                Err(problem) => problems.push(problem),
            }
        }
        Some((Supply::layered(layers), problems))
    }

    /// The newest supply data there is: the layers of the context, else the last snapshot of the project. What cannot be
    /// read is told by the checks.
    pub fn market(&self) -> Supply {
        if let Some((supply, _)) = self.context_supply() {
            return supply;
        }
        let newest = self.newest_snapshots().remove(SUPPLY_DIR);
        let read = newest.and_then(|file| Some((file.clone(), snapshot(self.world(), &file).ok()??)));
        Supply::flat(read)
    }
    /// The last snapshot by name, so by date, of every directory of the project.
    fn newest_snapshots(&self) -> BTreeMap<String, String> {
        let world = self.files();
        let files = world.files().unwrap_or_default().into_iter();
        let mut out: BTreeMap<String, String> = BTreeMap::new();
        for at in files
            .filter_map(|id| world.path(id))
            .filter(|p| p.root == Root::Project)
        {
            let path = at.path.as_str();
            let Some((dir, _)) = path.rsplit_once('/').filter(|_| path.ends_with(".json")) else {
                continue;
            };
            let newest = out.entry(dir.to_owned()).or_default();
            if newest.as_str() < path {
                path.clone_into(newest);
            }
        }
        out
    }
    /// A part for every instance, each choice checked by building the design with it ([`Build::select`]). `None` where the
    /// design has no pinned parts. An error when what is pinned cannot be read.
    pub fn lock(&self, request: &LockRequest) -> Option<Result<NewLock, Diagnostic>> {
        let ask = match &request.update {
            None => Ask::Solve(Bounds::All),
            Some(paths) if paths.is_empty() => Ask::Fresh(Bounds::All),
            Some(paths) => Ask::Fresh(Bounds::Only(paths.iter().map(Path::to_string).collect())),
        };
        Some(self.select(request, &ask, true)?.map(|mut selection| {
            let mut lock = std::mem::replace(&mut selection.lock, Lock::new(0));
            lock.modules = crate::modules::to_lock(&self.modules());
            let locked = Locked {
                lock,
                resolved: selection.resolved.take().unwrap_or_default(),
                changes: std::mem::take(&mut selection.changes),
            };
            NewLock {
                locked,
                selection,
                designators: self.designator_writes(),
            }
        }))
    }
}

/// Chosen parts that cannot be bought as they were chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lost {
    /// The instances, in path order.
    pub paths: Vec<String>,
    pub part: PartName,
    /// How it is bought, or was as long as it had an offer (`JLCPCB C105872`); empty where it never had one.
    pub was: String,
    /// The pieces in stock, where it is still offered but not in the number that is needed.
    pub left: Option<u64>,
    pub instead: Instead,
}

/// What would take the place of a [`Lost`] part.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Instead {
    /// Choosing again takes this part, bought so.
    Part(PartName, String),
    /// Nothing else that fits is offered.
    Nothing,
    /// The context allows no change of its parts.
    Frozen,
}

fn offer_text(offer: &LockedOffer) -> String {
    format!("{} {}", offer.distributor, offer.sku)
}

impl Build {
    /// The parts of `kept` that `request` has no offer or not enough pieces for, with what choosing them again would
    /// take. `kept` is the lock with the least change ([`Build::lock`]).
    pub fn lost(&self, request: &LockRequest, kept: &NewLock) -> Result<Vec<Lost>, Diagnostic> {
        if !request.supply.is_known() {
            return Ok(Vec::new());
        }
        let lock = &kept.locked.lock;
        let before = request.previous.as_ref().map(|l| &l.parts);
        // The pieces there are of what cannot be bought; none without an offer.
        let mut stock: BTreeMap<String, Option<u64>> = BTreeMap::new();
        for line in priced(lock, &request.supply, lock.boards) {
            if line.on_hand >= line.needed || line.in_stock == Some(true) {
                continue;
            }
            for path in line.references {
                let offer = lock.parts.get(&path).and_then(|p| p.offer.as_ref());
                let offer = offer.and_then(|o| request.supply.find(&OfferId::from(o)));
                stock.insert(path, offer.map(|o| o.stock));
            }
        }
        if stock.is_empty() {
            return Ok(Vec::new());
        }
        let is_frozen = kept.selection.outcome.state == State::Stale;
        let paths: Vec<Path> = stock.keys().filter_map(|p| Path::parse(p)).collect();
        let again = LockRequest {
            previous: Some(lock.clone()),
            update: Some(paths),
            ..request.clone()
        };
        let again = (!is_frozen).then(|| self.lock(&again)).flatten().transpose()?;
        let mut out: Vec<Lost> = Vec::new();
        for (path, left) in stock {
            let Some(part) = lock.parts.get(&path) else {
                continue;
            };
            let next = again.as_ref().and_then(|l| l.locked.lock.parts.get(&path));
            let next = next.filter(|n| (&n.manufacturer, &n.mpn) != (&part.manufacturer, &part.mpn));
            let offer = next.and_then(|n| Some((n, n.offer.as_ref()?)));
            let had = match left {
                Some(_) => part.offer.as_ref(),
                None => before.and_then(|b| b.get(&path)?.offer.as_ref()),
            };
            let lost = Lost {
                paths: vec![path],
                part: name_of(part),
                was: had.map(offer_text).unwrap_or_default(),
                left,
                instead: match offer {
                    _ if is_frozen => Instead::Frozen,
                    Some((next, offer)) => {
                        let price = format!("{} {} each", offer.unit_price, offer.currency);
                        Instead::Part(name_of(next), format!("{}, {price}", offer_text(offer)))
                    }
                    None => Instead::Nothing,
                },
            };
            let same = |l: &&mut Lost| {
                (&l.part, &l.was, l.left, &l.instead) == (&lost.part, &lost.was, lost.left, &lost.instead)
            };
            match out.iter_mut().find(same) {
                Some(known) => known.paths.extend(lost.paths),
                None => out.push(lost),
            }
        }
        Ok(out)
    }
}

fn name_of(part: &LockedPart) -> PartName {
    PartName {
        manufacturer: part.manufacturer.clone(),
        mpn: part.mpn.clone(),
    }
}
/// The distributors a stated layer is limited to; empty for all.
pub(crate) fn only(stated: &SupplyLayer) -> Vec<String> {
    match stated {
        SupplyLayer::Distributors(of) => of.clone(),
        _ => Vec::new(),
    }
}

fn how_to_get(layer: &LayerName) -> String {
    match layer.kind {
        LayerKind::Shelf => {
            format!("import a list of `mpn,quantity` with `zap supply import parts.csv --layer {layer}`")
        }
        LayerKind::JlcpcbPrivate => {
            format!(
                "export the parts list of the account and import it with `zap supply import parts.csv --layer {layer}`"
            )
        }
        LayerKind::Jlcpcb | LayerKind::Distributors => {
            format!("fetch it with `zap supply fetch --layer {layer}`")
        }
    }
}
