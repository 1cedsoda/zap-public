//! Layouts of a sheet kept from one design to the next. Placing and routing read the sheet as [`collect`] gives it, and
//! of the texts beside the symbols nothing but their size: a value that changes and stays as long moves nothing.
//!
//! [`collect`]: super::collect::collect

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use zap_geom::board::fingerprint::Fingerprint;
use zap_geom::schematic::symbol::{Field, PinIn, Sym, field_size};
use zap_geom::schematic::{Arranged, Laid, Metrics, Raw, Recipe, Sheet, Wired};
use zap_model::Path;
use zap_model::schematic::Options;

use super::arrange::pin_terms;

/// How many rounds stay. A sheet is laid out in one round, plus one per bus that is taken apart, both on its own and
/// around the symbols that are held; the rest is for going back and forth between two texts.
const KEPT: usize = 8;

/// The layouts one sheet had lately.
#[derive(Debug, Default)]
pub struct Layouts(Mutex<Vec<(u128, Arc<Round>)>>);

/// What laying out a collected sheet came to.
#[derive(Debug)]
pub(super) enum Round {
    /// Buses found no way: the ports to lay the sheet out without.
    Loose(BTreeSet<Path>),
    Settled(Box<Settled>),
}

/// [`Laid`] without what it borrows from the design.
#[derive(Debug)]
pub(super) struct Settled {
    local: Vec<Sym>,
    /// `pin_term` and `wire_nets` are empty.
    arranged: Arranged<'static>,
    /// Stated wires by their place in [`Options::wires`], and the index of their net.
    wires: Vec<(usize, usize)>,
    wired: Wired,
}

impl Layouts {
    /// How many rounds are kept: the same number after arranging again says that nothing was laid out anew.
    pub fn count(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    pub(super) fn find(&self, key: u128) -> Option<Arc<Round>> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = kept.iter().position(|(k, _)| *k == key)?;
        let found = kept.remove(at);
        let round = Arc::clone(&found.1);
        kept.push(found);
        Some(round)
    }

    pub(super) fn keep(&self, key: u128, round: Round) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push((key, Arc::new(round)));
    }
}

impl Settled {
    pub(super) fn of(laid: &Laid<'_>, options: &Options) -> Settled {
        let Arranged {
            tab,
            fixed,
            syms,
            offset,
            frames,
            pin_term: _,
            free,
            wire_nets,
            auto,
            auto_of,
            column,
            layout,
            shift,
        } = &laid.arranged;
        let place = |wire| options.wires.iter().position(|w| std::ptr::eq(w, wire));
        Settled {
            local: laid.sheet.local.clone(),
            arranged: Arranged {
                tab: *tab,
                fixed: fixed.clone(),
                syms: syms.clone(),
                offset: offset.clone(),
                frames: frames.clone(),
                pin_term: Default::default(),
                free: free.clone(),
                wire_nets: Vec::new(),
                auto: auto.clone(),
                auto_of: auto_of.clone(),
                column: column.clone(),
                layout: layout.clone(),
                shift: *shift,
            },
            wires: wire_nets
                .iter()
                .filter_map(|(net, wire)| Some((*net, place(*wire)?)))
                .collect(),
            wired: laid.wired.clone(),
        }
    }

    /// This layout for `sheet`, whose [`key`] is that of the sheet it was made of.
    pub(super) fn with<'a>(&self, mut sheet: Sheet<'a>, options: &'a Options) -> Laid<'a> {
        let mut arranged: Arranged<'a> = self.arranged.clone();
        arranged.pin_term = pin_terms(&sheet);
        let wires = self.wires.iter();
        arranged.wire_nets = wires
            .filter_map(|(net, at)| Some((*net, options.wires.get(*at)?)))
            .collect();
        let shown = std::mem::replace(&mut sheet.local, self.local.clone());
        for (s, now) in shown.into_iter().enumerate() {
            if let Some(sym) = arranged.syms.get_mut(s) {
                sym.fields.clone_from(&now.fields);
            }
            if let Some(sym) = sheet.local.get_mut(s) {
                sym.fields = now.fields;
            }
        }
        Laid {
            sheet,
            arranged,
            wired: self.wired.clone(),
        }
    }
}

/// A hash of all that placing and routing `sheet` reads. Whatever is added to one of the types here has to be sorted
/// into what counts and what does not.
pub(super) fn key(sheet: &Sheet<'_>, loose: &BTreeSet<Path>, options: &Options, m: Metrics) -> u128 {
    let Options {
        placements,
        held,
        near,
        hosts,
        beside,
        relations,
        wires,
        tab_side,
        tab_at,
        // `local` has the blocks drawn open.
        expanded: _,
        // Read by the metrics.
        grid: _,
        // Read by collecting the sheet, which says what came of them.
        roles: _,
        labels: _,
        pins: _,
        fields: _,
        designators: _,
        label_case: _,
        params: _,
        library: _,
        // Only drawn.
        font: _,
        net_colors: _,
        net_widths: _,
        symbol_styles: _,
        diff_pairs: _,
        theme: _,
    } = options;
    let mut read = Fingerprint::new();
    read.debug(&(m.g, loose, placements, held, near, hosts, beside))
        .debug(&(relations, wires, tab_side, tab_at));
    let Sheet {
        raws,
        pin_style,
        net_style,
        nets,
        net_index: _,
        net_of_pin,
        rail_of_pin,
        // Only drawn.
        net_paths: _,
        ports,
        bundled,
        bundled_net,
        local,
        rebuild,
        diagnostics: _,
        bus_ports,
        evidence,
        // `nets` has which are rails.
        rails_by_meaning: _,
    } = sheet;
    read.debug(&(pin_style, net_style, nets, net_of_pin, rail_of_pin))
        .debug(&(ports, bundled, bundled_net, bus_ports, evidence));
    for raw in raws {
        let Raw {
            path,
            sym_path,
            port,
            part,
            component,
            // What a symbol makes of them is in `local`.
            params: _,
            own: _,
            plan: _,
            pins,
            drawn,
        } = raw;
        read.debug(&(path, sym_path, port, part, component, pins, drawn));
    }
    let size = |fields: &[Field]| (fields.len(), field_size(fields, m));
    for sym in local {
        let Sym {
            instance,
            label,
            fields,
            kind,
            shape,
            art,
            pins,
            combs,
            min,
            max,
        } = sym;
        read.debug(&(instance, label, size(fields), kind, shape, art))
            .debug(&(pins, combs, min, max));
    }
    for recipe in rebuild {
        let recipe = recipe.as_ref().map(|recipe| {
            let Recipe {
                passive,
                name,
                fields,
                pins,
            } = recipe;
            let pins: &Vec<PinIn> = pins;
            (passive, name, size(fields), pins)
        });
        read.debug(&recipe);
    }
    read.finish()
}
