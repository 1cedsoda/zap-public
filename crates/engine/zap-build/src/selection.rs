//! The parts of a design as a pinned result (docs 20, "Pinned results"): `zap.lock/select/<root>.toml`.
//!
//! Selection is an explicit solver. A build reads the parts that are pinned for its context and says what no longer fits;
//! only [`Build::select`] chooses, for `zap lock` and `zap solve select`. A project without the file has chosen nothing,
//! and nobody chooses for it unasked.
//!
//! Contexts that a campaign orders together are chosen for together, whichever of them is asked for: the demand is the
//! union of theirs, and the first of them says how offers are weighed.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{self, Code, Diagnostic, Span};
use zap_base::num::Limits;
use zap_lang::facts::production::ChangeClass as Allowed;
use zap_lang::project::Analysis;
use zap_lang::query::codes::{ASSERT_FAILED, ASSERT_UNDECIDED};
use zap_lang::query::context;
use zap_lang::query::fragment::OPEN;
use zap_lang::query::joint::{self, Joint};
use zap_lang::query::settle::Chosen;
use zap_lang::query::substitute::{self, Place};
use zap_model::Path;
use zap_solvers::board::pinned::{Asker, Outcome, outcome};
use zap_solvers::parts::{Catalog, PartId, Requirement, Source};
use zap_solvers::solver::{Ask, Bounds, Budget, PinFile, Pins, Solver, State, pins};
use zap_solvers::supply::pinned::{
    Buyer, SelectSolver, SelectionInput, Wanted, changes, lock_of, overclaimed, supply_of_result, wanted,
};
use zap_solvers::supply::select::{Judged, Relation, Resolved, unmet_needs};
use zap_solvers::supply::{
    Change, ChangeClass, Draw, Greedy, Layer, LayerName, Lock, LockedPart, Narrowed, STALE, Substitute,
    Supply, UNRATED, VIOLATED, Verifier,
};

use crate::pins::{PIN_STALE, PinWrite, Pinned, UNNAMED, unreadable};
use crate::stages::{draws, layer_name};
use crate::supply::{LockRequest, only};
use crate::target::{footprint_names, locked_supply, read};
use crate::{Build, BuildOptions};

#[cfg(test)]
mod tests;

/// The solver, and its directory in the lock.
pub const SELECT: &str = SelectSolver::ID.name;

/// The parts of the context in force and how they were come by.
#[derive(Debug)]
pub struct Selection {
    /// The module, or the modules, that parts are chosen for: the name of the pin file.
    pub subject: String,
    /// The contexts they are chosen for together.
    pub contexts: Vec<String>,
    pub outcome: Outcome,
    /// How the parts of the context in force are bought.
    pub lock: Lock,
    /// What they were chosen from, for all contexts together, without the snapshots that are gone.
    pub supply: Supply,
    /// What changed against the parts pinned before, by item.
    pub changes: Vec<Change>,
    /// The item of every instance of the context in force that is built with a part, by its path.
    pub items: BTreeMap<String, String>,
    /// The items that count on pieces of a shelf others use up, with the reason.
    pub overclaimed: Vec<(String, String)>,
    /// The search, where there was one.
    pub resolved: Option<Resolved>,
}

/// What a selection is made from; without one, what the pinned one was made from.
enum From<'a> {
    Pinned,
    Request(&'a LockRequest),
}

/// What a [`Buyer`] says of an instance.
type OfPath<'b, T> = Box<dyn Fn(&Path) -> Option<T> + 'b>;
/// The second sources of an instance.
type OfInstance<'b> = Box<dyn Fn(&Path) -> Vec<Substitute> + 'b>;
/// The pinned parts before anybody asks.
struct Before {
    subject: String,
    pinned: Pinned,
}

impl Build {
    /// The contexts whose parts are chosen together with those of this one, in the order the campaigns name them.
    fn ordered_together(&self) -> Vec<String> {
        let own = self.context_name().unwrap_or_else(|| UNNAMED.to_owned());
        let campaigns = self.campaigns();
        let mut group = BTreeSet::from([own.clone()]);
        loop {
            let before = group.len();
            for campaign in &campaigns {
                if campaign.contexts.iter().any(|c| group.contains(c)) {
                    group.extend(campaign.contexts.iter().cloned());
                }
            }
            if group.len() == before {
                break;
            }
        }
        let mut out: Vec<String> = Vec::new();
        for name in campaigns.iter().flat_map(|c| &c.contexts).chain([&own]) {
            if group.contains(name) && !out.contains(name) {
                out.push(name.clone());
            }
        }
        out
    }

    /// The builds of `contexts`; `None` for this one, and for those that have no design.
    fn siblings(&self, contexts: &[String]) -> Vec<Option<Build>> {
        let own = self.context_name().unwrap_or_else(|| UNNAMED.to_owned());
        let of = |name: &String| {
            (*name != own).then(|| {
                let options = BuildOptions {
                    context: Some(name.clone()),
                    as_written: true,
                    ..self.options().clone()
                };
                Build::new(self.files().clone(), self.root(), options)
            })
        };
        contexts.iter().map(of).collect()
    }

    fn before(&self, members: &[&Build]) -> Before {
        let mut roots: Vec<String> = Vec::new();
        for build in members {
            let design = &build.elaborated().design;
            let root = design.instance(&Path::root()).map(|i| i.type_name().to_owned());
            roots.extend(root.filter(|r| !roots.contains(r)));
        }
        let subject = roots.join("+");
        let pinned = Pinned::load(self, SELECT, &subject);
        Before { subject, pinned }
    }

    /// The parts pinned for the context in force; `None` for a root that is not the project's, for a
    /// module on its own, and where nothing has been chosen yet. An error when the file cannot be read.
    pub fn selection(&self) -> Option<&Result<Selection, Diagnostic>> {
        let written = self.as_written();
        written
            .selection
            .get_or_init(|| written.chosen(&From::Pinned, &Ask::Build, false))
            .as_ref()
    }

    /// Chooses parts, with least change unless `ask` wants otherwise; its bounds are paths, each with what is below it.
    /// [`Outcome::file`] is the pin file with them, and `explain` searches even where the pinned parts are for just this
    /// input. `None` without a design.
    pub fn select(
        &self,
        request: &LockRequest,
        ask: &Ask,
        explain: bool,
    ) -> Option<Result<Selection, Diagnostic>> {
        self.as_written().chosen(&From::Request(request), ask, explain)
    }

    /// Whether the parts pinned for this context have a component of their own among them. Read off the file: which file it
    /// is follows from the contexts, without a design.
    pub(crate) fn names_components(&self) -> bool {
        if !self.is_main() || self.module().is_some() {
            return false;
        }
        let program = self.checked();
        let own = self.context_name();
        let mut roots: Vec<String> = Vec::new();
        for name in self.ordered_together() {
            let of = match own.as_ref().is_none_or(|own| *own == name) {
                true => self.context().ok().flatten(),
                false => context::named(&program.checked.program, &name),
            };
            let values = program.values(self.outside());
            if let (_, Some((root, _))) = context::evaluate(&values, of) {
                let root = values.name(root).to_owned();
                if !roots.contains(&root) {
                    roots.push(root);
                }
            }
        }
        let Some((_, Ok(text))) = read(self.world(), &pins::path(SELECT, &roots.join("+"))) else {
            return false;
        };
        let Ok(file) = PinFile::from_text(&text) else {
            return false;
        };
        let user = pins::user(own.as_deref().unwrap_or(UNNAMED), &Path::root());
        let parts: Option<Pins<LockedPart>> = file.for_user(&user).and_then(|c| c.read());
        parts.is_some_and(|p| p.results().any(|(_, part)| !part.component.is_empty()))
    }

    /// The instances that a second source may stand for, by path, in the design as this build has it.
    fn places(&self) -> &BTreeMap<String, Place> {
        self.places.get_or_init(|| {
            let Some(design) = self.design() else {
                return BTreeMap::new();
            };
            let values = self.checked().values(self.outside());
            let places = substitute::of_design(&values, design).into_iter();
            places.map(|place| (place.at.to_string(), place)).collect()
        })
    }

    /// The second sources of the instance at `path`, of which the context allows some by name.
    pub fn substitutes(&self, path: &Path) -> Vec<Substitute> {
        let written = self.as_written();
        let Some(place) = written.places().get(&path.to_string()) else {
            return Vec::new();
        };
        let allowed = written.production().map_or(&[][..], |p| &p.selection.unrated);
        let of = place.substitutes.iter().map(|s| Substitute {
            component: s.name.clone(),
            part: PartId {
                manufacturer: s.manufacturer.clone(),
                mpn: s.mpn.clone(),
                datasheet: s.datasheet.clone(),
                source: Source::parse(&s.source).unwrap_or(Source::Unverified),
            },
            lacks: s.lacks.clone(),
            allowed: allowed.contains(&s.name),
        });
        of.collect()
    }

    /// The instance at `path` as the second source `component`.
    fn as_component(&self, path: &str, component: &str, part: &str) -> Option<Chosen> {
        if component.is_empty() {
            return None;
        }
        let place = self.places().get(path)?;
        let by = place.substitutes.iter().find(|s| s.name == component)?;
        Some(Chosen::component(&place.at, by.def, part))
    }

    /// The second sources that are pinned for this design as written.
    pub(crate) fn chosen_components(&self) -> Vec<Chosen> {
        let Some(Ok(selection)) = self.selection() else {
            return Vec::new();
        };
        let of = selection
            .lock
            .parts
            .iter()
            .filter(|(_, p)| !p.component.is_empty());
        of.filter_map(|(path, part)| self.as_component(path, &part.component, &told(part)))
            .collect()
    }

    /// What `part` puts on the board at `path`.
    fn values_at(&self, catalog: &Catalog, path: &str, part: &LockedPart) -> Vec<Chosen> {
        let fields = zap_solvers::supply::pinned::values_of(catalog, part);
        let told = told(part);
        let of = |(name, set): (&String, &zap_model::field::ValueSet)| Chosen::new(path, name, set, &told);
        let component = self.as_component(path, &part.component, &told);
        fields.iter().filter_map(of).chain(component).collect()
    }

    fn chosen(&self, from: &From<'_>, ask: &Ask, explain: bool) -> Option<Result<Selection, Diagnostic>> {
        let whole = self.is_main() && self.module().is_none();
        if !self.elaborated().elaborated || !whole {
            return None;
        }
        let contexts = self.ordered_together();
        let siblings = self.siblings(&contexts);
        let members: Vec<&Build> = siblings.iter().map(|b| b.as_ref().unwrap_or(self)).collect();
        let users: Vec<String> = contexts.iter().map(|c| pins::user(c, &Path::root())).collect();
        let own = siblings.iter().position(Option::is_none).unwrap_or(0);
        let user = users.get(own).map_or(UNNAMED, String::as_str);
        let Before { subject, pinned } = self.before(&members);
        if let Some((file, why)) = &pinned.unreadable
            && *ask != Ask::Fresh(Bounds::All)
        {
            return Some(Err(unreadable(SELECT, &subject, *file, why)));
        }
        let file = pinned.file.as_ref();
        let claim = file.and_then(|f| f.for_user(user));
        let previous: Option<Pins<LockedPart>> = claim.and_then(|c| c.read());

        let lead = members.first().copied().unwrap_or(self);
        // What parts can be had from now, and what those that are pinned were chosen from.
        let (profile, supply, known, boards) = match from {
            From::Pinned => {
                file?;
                let mut record = Lock::new(0);
                (record.supply, record.layers) = claim.map(|c| supply_of_result(&c.from)).unwrap_or_default();
                let known = match locked_supply(self.world(), &record) {
                    Ok(known) => known,
                    Err(problem) => return Some(Err(problem)),
                };
                let supply = match record.supply {
                    Some(_) => known.clone(),
                    None => stated_of(&members, &known),
                };
                (lead.selection_profile(), supply, Some(known), None)
            }
            From::Request(r) => {
                let supply = match supply_of_all(&siblings, &r.supply) {
                    Ok(supply) => supply,
                    Err(problem) => return Some(Err(problem)),
                };
                let profile = match siblings.first() {
                    Some(None) => r.profile.clone(),
                    _ => lead.selection_profile().unwrap_or_else(|| r.profile.clone()),
                };
                (Some(profile), supply, None, Some(r.boards))
            }
        };
        // Without a context nothing says how many boards there will be but the choice itself.
        let boards = boards.or_else(|| {
            let of = claim
                .filter(|_| self.context_name().is_none())?
                .from
                .get("boards")?;
            of.parse().ok()
        });
        let profile = profile.unwrap_or_default();
        let footprints: Vec<OfPath<'_, String>> = members
            .iter()
            .map(|b| Box::new(footprint_names(b.elaborated())) as Box<dyn Fn(&Path) -> _>)
            .collect();
        let drawn: Vec<OfPath<'static, Draw>> = members
            .iter()
            .map(|b| drawn(b, &supply, members.len() > 1))
            .collect();
        let substitutes: Vec<OfInstance<'_>> = members
            .iter()
            .map(|b| Box::new(|path: &Path| b.substitutes(path)) as OfInstance<'_>)
            .collect();
        let buyers: Vec<Buyer<'_>> = members
            .iter()
            .zip(&contexts)
            .zip(footprints.iter().zip(&drawn).zip(&substitutes))
            .enumerate()
            .map(
                |(i, ((build, context), ((footprint, draw), substitutes)))| Buyer {
                    context,
                    design: &build.elaborated().design,
                    footprint: &**footprint,
                    draw: &**draw,
                    substitutes: &**substitutes,
                    boards: boards
                        .filter(|_| i == own)
                        .or_else(|| build.production().map(|p| p.plan_quantity))
                        .unwrap_or(1),
                },
            )
            .collect();
        let wanted = wanted(&buyers);
        let ask = &below(ask, &wanted);
        let paths = wanted
            .iter()
            .flat_map(|w| w.uses.iter().map(move |u| (u, &w.item)));
        let items = paths
            .filter(|((at, _), _)| *at == own)
            .map(|((_, path), item)| (path.to_string(), item.clone()))
            .collect();
        let allow = |b: &&Build| b.production().map(|p| p.allow).unwrap_or_default();
        let allowed: Vec<Allowed> = members.iter().map(allow).collect();
        let catalog = self.catalog();
        let verifier = InPlace::new(&members, &wanted);
        let selector = Greedy::default();
        let input = SelectionInput {
            buyers: &buyers,
            wanted: &wanted,
            supply: &supply,
            catalog,
            profile: &profile,
            selector: &selector,
            verifier: Some(&verifier),
            allow: allowed
                .iter()
                .map(|a| class(*a))
                .min()
                .unwrap_or(ChangeClass::Breaking),
            pinned: previous.as_ref(),
        };
        let solver = SelectSolver::default();
        let asker = Asker {
            user,
            frozen: allowed.contains(&Allowed::Frozen),
            gap: self.options().solve.gap,
        };
        let (answer, mut outcome) = outcome(&solver, &input, file, ask, asker);
        // Everybody whose parts these are uses the result.
        if matches!(answer.state, State::Solved | State::Reused) {
            for user in &users {
                let now = outcome.file.as_ref().or(file);
                if let Some(next) = answer.pinned(now, SelectSolver::ID, user) {
                    outcome.file = Some(next);
                }
            }
            if let Some(file) = &mut outcome.file {
                let known = self.context_names();
                file.retain_users(|user| {
                    known.is_empty() || known.iter().any(|k| k == user) || users.iter().any(|u| u == user)
                });
            }
        }
        if explain && solver.last.borrow().is_none() {
            let objective = solver.objective(&input);
            solver.solve(
                &input,
                Some(&answer.result),
                &objective,
                &Bounds::All,
                Budget::default(),
            );
        }
        let nothing = Pins::default();
        let changes = changes(catalog, previous.as_ref().unwrap_or(&nothing), &answer.result);
        let lock = lock_of(&answer.result, &wanted, &buyers, own);
        let overclaimed = overclaimed(&answer.result, known.as_ref().unwrap_or(&supply));
        Some(Ok(Selection {
            subject,
            contexts: contexts.clone(),
            outcome,
            lock,
            supply: known.unwrap_or(supply),
            changes,
            items,
            overclaimed,
            resolved: solver.last.take(),
        }))
    }

    /// The paths the pinned parts name.
    pub(crate) fn selected_paths(&self) -> BTreeSet<Path> {
        let written = self.as_written();
        if written.elaborated().design.moves().is_empty() {
            return BTreeSet::new();
        }
        let contexts = written.ordered_together();
        let siblings = written.siblings(&contexts);
        let members: Vec<&Build> = siblings.iter().map(|b| b.as_ref().unwrap_or(written)).collect();
        written.before(&members).pinned.paths
    }

    /// `lock.violated`, `lock.stale` and `pin.stale` of the pinned parts.
    pub(crate) fn selection_findings(&self) -> Vec<Diagnostic> {
        let selection = match self.selection() {
            None => return Vec::new(),
            Some(Err(problem)) => return vec![problem.clone()],
            Some(Ok(selection)) => selection,
        };
        let written = self.as_written();
        let design = &written.elaborated().design;
        let mut out = zap_solvers::supply::check(
            design,
            &selection.lock,
            &selection.supply,
            self.catalog(),
            &footprint_names(written.elaborated()),
            &|path| written.substitutes(path),
        );
        let told: BTreeSet<String> = out
            .iter()
            .filter(|d| d.is_error())
            .filter_map(|d| d.path.clone())
            .collect();
        out.extend(unrated(written, &selection.lock, &told));
        let own: BTreeMap<&String, &String> =
            selection.items.iter().map(|(path, item)| (item, path)).collect();
        for (item, why) in &selection.overclaimed {
            let Some(path) = own.get(item) else { continue };
            // The pieces of this context alone may be too many already.
            if out.iter().any(|d| d.path.as_ref() == Some(*path)) {
                continue;
            }
            let at = Path::parse(path).and_then(|p| design.instance(&p).map(|i| i.span));
            out.push(
                Diagnostic::warning(STALE, at.unwrap_or(Span::DETACHED), why.clone())
                    .with_path((*path).clone())
                    .with_hint("run `zap lock` to divide the pieces again"),
            );
        }
        let short: BTreeSet<&String> = selection.overclaimed.iter().map(|(item, _)| item).collect();
        let conflicts = selection.outcome.conflicts.iter();
        for conflict in conflicts.filter(|c| !short.contains(&c.item)) {
            let path = conflict.item.rsplit(':').next().unwrap_or(&conflict.item);
            let at = Path::parse(path).and_then(|p| design.instance(&p).map(|i| i.span));
            // An instance without a part is `lock.stale` already.
            if let Some(at) = at.filter(|_| !told.contains(path) && selection.lock.parts.contains_key(path)) {
                out.push(
                    Diagnostic::error(
                        VIOLATED,
                        at,
                        format!("the part locked for `{path}` breaks a check: {}", conflict.why),
                    )
                    .with_path(path.to_owned())
                    .with_hint(format!("run `zap lock --update {path}` to choose again")),
                );
            }
        }
        let frozen = self.production().is_some_and(|p| p.allow == Allowed::Frozen);
        if selection.outcome.state == State::Stale && (out.is_empty() || frozen) {
            let at = design.instance(&Path::root()).map_or(Span::DETACHED, |i| i.span);
            let message = format!(
                "the parts of `{}` were chosen for something else: another number of boards, other weights or offers, \
                 or another context of the campaign",
                selection.subject
            );
            out.push(match frozen {
                true => Diagnostic::error(PIN_STALE, at, message)
                    .with_hint("take the change back, or allow it: `allow: Sourcing` in the context"),
                false => Diagnostic::warning(PIN_STALE, at, message)
                    .with_hint("choose again with least change: `zap lock`"),
            });
        }
        out
    }

    /// What does not hold in the design as written with the parts `chosen`: the errors, and the asserts nobody can decide.
    fn errors_with(&self, chosen: &[Chosen]) -> Vec<Diagnostic> {
        let mut found = self.lowered_with(chosen).map_or_else(Vec::new, |l| l.diagnostics);
        found.retain(breaks);
        found
    }

    /// Takes the undecided asserts out of `analysis` that the pinned parts decide. One that they break is `lock.violated`.
    pub(crate) fn drop_decided(&self, analysis: &mut Analysis) {
        if !analysis.diagnostics.iter().any(|d| d.code == ASSERT_UNDECIDED) {
            return;
        }
        let chosen = self.chosen_values();
        let with_parts = match chosen.is_empty() {
            true => None,
            false => self.as_written().lowered_with(&chosen),
        };
        let Some(with_parts) = with_parts else { return };
        let open = with_parts
            .diagnostics
            .iter()
            .filter(|d| d.code == ASSERT_UNDECIDED);
        let open: BTreeSet<Span> = open.map(|d| d.span).collect();
        let stays = |d: &Diagnostic| d.code != ASSERT_UNDECIDED || open.contains(&d.span);
        let before = analysis.diagnostics.len();
        analysis.program_diagnostics.retain(stays);
        analysis.diagnostics.retain(stays);
        if analysis.diagnostics.len() < before {
            // The reports are made from what is left.
            analysis.with(self.world(), Vec::new());
        }
    }
    /// The verified alternates of the pinned parts, by instance, best first: the values each would put on the board, for
    /// [`zap_lang::query::world::World::with_chosen`]. Together with [`Build::chosen_values`] for the instances that
    /// keep their part.
    pub fn alternate_values(&self) -> BTreeMap<String, Vec<(String, Vec<Chosen>)>> {
        let Some(Ok(selection)) = self.selection() else {
            return BTreeMap::new();
        };
        let catalog = self.catalog();
        let written = self.as_written();
        let of = |(path, part): (&String, &LockedPart)| {
            let alternates = part.alternates.iter().map(|a| {
                let part = LockedPart {
                    manufacturer: a.manufacturer.clone(),
                    mpn: a.mpn.clone(),
                    family: a.family.clone(),
                    component: a.component.clone(),
                    ..part.clone()
                };
                let told = match a.component.is_empty() {
                    true => a.mpn.clone(),
                    false => format!("{} {}", a.manufacturer, a.mpn),
                };
                (told, written.values_at(catalog, path, &part))
            });
            (path.clone(), alternates.collect())
        };
        let parts = selection.lock.parts.iter();
        parts.filter(|(_, p)| !p.alternates.is_empty()).map(of).collect()
    }

    /// What the pinned parts put on the board.
    pub fn chosen_values(&self) -> Vec<Chosen> {
        let Some(Ok(selection)) = self.selection() else {
            return Vec::new();
        };
        let catalog = self.catalog();
        let written = self.as_written();
        let parts = selection.lock.parts.iter();
        parts
            .flat_map(|(path, part)| written.values_at(catalog, path, part))
            .collect()
    }
}

impl Selection {
    /// The pin file to write, where it changes.
    pub fn write(&self) -> Option<PinWrite> {
        Some(PinWrite {
            path: pins::path(SELECT, &self.subject),
            text: self.outcome.file.as_ref()?.to_text(),
        })
    }
}

/// The layers that `members` state now, with the data `known` has of them. A layer that several state is as the first of
/// them says.
fn stated_of(members: &[&Build], known: &Supply) -> Supply {
    let mut layers: Vec<Layer> = Vec::new();
    for stated in members
        .iter()
        .filter_map(|b| b.production())
        .flat_map(|p| &p.supply)
    {
        let name = layer_name(stated);
        let found = known.layers().iter().find(|l| l.name.as_ref() == Some(&name));
        if let Some(found) = found.filter(|_| !has(&layers, &name)) {
            layers.push(Layer {
                only: only(stated),
                ..found.clone()
            });
        }
    }
    Supply::layered(layers)
}

/// The layers of all contexts, where the one that asks (`None`) has `own`.
fn supply_of_all(siblings: &[Option<Build>], own: &Supply) -> Result<Supply, Diagnostic> {
    if siblings.len() < 2 || !own.is_layered() {
        return Ok(own.clone());
    }
    let mut layers: Vec<Layer> = Vec::new();
    for sibling in siblings {
        let supply = match sibling {
            None => own.clone(),
            Some(build) => match build.context_supply() {
                None => continue,
                Some((supply, problems)) => match problems.into_iter().next() {
                    Some(problem) => return Err(problem),
                    None => supply,
                },
            },
        };
        for layer in supply.layers() {
            if layer.name.as_ref().is_none_or(|name| !has(&layers, name)) {
                layers.push(layer.clone());
            }
        }
    }
    Ok(Supply::layered(layers))
}

fn has(layers: &[Layer], name: &LayerName) -> bool {
    layers.iter().any(|l| l.name.as_ref() == Some(name))
}

/// Who assembles each part of `build` and from which layers. Where the `supply` is that of several contexts, a part no
/// stage places comes from the layers of its own.
fn drawn(build: &Build, supply: &Supply, several: bool) -> OfPath<'static, Draw> {
    let layered = build
        .production()
        .filter(|p| supply.is_layered() && !p.supply.is_empty());
    let placed = layered.map(draws).unwrap_or_default();
    let rest = layered.filter(|_| several).map(|p| {
        let mut layers: Vec<LayerName> = Vec::new();
        for name in p.supply.iter().map(layer_name) {
            if !layers.contains(&name) {
                layers.push(name);
            }
        }
        Draw {
            by: String::new(),
            layers,
        }
    });
    Box::new(move |path| placed.get(path).or(rest.as_ref()).cloned())
}

/// `ask` with the items that are at or below its paths.
fn below(ask: &Ask, wanted: &[Wanted<'_>]) -> Ask {
    let items = |bounds: &Bounds| match bounds {
        Bounds::All => Bounds::All,
        Bounds::Only(paths) => {
            let paths: Vec<Path> = paths.iter().filter_map(|p| Path::parse(p)).collect();
            let named = |w: &&Wanted<'_>| {
                w.uses
                    .iter()
                    .any(|(_, at)| paths.iter().any(|p| at.starts_with(p)))
            };
            Bounds::Only(wanted.iter().filter(named).map(|w| w.item.clone()).collect())
        }
    };
    match ask {
        Ask::Build => Ask::Build,
        Ask::Read => Ask::Read,
        Ask::Solve(bounds) => Ask::Solve(items(bounds)),
        Ask::Fresh(bounds) => Ask::Fresh(items(bounds)),
    }
}
/// The part in a message.
fn told(part: &LockedPart) -> String {
    match part.component.is_empty() {
        true => format!("selected part {}", part.mpn),
        false => format!("selected part {} {}", part.manufacturer, part.mpn),
    }
}

/// `lock.unrated` for the chosen second sources that say less than the part they stand for, without the instances that
/// have an error already.
fn unrated(written: &Build, lock: &Lock, told: &BTreeSet<String>) -> Vec<Diagnostic> {
    let design = &written.elaborated().design;
    let mut out = Vec::new();
    for (path, part) in &lock.parts {
        if part.component.is_empty() || told.contains(path) {
            continue;
        }
        let Some(at) = Path::parse(path) else { continue };
        let substitutes = written.substitutes(&at);
        let of = substitutes.iter().find(|s| s.component == part.component);
        let Some(of) = of.filter(|s| !s.lacks.is_empty()) else {
            continue;
        };
        let span = design.instance(&at).map_or(Span::DETACHED, |i| i.span);
        let message = format!(
            "`{path}` is bought as `{}` ({}), which does not state {}: nothing checks that",
            of.component,
            of.part,
            of.lacks.join(", ")
        );
        out.push(
            Diagnostic::warning(UNRATED, span, message)
                .with_path(path.clone())
                .with_hint(format!(
                    "write what its datasheet says into `{}`, or take the component out of `unrated` and run `zap lock`",
                    of.component
                )),
        );
    }
    out
}

/// How far the change class of a context lets a chosen part change.
fn class(allow: Allowed) -> ChangeClass {
    match allow {
        Allowed::Frozen => ChangeClass::Unchanged,
        Allowed::Sourcing => ChangeClass::Sourcing,
        Allowed::Value => ChangeClass::Compatible,
        Allowed::Geometry | Allowed::Structural => ChangeClass::Breaking,
    }
}

fn breaks(found: &Diagnostic) -> bool {
    found.is_error() || found.code == ASSERT_UNDECIDED
}

/// An assert that several instances decide together, by their items.
struct Together {
    joint: Joint,
    reads: Vec<(String, String)>,
}

/// What the parts of several instances have to hold together, in every design; what contexts share is there once.
fn relations(members: &[&Build], wanted: &[Wanted<'_>]) -> Vec<Box<dyn Relation>> {
    let mut out: Vec<Box<dyn Relation>> = Vec::new();
    let mut known = BTreeSet::new();
    for (at, build) in members.iter().enumerate() {
        let Some(design) = build.design() else { continue };
        let mut parts = BTreeMap::new();
        let mut items: BTreeMap<String, &str> = BTreeMap::new();
        for w in wanted.iter().filter(|w| !w.decides().is_empty()) {
            for (_, path) in w.uses.iter().filter(|(member, _)| *member == at) {
                parts.insert(path.to_string(), w.decides());
                items.insert(path.to_string(), &w.item);
            }
        }
        let values = build.checked().values(build.outside());
        for joint in joint::of_design(&values, design, &parts) {
            let reads = joint.reads().iter();
            let reads = reads.map(|(path, field)| Some(((*items.get(path)?).to_owned(), field.clone())));
            let Some(reads) = reads.collect::<Option<Vec<_>>>() else {
                continue;
            };
            let one = Together { joint, reads };
            if known.insert((one.joint.span, one.key())) {
                out.push(Box::new(one));
            }
        }
    }
    out
}

impl Relation for Together {
    fn reads(&self) -> &[(String, String)] {
        &self.reads
    }

    fn judge(&self, sets: &[Limits], is_wide: bool) -> Judged {
        let joint::Judged { holds, miss, off } = self.joint.judge(sets, is_wide);
        Judged { holds, miss, off }
    }

    fn width(&self) -> Option<f64> {
        self.joint.width()
    }

    fn told(&self, sets: &[Limits]) -> String {
        self.joint.told(sets)
    }

    fn fault(&self, message: String) -> Diagnostic {
        let message = match &self.joint.because {
            Some(why) => format!("{message} ({why})"),
            None => message,
        };
        Diagnostic::error(ASSERT_FAILED, self.joint.span, message)
    }

    fn key(&self) -> String {
        format!("{:?} {}", self.reads, self.joint.key())
    }
}

/// Whether `found` is an assert that is open only for values in `lacked`: a second source that the context allows although
/// it does not state them leaves it undecided, which is not for selection to refuse.
fn rests_on(found: &Diagnostic, lacked: &BTreeSet<String>) -> bool {
    let Some(diag::Value::List(open)) = found.arg(OPEN).filter(|_| found.code == ASSERT_UNDECIDED) else {
        return false;
    };
    open.iter()
        .all(|value| matches!(value, diag::Value::Path(path) if lacked.contains(path)))
}

type Needs = BTreeMap<String, Vec<Requirement>>;
/// An item and the second source in its place.
type Asked = (String, String);
/// Judges parts in the designs they are for: what breaks in each with them and does not without.
struct InPlace<'b> {
    members: Vec<(&'b Build, BTreeSet<(Code, Span)>)>,
    /// Where each item is, by member.
    uses: BTreeMap<&'b str, Vec<(usize, String)>>,
    relations: Vec<Box<dyn Relation>>,
    /// What the last second sources asked for, by item and component.
    needs: RefCell<Option<(Vec<Asked>, Needs)>>,
}

impl<'b> InPlace<'b> {
    fn new(members: &[&'b Build], wanted: &'b [Wanted<'_>]) -> InPlace<'b> {
        let errors = |build: &'b Build| -> BTreeSet<(Code, Span)> {
            let rules = build.judged().into_iter().flat_map(|j| &j.found);
            let found = build.elaborated().diagnostics.iter().chain(rules);
            found.filter(|d| breaks(d)).map(|d| (d.code, d.span)).collect()
        };
        let places = |w: &Wanted<'_>| w.uses.iter().map(|(at, path)| (*at, path.to_string())).collect();
        InPlace {
            members: members.iter().map(|build| (*build, errors(build))).collect(),
            uses: wanted.iter().map(|w| (w.item.as_str(), places(w))).collect(),
            relations: relations(members, wanted),
            needs: RefCell::default(),
        }
    }

    /// The results that the second sources among `narrowed` do not state in the design `i`, by path. Only those that the
    /// context allows come this far.
    fn lacked(&self, i: usize, narrowed: &[Narrowed]) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for one in narrowed.iter().filter(|n| !n.component.is_empty()) {
            let uses = self.uses.get(one.instance.as_str()).into_iter().flatten();
            for (_, path) in uses.filter(|(at, _)| *at == i) {
                let place = self.members[i].0.places().get(path);
                let of = place.and_then(|p| p.substitutes.iter().find(|s| s.name == one.component));
                let lacks = of.into_iter().flat_map(|s| &s.lacks);
                let results = lacks.filter_map(|l| l.strip_prefix('`')?.strip_suffix('`'));
                out.extend(results.map(|name| format!("{path}.{name}")));
            }
        }
        out
    }
}

impl Verifier for InPlace<'_> {
    fn relations(&self) -> &[Box<dyn Relation>] {
        &self.relations
    }
    fn verify(&self, narrowed: &[Narrowed]) -> Vec<Diagnostic> {
        let mut out = unmet_needs(narrowed, &self.needs(narrowed));
        for (i, (build, known)) in self.members.iter().enumerate() {
            let mut chosen = Vec::new();
            for one in narrowed {
                let uses = self.uses.get(one.instance.as_str()).into_iter().flatten();
                for (_, path) in uses.filter(|(at, _)| *at == i) {
                    let part = format!("selected part {}", one.part);
                    let of = one.fields.iter();
                    chosen.extend(of.filter_map(|(name, set)| Chosen::new(path, name, set, &part)));
                    chosen.extend(build.as_component(path, &one.component, &part));
                }
            }
            if chosen.is_empty() {
                continue;
            }
            let lacked = self.lacked(i, narrowed);
            for found in build.errors_with(&chosen) {
                let key = (found.code, found.span);
                let is_new = !known.contains(&key) && !out.iter().any(|d| (d.code, d.span) == key);
                if is_new && !rests_on(&found, &lacked) {
                    out.push(found);
                }
            }
        }
        out
    }

    fn needs(&self, narrowed: &[Narrowed]) -> Needs {
        let of = narrowed.iter().filter(|n| !n.component.is_empty());
        let asked: Vec<_> = of.map(|n| (n.instance.clone(), n.component.clone())).collect();
        if asked.is_empty() {
            return Needs::new();
        }
        if let Some((_, known)) = self.needs.borrow().as_ref().filter(|(of, _)| *of == asked) {
            return known.clone();
        }
        let mut out = Needs::new();
        for (i, (build, _)) in self.members.iter().enumerate() {
            let here = |item: &str| {
                let uses = self.uses.get(item).into_iter().flatten();
                uses.filter(|(at, _)| *at == i).map(|(_, path)| path)
            };
            let chosen: Vec<Chosen> = asked
                .iter()
                .flat_map(|(item, by)| here(item).filter_map(move |path| build.as_component(path, by, by)))
                .collect();
            let Some(lowered) = build.lowered_with(&chosen).filter(|_| !chosen.is_empty()) else {
                continue;
            };
            for item in self.uses.keys() {
                let paths = here(item).filter_map(|path| Path::parse(path));
                let of = paths.filter_map(|path| Requirement::of(&lowered.design, &path));
                for req in of {
                    out.entry((*item).to_owned()).or_default().push(req);
                }
            }
        }
        *self.needs.borrow_mut() = Some((asked, out.clone()));
        out
    }
}
