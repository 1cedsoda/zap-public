//! How a build draws its schematic sheets: with which options, and where the symbols lie ([`Build::arrangement`]). The
//! drawing itself is made above this crate.
//!
//! The arrangement of a sheet is a pinned result (docs 20, "Pinned results"), `zap.lock/arrange/<Module>.toml`:
//! a build arranges a sheet from its pins and [`Build::pin_writes`] says what to keep. Every sheet of the design uses the
//! file of its module, each under its own name (`Proto:psu`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, PoisonError};

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::Nm;
use zap_geom::schematic::DesignNets;
use zap_lang::facts::codes::SCH_INVALID;
use zap_lang::outcome::Elaborated;
use zap_model::schematic::PinRole;
use zap_model::{AffinityEnd, AffinityKind, Design, Designators, Moves, Path, Value};
use zap_solvers::board::pinned::{Asker, Wanted};
use zap_solvers::schematic::Layouts;

use zap_solvers::schematic::pinned::{ArrangeSolver, Arrangement, arrange};
use zap_solvers::solver::{PinFile, Solver, State, pins};

use crate::Build;
use crate::pins::{PIN_STALE, PinWrite, Pinned, UNNAMED, unreadable};
use crate::target::read;

#[cfg(test)]
mod tests;

/// The solver, and its directory in the lock.
pub const ARRANGE: &str = ArrangeSolver::ID.name;

/// What the arrangement of a sheet reads besides the design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrangedFrom {
    pins: Option<PinsRead>,
    wanted: Option<Wanted>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PinsRead {
    /// Of the file as it is written; the paths in it follow the moves of the design.
    text: Option<Result<String, String>>,
    moves: Moves,
    context: Option<String>,
    frozen: bool,
}

impl Build {
    /// What [`Build::arrangement`] reads of the project for `sheet` besides the design.
    pub fn arranged_from(&self, sheet: &Path) -> ArrangedFrom {
        let pins = self.pins().and_then(|set| {
            let path = pins::path(ARRANGE, &self.arranged_module(sheet)?);
            Some(PinsRead {
                text: read(self.world(), &path).map(|(_, text)| text),
                moves: self.elaborated().design.moves().clone(),
                context: self.context_name(),
                frozen: set.frozen,
            })
        });
        ArrangedFrom {
            pins,
            wanted: self.options().solve.arrange.clone(),
        }
    }

    /// Takes the arrangement an earlier build made of the sheet `sheet`, where the two builds have the same sheet and the
    /// same [`Build::arranged_from`]. Without effect once this build has one.
    pub fn adopt_arrangement(&self, sheet: &Path, arrangement: Arc<Arrangement>) {
        let mut made = self.arrangements.lock().unwrap_or_else(PoisonError::into_inner);
        made.entry(sheet.clone()).or_insert(arrangement);
    }

    /// Has the sheet `sheet` arranged from `arrangement`, which an earlier build made from the pins `from` and nobody has
    /// written yet, as long as the pins are the same. A session writes them a moment after an edit; without this an edit
    /// before that would arrange the sheet from pins that do not know the last one. Without effect on an arrangement this
    /// build has already.
    pub fn arrange_after(&self, sheet: &Path, from: ArrangedFrom, arrangement: Arc<Arrangement>) {
        let mut before = self
            .arranged_before
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        before.insert(sheet.clone(), (from, arrangement));
    }

    /// The pins of [`Build::arrange_after`] where they are later than `file`.
    fn unwritten(&self, sheet: &Path, file: Option<&PinFile>) -> Option<PinFile> {
        let before = self
            .arranged_before
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (from, arrangement) = before.get(sheet)?.clone();
        drop(before);
        // Without pins nobody ever writes them, and the sheet is arranged from nothing each time.
        let same = from.pins.is_some() && from.wanted.is_none() && from == self.arranged_from(sheet);
        same.then(|| arrangement.pinned(file)).flatten()
    }

    /// Takes the layouts earlier builds made of the sheet `sheet`, whatever changed since: one is used only where the sheet
    /// reads the same. Without effect on an arrangement this build has already.
    pub fn adopt_layouts(&self, sheet: &Path, layouts: Arc<Layouts>) {
        let mut kept = self.layouts.lock().unwrap_or_else(PoisonError::into_inner);
        kept.insert(sheet.clone(), layouts);
    }

    /// The sheets of the design: the root's and that of every instance that is no part.
    pub fn sheets(&self) -> Vec<Path> {
        let e = self.elaborated();
        if !e.elaborated {
            return Vec::new();
        }
        let blocks = e.design.instances().iter().filter(|(path, instance)| {
            !path.is_root() && !e.design.component(&instance.def).is_some_and(|c| c.part)
        });
        let blocks = blocks.map(|(path, _)| path.clone());
        [Path::root()].into_iter().chain(blocks).collect()
    }
    /// The module whose pins `sheet` uses.
    fn arranged_module(&self, sheet: &Path) -> Option<String> {
        Some(self.elaborated().design.instance(sheet)?.type_name().to_owned())
    }

    /// Where the symbols of `sheet` lie, from the pins; what the options of the build want solved is solved.
    pub fn arrangement(&self, sheet: &Path) -> Arc<Arrangement> {
        let cached = self.arrangements.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = cached.get(sheet) {
            return Arc::clone(found);
        }
        drop(cached);
        let made = Arc::new(self.arranged(sheet));
        let mut cached = self.arrangements.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(cached.entry(sheet.clone()).or_insert(made))
    }

    /// [`Build::arrangement`] with the designators a view shows, which may be those of another context.
    pub fn labelled_arrangement(&self, sheet: &Path, designators: &Designators) -> Arc<Arrangement> {
        let own = self.arrangement(sheet);
        if self.setup().designators.as_ref() == Some(designators) {
            return own;
        }
        Arc::new(own.with_designators(designators))
    }
    fn arranged(&self, sheet: &Path) -> Arrangement {
        let e = self.elaborated();
        let shared = self
            .sheet_options
            .get_or_init(|| labelled_options(e, self.setup().designators.as_ref()));
        // Only the texts of the sheet's own parts: those of the whole design for each sheet take a minute on a design of a
        // thousand sheets.
        let below = e.design.instances().range(sheet.clone()..).map(|(path, _)| path);
        let own = below
            .take_while(|path| path.starts_with(sheet))
            .filter(|path| path.scope().as_ref() == Some(sheet));
        let options = zap_model::schematic::Options {
            params: param_texts(&e.design, own),
            ..shared.clone()
        };
        let pinned = self.pins().and(self.arranged_module(sheet));
        let pinned = pinned.map(|module| Pinned::load(self, ARRANGE, &module));
        let file = pinned.as_ref().and_then(|p| p.file.as_ref());
        let unwritten = self.unwritten(sheet, file);
        let wanted = self.options().solve.arrange.as_ref();
        // What the command line names is on one sheet, and the others are not asked.
        let wanted = wanted.filter(|w| w.only.is_empty() || w.only.iter().any(|name| on(sheet, name)));
        let ask = Wanted::ask(wanted, Clone::clone);
        let context = self.context_name();
        let kept = || self.layouts.lock().unwrap_or_else(PoisonError::into_inner);
        let layouts = kept().get(sheet).cloned().unwrap_or_default();
        arrange(
            &DesignNets::new(&e.design).with_symbols(&e.symbols),
            sheet,
            options,
            unwritten.as_ref().or(file),
            &ask,
            Asker {
                user: &pins::user(context.as_deref().unwrap_or(UNNAMED), sheet),
                frozen: self.pins().is_some_and(|p| p.frozen),
                gap: false,
            },
            layouts,
        )
    }

    /// The pin files of the sheets that were arranged so far, of all of them where arranging was asked for.
    pub fn arrangement_writes(&self) -> Vec<PinWrite> {
        if self.pins().is_none() {
            return Vec::new();
        }
        let wanted = self.options().solve.arrange.as_ref();
        if wanted.is_some() {
            for sheet in self.sheets() {
                self.arrangement(&sheet);
            }
        }
        let made = self
            .arrangements
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut files: BTreeMap<String, Vec<(Path, Arc<Arrangement>)>> = BTreeMap::new();
        for (sheet, arrangement) in made {
            if let Some(module) = self.arranged_module(&sheet) {
                files.entry(module).or_default().push((sheet, arrangement));
            }
        }
        let contexts = self.context_names();
        let own = self.context_name().unwrap_or_else(|| UNNAMED.to_owned());
        let anew = wanted.is_some_and(|w| w.fresh && w.only.is_empty());
        let design = &self.elaborated().design;
        let mut out = Vec::new();
        for (module, sheets) in files {
            let pinned = Pinned::load(self, ARRANGE, &module);
            if pinned.unreadable.is_some() && !anew {
                continue;
            }
            let mut file = pinned.file.clone();
            for (_, arrangement) in &sheets {
                if let Some(next) = arrangement.pinned(file.as_ref()) {
                    file = Some(next);
                }
            }
            let Some(mut file) = file.filter(|f| Some(f) != pinned.file.as_ref()) else {
                continue;
            };
            file.retain_users(|user| {
                let (context, sheet) = user.split_once(':').unwrap_or((user, ""));
                let known = match contexts.is_empty() {
                    true => context == UNNAMED,
                    false => contexts.iter().any(|c| c == context),
                };
                let there = || Path::parse(sheet).is_some_and(|s| design.instance(&s).is_some());
                known && (sheet.is_empty() || context != own || there())
            });
            out.push(PinWrite {
                path: pins::path(ARRANGE, &module),
                text: file.to_text(),
            });
        }
        out
    }

    /// `sch.invalid` for the relations that the symbols of their sheet do not meet, or only on top of each other: they
    /// contradict each other, or what is stated. Only sheets with relations are laid out for it.
    pub(crate) fn sheet_findings(&self) -> Vec<Diagnostic> {
        let e = self.elaborated();
        let stated = |p: &Path| e.schematic.placements.get(p).map(|p| p.position);
        // One between stated positions is reported where it is lowered.
        let mut open: BTreeMap<Path, Vec<usize>> = BTreeMap::new();
        for (i, (rule, _)) in e.schematic.relations.iter().enumerate() {
            let first = rule.parts().into_iter().next();
            if let Some(sheet) = first.map(|p| p.owner(|p| e.design.instance(p).is_some()))
                && rule.admits(stated, Nm::ZERO)
            {
                open.entry(sheet).or_default().push(i);
            }
        }
        let mut out = Vec::new();
        for (sheet, rules) in open {
            let arrangement = self.arrangement(&sheet);
            let nets = DesignNets::new(&e.design).with_symbols(&e.symbols);
            let laid = arrangement.lay_out(&nets, &sheet);
            let options = arrangement.options();
            let unmet = zap_solvers::schematic::unmet(&laid, options);
            let mut told: BTreeSet<usize> = unmet.iter().copied().collect();
            for (i, a, b) in zap_solvers::schematic::stacked(&laid, options) {
                let relation = e.schematic.relations.get(i).filter(|_| rules.contains(&i));
                if let Some((_, span)) = relation.filter(|_| told.insert(i)) {
                    let message =
                        format!("with this relation the symbols of `{a}` and `{b}` lie on each other");
                    let hint =
                        "no free place near them meets the relations; leave more room or fewer relations";
                    out.push(Diagnostic::error(SCH_INVALID, *span, message).with_hint(hint));
                }
            }
            for i in unmet {
                if let Some((_, span)) = e.schematic.relations.get(i).filter(|_| rules.contains(&i)) {
                    let message = "the symbols of the sheet do not meet this relation";
                    let hint = "it contradicts another relation or a stated position; symbols lie on a raster of 1.27mm";
                    out.push(Diagnostic::error(SCH_INVALID, *span, message).with_hint(hint));
                }
            }
        }
        out.sort_by_key(|d| d.span);
        out
    }
    /// `lock.unreadable` of the pinned arrangements, and `pin.stale` where a context allows no change.
    pub(crate) fn arrangement_findings(&self) -> Vec<Diagnostic> {
        let Some(set) = self.pins() else { return Vec::new() };
        let design = &self.elaborated().design;
        let mut out = Vec::new();
        let mut told = BTreeSet::new();
        for sheet in self.sheets() {
            let Some(module) = self.arranged_module(&sheet) else {
                continue;
            };
            let pinned = Pinned::load(self, ARRANGE, &module);
            if let Some((file, why)) = &pinned.unreadable
                && told.insert(module.clone())
            {
                out.push(unreadable(ARRANGE, &module, *file, why));
            }
            if set.frozen && pinned.file.is_some() && self.arrangement(&sheet).outcome.state == State::Stale {
                let at = design.instance(&sheet).map_or(Span::DETACHED, |i| i.span);
                let message = format!("the pinned arrangement of `{module}` was made for another sheet");
                out.push(
                    Diagnostic::error(PIN_STALE, at, message)
                        .with_hint("take the change back, or allow it: `allow: Sourcing` in the context"),
                );
            }
        }
        out
    }

    /// The paths the pinned arrangements name.
    pub(crate) fn arranged_paths(&self) -> BTreeSet<Path> {
        if self.pins().is_none() || self.elaborated().design.moves().is_empty() {
            return BTreeSet::new();
        }
        let modules: BTreeSet<String> = self
            .sheets()
            .iter()
            .filter_map(|k| self.arranged_module(k))
            .collect();
        let of = modules.iter().flat_map(|m| Pinned::load(self, ARRANGE, m).paths);
        of.collect()
    }
}

/// Whether the instance called `name` stands on `sheet`.
fn on(sheet: &Path, name: &str) -> bool {
    Path::parse(name).and_then(|p| p.scope()).as_ref() == Some(sheet)
}

/// The schematic options of an elaborated design: what its schematic files state, the hosts its purposes
/// imply, pin sides from the pins' meanings, the parameters symbols show and the differential pairs. The
/// command line and the editor draw with these, so they agree.
/// `designators` are the project's ([`Build::designators`]); `None` numbers the parts afresh. Each
/// part shows its designator before the lines its fields state.
pub fn schematic_options(
    elaborated: &Elaborated,
    designators: Option<&zap_model::Designators>,
) -> zap_model::schematic::Options {
    zap_model::schematic::Options {
        params: param_texts(&elaborated.design, elaborated.design.instances().keys()),
        ..labelled_options(elaborated, designators)
    }
}

/// The schematic options without the parameters.
fn labelled_options(
    elaborated: &Elaborated,
    designators: Option<&zap_model::Designators>,
) -> zap_model::schematic::Options {
    let mut options = net_options(elaborated);
    options.designators = match designators {
        Some(d) => d.clone(),
        None => zap_model::refdes::assign(&elaborated.design, &BTreeMap::new()),
    };
    options
}

/// The schematic options without the parameters and designators of the parts.
pub fn net_options(elaborated: &Elaborated) -> zap_model::schematic::Options {
    zap_model::schematic::Options {
        roles: roles(elaborated),
        ..stated(elaborated)
    }
}

/// What the schematic files state, the hosts that the purposes imply and the differential pairs.
pub fn stated(elaborated: &Elaborated) -> zap_model::schematic::Options {
    zap_model::schematic::Options {
        diff_pairs: diff_pairs(&elaborated.design),
        beside: beside(elaborated),
        ..zap_model::schematic::stated_options(&elaborated.schematic, &elaborated.purposes)
    }
}

/// What the relations of the board want each part beside, by the part: the other end of a `near`, the pin of a larger
/// part in its `loop`. What purposes imply is said by the purposes.
fn beside(elaborated: &Elaborated) -> BTreeMap<Path, Path> {
    let design = &elaborated.design;
    let owner = |p: &Path| p.owner(|p| design.instance(p).is_some());
    let mut out = BTreeMap::new();
    for affinity in elaborated.affinities.iter().filter(|a| a.purpose.is_none()) {
        match &affinity.kind {
            AffinityKind::Distance { a, b } if !affinity.keeps_apart() => {
                let part = |end: &AffinityEnd| match end {
                    AffinityEnd::Part(p) => Some(p.clone()),
                    AffinityEnd::Pins(pins) => pins.first().map(owner),
                };
                let target = |end: &AffinityEnd| match end {
                    AffinityEnd::Part(p) => Some(p.clone()),
                    AffinityEnd::Pins(pins) => pins.first().cloned(),
                };
                for (from, to) in [(a, b), (b, a)] {
                    if let (Some(from), Some(to)) = (part(from), target(to)) {
                        out.entry(from).or_insert(to);
                    }
                }
            }
            AffinityKind::Loop { pins } => {
                for pin in pins {
                    let part = owner(pin);
                    if let Some(other) = pins.iter().find(|p| owner(p) != part) {
                        out.entry(part).or_insert_with(|| other.clone());
                    }
                }
            }
            AffinityKind::Distance { .. } | AffinityKind::Hull { .. } => {}
        }
    }
    out
}
/// The roles of the pins from their meanings, and which nets are rails by theirs.
pub fn roles(elaborated: &Elaborated) -> BTreeMap<Path, PinRole> {
    let mut roles =
        zap_model::schematic::roles_from_meanings(&elaborated.pin_meanings, &elaborated.voltage_providers());
    // A net that is stated to be a supply or its return is a rail, whatever it is called.
    for (net, meanings) in elaborated.meanings.iter() {
        let is = |m: &str| meanings.iter().any(|x| x == m);
        if is("Return") {
            roles.entry(net.clone()).or_insert(PinRole::Return);
        } else if is("Supply") {
            roles.entry(net.clone()).or_insert(PinRole::Supply);
        }
    }
    roles
}

/// The differential pairs of a design: every port, net or member of the `DiffPair` interface, as its
/// `p` and `n` nets.
fn diff_pairs(design: &Design) -> Vec<(Path, Path)> {
    design
        .objects()
        .iter()
        .filter(
            |(_, object)| matches!(&object.ty, zap_model::PortType::Interface(name) if name == "DiffPair"),
        )
        .map(|(path, _)| (path.child("p"), path.child("n")))
        .collect()
}

/// The parameters the symbols of `instances` show, as text in Unicode spelling (`4.7kΩ ± 5%`), by field path.
pub fn param_texts<'a>(design: &Design, instances: impl Iterator<Item = &'a Path>) -> BTreeMap<Path, String> {
    let format = Format {
        units: zap_base::units::UnitTable::standard(),
        options: zap_base::units::DisplayOptions::default(),
    };
    let mut out = BTreeMap::new();
    for path in instances {
        for name in zap_solvers::schematic::SHOWN_PARAMS {
            if let Some(text) = param_text(design, path, name, &format) {
                out.insert(path.child(*name), text);
            }
        }
    }
    out
}

/// How quantities are written: the same table for all of a sheet.
struct Format {
    units: zap_base::units::UnitTable,
    options: zap_base::units::DisplayOptions,
}

/// A parameter of the instance at `path` as text: its value as written, or for a quantity parameter the
/// field it became, narrowed so far, around its nominal.
fn param_text(design: &Design, path: &Path, name: &str, format: &Format) -> Option<String> {
    let instance = design.instance(path)?;
    instance
        .params
        .get(name)
        .map(|v| value_text(v, format))
        .or_else(|| {
            let field = path.child(name);
            let nominal = design.nominal(&field);
            design.field(&field).map(|f| {
                let set = f.value();
                set.dim()
                    .zip(single(set.parts()))
                    .map(|(dim, si)| {
                        let nominal = nominal.map(|n| zap_base::units::Quantity::new(dim, n));
                        quantity_text(&zap_base::units::Quantity { dim, si }, nominal.as_ref(), format)
                    })
                    .unwrap_or_else(|| set.to_string())
            })
        })
}

fn value_text(value: &Value, format: &Format) -> String {
    match value {
        Value::Quantity(_) | Value::Range(_) => {
            let nominal = match value {
                Value::Range(range) => range.nominal().and_then(|n| match n {
                    Value::Quantity(q) => Some(**q),
                    _ => None,
                }),
                _ => None,
            };
            value
                .to_set()
                .and_then(|set| set.dim().zip(single(set.parts())))
                .map(|(dim, si)| {
                    quantity_text(&zap_base::units::Quantity { dim, si }, nominal.as_ref(), format)
                })
                .unwrap_or_else(|| value.to_string())
        }
        // Text, a struct by its part number (a curated part's `PartId`), a variant by its name.
        other => zap_solvers::schematic::short_text(other).unwrap_or_else(|| other.to_string()),
    }
}

/// The one part of a set: a union (`3.3V | 5V`) has no single quantity and keeps its plain form.
fn single<T: Copy>(parts: Option<Vec<T>>) -> Option<T> {
    match parts?.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

fn quantity_text(
    quantity: &zap_base::units::Quantity,
    nominal: Option<&zap_base::units::Quantity>,
    format: &Format,
) -> String {
    zap_base::units::format_range(quantity, nominal, &format.units, None, &format.options)
}
