//! Schematic realization: one sheet of a design with generated symbols, automatic arrangement and
//! wiring as a [`zap_scene::Scene`], a pure function of the design ([`realize`]).
//!
//! `zap_solvers::schematic` lays the sheet out, `zap_scene::schematic` draws it: a new look paints again
//! without laying out again, and an edit (a moved symbol, a stated wire) lays out again from the options.

use std::borrow::Cow;
use std::sync::{Arc, Mutex, PoisonError};
use zap_geom::schematic::symbol::Interior;
use zap_geom::schematic::{DesignNets, Laid, Raw};
use zap_lang::outcome::Elaborated;
use zap_model::schematic::{Options, Side, Theme};
use zap_model::{Design, Path};
use zap_scene::NetColors;
use zap_scene::schematic::{Schematic, draw_sheet_in, inline, interior, move_aside};
use zap_solvers::schematic::open::{Interiors, lay_out_open, spread};
use zap_solvers::schematic::pinned::Arrangement;
use zap_solvers::schematic::{Layouts, lay_out};

/// A design prepared for realizing its sheets: the netlist and an index from pins to nets, computed once
/// and shared by every sheet. [`realize`] builds one per call; realize several sheets of one design
/// through one `Realizer`.
#[derive(Debug)]
pub struct Realizer<'a> {
    nets: DesignNets<'a>,
    /// The colors of the last options: the same on every sheet, and as much work as the design is large.
    colors: Mutex<Option<(Options, Arc<NetColors>)>>,
}

impl<'a> Realizer<'a> {
    pub fn new(design: &'a Design) -> Realizer<'a> {
        Realizer::with(DesignNets::new(design))
    }

    /// The sheets of an elaborated design, its parts drawn as it says itself.
    pub fn of(elaborated: &'a Elaborated) -> Realizer<'a> {
        Realizer::with(DesignNets::new(&elaborated.design).with_symbols(&elaborated.symbols))
    }

    /// The design's netlist, as the sheets see it.
    pub fn nets(&self) -> &DesignNets<'a> {
        &self.nets
    }

    /// The sheets of a design whose nets are there already.
    pub fn with(nets: DesignNets<'a>) -> Realizer<'a> {
        Realizer {
            nets,
            colors: Mutex::default(),
        }
    }

    fn colors(&self, options: &Options) -> Arc<NetColors> {
        let mut kept = self.colors.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((of, colors)) = &*kept
            && NetColors::same_rules(of, options)
        {
            return Arc::clone(colors);
        }
        let colors = Arc::new(NetColors::of(&self.nets, options));
        *kept = Some((options.clone(), Arc::clone(&colors)));
        colors
    }

    /// [`Realizer::draw`] in the theme of the arrangement and with the colors of the nets computed already.
    pub fn draw_in(
        &self,
        sheet: &Path,
        arrangement: &Arrangement,
        inside: Inside<'_>,
        colors: &NetColors,
    ) -> Schematic {
        let theme = arrangement.options().theme;
        let of = Arranged::Pinned(Box::new(Cow::Borrowed(arrangement)), inside);
        self.opened(sheet, &of, theme, colors).0
    }

    /// See [`realize`]. The work is the sheet's size (instances, pins, nets) times a logarithm, plus the
    /// grid area for nets that touch stated positions or wires.
    pub fn realize(&self, sheet: &Path, options: &Options) -> Schematic {
        let of = Arranged::Anew(Box::new(Cow::Borrowed(options)));
        self.opened(sheet, &of, options.theme, &self.colors(options)).0
    }

    /// The sheet in `theme` with its symbols where `arrangement` has them; `inside` has the arrangements of the blocks
    /// that are drawn open.
    pub fn draw(
        &self,
        sheet: &Path,
        arrangement: &Arrangement,
        inside: Inside<'_>,
        theme: Theme,
    ) -> Schematic {
        let of = Arranged::Pinned(Box::new(Cow::Borrowed(arrangement)), inside);
        self.opened(sheet, &of, theme, &self.colors(arrangement.options()))
            .0
    }

    /// Draws `sheet` with the sheets of its open blocks inside them, and what it puts into its own block in turn.
    fn opened(
        &self,
        sheet: &Path,
        of: &Arranged<'_>,
        theme: Theme,
        colors: &NetColors,
    ) -> (Schematic, Interior) {
        let laid = of.lay_out(&self.nets, sheet);
        let draw = |options: &Options, laid: &Laid<'_>| {
            let options = Options {
                theme,
                ..options.clone()
            };
            let drawn = draw_sheet_in(&self.nets, sheet, &options, laid, colors);
            let interior = interior(laid, &drawn);
            (drawn, interior)
        };
        let raws = laid.sheet.raws.iter().zip(&laid.arranged.frames);
        let is_open = |raw: &Raw<'_>| !raw.port && !raw.part && of.options().expanded.contains(raw.path);
        let mut sheets = Vec::new();
        let mut interiors = Interiors::new();
        for (raw, frame) in raws.filter(|(raw, _)| is_open(raw)) {
            let side = if frame.mirror { Side::Left } else { Side::Right };
            let (drawn, interior) = self.opened(raw.path, &of.inside(raw.path, side), theme, colors);
            sheets.push((raw.path, drawn));
            interiors.insert(raw.path.clone(), interior);
        }
        if sheets.is_empty() {
            return draw(of.options(), &laid);
        }
        let spread = spread(&laid, of.options(), &interiors);
        let around = lay_out_open(&self.nets, sheet, &spread, &interiors, of.layouts());
        let (mut drawn, _) = draw(&spread.options, &around);
        move_aside(
            &mut drawn,
            spread.cuts.clone(),
            &spread.aside,
            spread.moved.clone(),
        );
        for (path, inner) in sheets {
            let raws = around.sheet.raws.iter().zip(&around.arranged.frames);
            let mut of_block = raws.filter(|(raw, _)| !raw.port && raw.path == path);
            if let Some((_, frame)) = of_block.next() {
                inline(&mut drawn, path, inner, frame.off);
            }
        }
        let interior = interior(&around, &drawn);
        (drawn, interior)
    }
}

/// The arrangements of the sheets that are drawn inside others.
pub type Inside<'a> = &'a dyn Fn(&Path) -> Arc<Arrangement>;

/// How the symbols of a sheet and of those inside it are arranged.
enum Arranged<'a> {
    Pinned(Box<Cow<'a, Arrangement>>, Inside<'a>),
    Anew(Box<Cow<'a, Options>>),
}

impl<'a> Arranged<'a> {
    fn options(&self) -> &Options {
        match self {
            Arranged::Pinned(arrangement, _) => arrangement.options(),
            Arranged::Anew(options) => options,
        }
    }

    fn layouts(&self) -> Option<&Layouts> {
        match self {
            Arranged::Pinned(arrangement, _) => Some(arrangement.layouts()),
            Arranged::Anew(_) => None,
        }
    }

    fn lay_out<'b>(&'b self, nets: &'b DesignNets<'_>, sheet: &'b Path) -> Laid<'b> {
        match self {
            Arranged::Pinned(arrangement, _) => arrangement.lay_out(nets, sheet),
            Arranged::Anew(options) => lay_out(nets, sheet, options),
        }
    }

    /// The sheet of the block at `block`, whose ports are on its edge `side`.
    fn inside(&self, block: &Path, side: Side) -> Arranged<'a> {
        match self {
            Arranged::Pinned(_, inside) => {
                Arranged::Pinned(Box::new(Cow::Owned(inside(block).facing(side))), *inside)
            }
            Arranged::Anew(options) => Arranged::Anew(Box::new(Cow::Owned(Options {
                tab_side: side,
                ..Options::clone(options)
            }))),
        }
    }
}

/// Realizes the sheet of the instance at `sheet` (the root path for the top component): every instance
/// declared directly in it gets a generated symbol (the model has no symbol facet yet), hierarchical
/// instances are drawn as puzzle pieces with their ports on one edge (realize their own path for their
/// sheet), the ports of the sheet's own component stand on one port tab at its edge, and the nets between them are wired, labelled or drawn as rails. What
/// `options` states (positions, wires, label styles) is kept; the rest is arranged and routed around it.
///
/// Pure and deterministic: the same design and options give equal output, item for item.
pub fn realize(design: &Design, sheet: &Path, options: &Options) -> Schematic {
    Realizer::new(design).realize(sheet, options)
}
