//! What the views of a design keep from one build to the next. Every build makes the whole design anew, but most
//! edits change a value somewhere: the nets, their colors and the sheets that do not show the value are the same.
//!
//! Nothing here is taken on trust: each result stays only while everything it was made from is found equal in the new
//! design. Positions in the text do not count, no scene shows them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_build::Build;
use zap_build::labels::Labels;
use zap_build::schematic::{self, ArrangedFrom};
use zap_geom::schematic::DesignNets;
use zap_lang::outcome::Elaborated;
use zap_model::schematic::Options;
use zap_model::{Design, Instance, Netlist, Node, Path};
use zap_protocol::ViewKey;
use zap_protocol::scene::{NetTable, SheetBlock};
use zap_scene::NetColors;
use zap_solvers::schematic::Layouts;

use zap_solvers::schematic::pinned::Arrangement;

use crate::editor::views::{self, Drawn};

/// What all views of a design have in common.
#[derive(Clone, Debug)]
pub struct Shared {
    /// Equal in its nets to the design's own; the spans of its findings may be of an earlier text.
    pub(crate) netlist: Arc<Netlist>,
    pub(crate) colors: Arc<NetColors>,
    pub(crate) table: Arc<NetTable>,
    /// The schematic options without what only the parts of one sheet show: parameters and designators.
    pub(crate) options: Arc<Options>,
    /// Whose designators the views show.
    pub(crate) labels: Arc<Labels>,
}

impl Shared {
    /// With the designators printed on the board.
    pub fn of(build: &Build) -> Shared {
        Now::after(None, build, &views::printed(build)).shared
    }
}

/// The last design seen and what was made of it.
#[derive(Debug, Default)]
pub(crate) struct Kept(Option<Now>);

#[derive(Debug)]
struct Now {
    of: Arc<Elaborated>,
    shared: Shared,
    sheets: BTreeMap<Path, KeptSheet>,
    /// Of every sheet that was looked at, for as long as it is there: a sheet whose texts changed is drawn anew, but its
    /// symbols and wires mostly stay.
    layouts: BTreeMap<Path, Arc<Layouts>>,
}

#[derive(Debug)]
struct KeptSheet {
    shown: Shown,
    /// Of the sheet and of each drawn open on it: what it was arranged from, and the build's own arrangement with the
    /// designators it had then.
    arranged: BTreeMap<Path, (ArrangedFrom, Arc<Arrangement>)>,
    drawn: Drawn,
    /// Whether anybody wanted it of the last build: one that nobody looks at is not followed further.
    wanted: bool,
}

impl Kept {
    pub(crate) fn shared(&mut self, build: &Build, labels: &Arc<Labels>) -> Shared {
        self.follow(build, labels).shared.clone()
    }

    /// The sheet of the instance at `sheet`; the same `Drawn` as before when nothing it shows changed.
    pub(crate) fn sheet(
        &mut self,
        view: &ViewKey,
        build: &Build,
        labels: &Arc<Labels>,
        sheet: &Path,
    ) -> Drawn {
        let now = self.follow(build, labels);
        if let Some(kept) = now.sheets.get_mut(sheet) {
            kept.wanted = true;
            return kept.drawn.clone();
        }
        let shown = Shown::of(&now.of, labels, sheet);
        let drawn = views::draw_sheet(view, build, sheet, &now.shared, &shown);
        let arranged = shown.sheets.iter().map(|(sheet, _)| {
            let of = (build.arranged_from(sheet), build.arrangement(sheet));
            (sheet.clone(), of)
        });
        let kept = KeptSheet {
            arranged: arranged.collect(),
            shown,
            drawn: drawn.clone(),
            wanted: true,
        };
        for (sheet, (_, arrangement)) in &kept.arranged {
            now.layouts
                .insert(sheet.clone(), Arc::clone(arrangement.layouts()));
        }

        now.sheets.insert(sheet.clone(), kept);
        drawn
    }

    fn follow(&mut self, build: &Build, labels: &Arc<Labels>) -> &mut Now {
        let now = match self.0.take() {
            Some(now)
                if Arc::ptr_eq(&now.of, build.elaborated()) && Arc::ptr_eq(&now.shared.labels, labels) =>
            {
                now
            }
            last => Now::after(last, build, labels),
        };
        self.0.insert(now)
    }
}

impl Now {
    fn after(last: Option<Now>, build: &Build, labels: &Arc<Labels>) -> Now {
        let of = Arc::clone(build.elaborated());
        let e = &*of;
        let last = last.as_ref();
        let nets = last.filter(|l| same_nets(&l.of.design, &e.design));
        let netlist = nets.map_or_else(|| e.design.netlist(), |l| Arc::clone(&l.shared.netlist));

        let stated = schematic::stated(e);
        let roles = last.filter(|l| same_roles(&l.of, e)).map(|l| &l.shared.options);
        let options = match roles {
            Some(old) if same_statements(old, &stated) => Arc::clone(old),
            Some(old) => Arc::new(Options {
                roles: old.roles.clone(),
                ..stated
            }),
            None => Arc::new(Options {
                roles: schematic::roles(e),
                ..stated
            }),
        };
        let same_options = last.is_some_and(|l| Arc::ptr_eq(&l.shared.options, &options));

        let design_nets = DesignNets::with_netlist(&e.design, Arc::clone(&netlist));
        let colors = match nets.map(|l| &l.shared) {
            Some(old) if same_options || NetColors::same_rules(&old.options, &options) => {
                Arc::clone(&old.colors)
            }
            _ => Arc::new(NetColors::of(&design_nets, &options)),
        };
        let blocks: Vec<String> = views::blocks(&e.design).collect();
        let table = nets.map(|l| &l.shared).filter(|old| {
            old.table.blocks == blocks && (Arc::ptr_eq(&old.colors, &colors) || old.colors == colors)
        });
        let table = match table {
            Some(old) => Arc::clone(&old.table),
            None => Arc::new(views::net_table(&design_nets, &colors)),
        };

        // The pins of an edit are written a moment later: until then the next edit goes by the arrangement itself.
        for (sheet, (from, arrangement)) in last
            .iter()
            .flat_map(|l| l.sheets.values())
            .flat_map(|k| &k.arranged)
        {
            build.arrange_after(sheet, from.clone(), Arc::clone(arrangement));
        }
        // The table says the same nets, colors and blocks; what is left are the parts of each sheet.
        let same = last.filter(|l| same_options && Arc::ptr_eq(&l.shared.table, &table));
        let sheets = same.into_iter().flat_map(|l| &l.sheets);
        let sheets = sheets
            .filter(|(sheet, kept)| {
                kept.wanted
                    && kept.shown == Shown::of(e, labels, sheet)
                    && kept.arranged.iter().all(|(sheet, (from, _))| {
                        same.is_some_and(|l| same_parts(&l.of, e, sheet))
                            && *from == build.arranged_from(sheet)
                    })
            })
            .map(|(sheet, kept)| {
                // The build writes the pins of the arrangements it knows.
                for (sheet, (_, arrangement)) in &kept.arranged {
                    build.adopt_arrangement(sheet, Arc::clone(arrangement));
                }
                let kept = KeptSheet {
                    shown: kept.shown.clone(),
                    arranged: kept.arranged.clone(),
                    drawn: kept.drawn.clone(),
                    wanted: false,
                };
                (sheet.clone(), kept)
            })
            .collect();
        let there = |sheet: &Path| !e.elaborated || sheet.is_root() || e.design.instance(sheet).is_some();
        let layouts = last.into_iter().flat_map(|l| &l.layouts);
        let layouts: BTreeMap<Path, Arc<Layouts>> = layouts
            .filter(|(sheet, _)| there(sheet))
            .map(|(sheet, layouts)| (sheet.clone(), Arc::clone(layouts)))
            .collect();
        for (sheet, layouts) in &layouts {
            build.adopt_layouts(sheet, Arc::clone(layouts));
        }
        Now {
            layouts,
            shared: Shared {
                netlist,
                colors,
                table,
                options,
                labels: Arc::clone(labels),
            },
            sheets,
            of,
        }
    }
}

/// What a sheet shows of its own parts, as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    params: BTreeMap<Path, String>,
    pub(crate) designators: BTreeMap<Path, Designated>,
    /// Drawn in italics.
    provisional: bool,
    /// The sheet itself and those drawn open on it, each before those inside it, with their components.
    pub(crate) sheets: Vec<(Path, Option<ShownBlock>)>,
}

/// The component of a sheet's instance; the root and what is no instance have none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShownBlock {
    pub(crate) component: String,
    pub(crate) block: Option<SheetBlock>,
}

/// `sheet` and the sheets drawn open on it, each before those inside it.
fn drawn_sheets(e: &Elaborated, sheet: &Path) -> Vec<Path> {
    let mut out = vec![sheet.clone()];
    let mut next = 0;
    while let Some(outer) = out.get(next).cloned() {
        next += 1;
        let inside = e.schematic.expanded.iter();
        let inside: BTreeSet<&Path> = inside.filter(|p| p.scope().as_ref() == Some(&outer)).collect();
        let at = next;
        out.splice(at..at, inside.into_iter().cloned());
    }
    out
}

impl Shown {
    pub(crate) fn of(e: &Elaborated, labels: &Labels, sheet: &Path) -> Shown {
        let sheets = drawn_sheets(e, sheet);
        let on_sheets = || {
            let sheets = sheets.iter();
            sheets.flat_map(|sheet| on_sheet(&e.design, sheet).map(|(path, _)| path))
        };
        let block = |sheet: &Path| {
            let instance = e.design.instance(sheet).filter(|_| !sheet.is_root())?;
            let component = instance.type_name().to_owned();
            let file = e.declaring_file(&component);
            Some(ShownBlock {
                block: file.map(|file| SheetBlock {
                    component: component.clone(),
                    file,
                }),
                component,
            })
        };
        Shown {
            params: schematic::param_texts(&e.design, on_sheets()),
            designators: on_sheets()
                .map(|path| (path.clone(), Designated::of(labels, path)))
                .collect(),
            provisional: labels.texts.is_provisional(),
            sheets: sheets.iter().map(|sheet| (sheet.clone(), block(sheet))).collect(),
        }
    }
}

/// What a part is called: in the view, and by the build itself where that is something else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Designated {
    pub(crate) shown: Option<String>,
    /// On the board.
    pub(crate) print: Option<String>,
    /// In the assembly files, where these have something else than the board.
    pub(crate) assembly: Option<String>,
}

impl Designated {
    pub(crate) fn of(labels: &Labels, path: &Path) -> Designated {
        let shown = labels.texts.get(path);
        let print = labels.print.get(path);
        let assembly = labels.assembly.get(path);
        Designated {
            shown: shown.map(str::to_owned),
            print: print.filter(|_| print != shown).map(str::to_owned),
            assembly: assembly.filter(|_| assembly != print).map(str::to_owned),
        }
    }
}

/// The instances drawn on a sheet, in path order.
fn on_sheet<'a>(design: &'a Design, sheet: &'a Path) -> impl Iterator<Item = (&'a Path, &'a Instance)> {
    let below = design.instances().range(sheet.clone()..);
    below
        .take_while(move |(path, _)| path.starts_with(sheet))
        .filter(move |(path, _)| path.scope().as_ref() == Some(sheet))
}

/// Whether the same parts with the same symbols stand on `sheet`, stated in the same order. Their pins are nodes ([`same_nets`]).
fn same_parts(a: &Elaborated, b: &Elaborated, sheet: &Path) -> bool {
    let is_part = |e: &Elaborated, i: &Instance| e.design.component(&i.def).is_some_and(|def| def.part);
    let same = on_sheet(&a.design, sheet).eq_by_parts(on_sheet(&b.design, sheet), |(p, i), (q, j)| {
        p == q
            && i.def == j.def
            && i.params == j.params
            && is_part(a, i) == is_part(b, j)
            && a.design.is_fitted(p) == b.design.is_fitted(q)
            && a.symbols.get(p) == b.symbols.get(q)
    });
    // Parts on rails alone stand by the one stated before them.
    let stated = |e: &Elaborated| {
        let mut all: Vec<_> = on_sheet(&e.design, sheet)
            .enumerate()
            .map(|(k, (_, i))| (i.span.file, i.span.start, k))
            .collect();
        all.sort_unstable();
        all.into_iter().map(|(_, _, k)| k).collect::<Vec<usize>>()
    };
    same && stated(a) == stated(b)
}

/// Whether two designs have the same net points, joined the same way and in the same interfaces.
fn same_nets(a: &Design, b: &Design) -> bool {
    let same_node = |a: &Node, b: &Node| {
        let Node {
            kind,
            scope,
            alias,
            nc,
            span: _,
        } = a;
        (*kind, *alias, nc.is_some()) == (b.kind, b.alias, b.nc.is_some()) && *scope == b.scope
    };
    let nodes = a.nodes().ptr_eq(b.nodes())
        || a.nodes()
            .iter()
            .eq_by_parts(b.nodes().iter(), |(p, n), (q, m)| p == q && same_node(n, m));
    // Links are equal when their ends are.
    let links = || a.net_links().ptr_eq(b.net_links()) || a.net_links().iter().eq(b.net_links().iter());
    let interfaces = || {
        a.objects().ptr_eq(b.objects())
            || a.objects()
                .iter()
                .eq_by_parts(b.objects().iter(), |(p, o), (q, r)| p == q && o.ty == r.ty)
    };
    nodes && links() && interfaces()
}

/// Whether the pins of both designs have the same roles on a symbol.
fn same_roles(a: &Elaborated, b: &Elaborated) -> bool {
    a.pin_meanings == b.pin_meanings
        && a.meanings == b.meanings
        && a.voltage_providers() == b.voltage_providers()
}

/// Whether two options state the same but for the roles, the parameters and the designators, which are compared where
/// they come from.
fn same_statements(a: &Options, b: &Options) -> bool {
    let Options {
        grid,
        roles: _,
        font,
        net_colors,
        net_widths,
        symbol_styles,
        relations,
        labels,
        placements,
        // Only an arrangement holds symbols; the design states none.
        held: _,
        wires,
        pins,
        fields: _,
        designators: _,
        label_case,
        params: _,
        diff_pairs,
        // The same generators in every session: `Library::standard`.
        library: _,
        near,
        hosts,
        beside,
        expanded,
        theme,
        tab_side,
        // Only an arrangement knows where the tab was; the design states nothing of it.
        tab_at: _,
    } = a;
    *grid == b.grid
        && *font == b.font
        && *net_colors == b.net_colors
        && *net_widths == b.net_widths
        && *symbol_styles == b.symbol_styles
        && *relations == b.relations
        && *labels == b.labels
        && *placements == b.placements
        && *wires == b.wires
        && *pins == b.pins
        && *label_case == b.label_case
        && *diff_pairs == b.diff_pairs
        && *near == b.near
        && *hosts == b.hosts
        && *beside == b.beside
        && *expanded == b.expanded
        && *theme == b.theme
        && *tab_side == b.tab_side
}

/// `Iterator::eq_by`, which is not stable.
trait EqByParts: Iterator + Sized {
    fn eq_by_parts<J: Iterator>(mut self, mut other: J, same: impl Fn(Self::Item, J::Item) -> bool) -> bool {
        loop {
            match (self.next(), other.next()) {
                (Some(a), Some(b)) => {
                    if !same(a, b) {
                        return false;
                    }
                }
                (None, None) => return true,
                _ => return false,
            }
        }
    }
}

impl<I: Iterator> EqByParts for I {}
