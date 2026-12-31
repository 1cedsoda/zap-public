//! A panel (spec section 12.11): each board is built and laid out as it is alone, from its own pins; the panel solver says
//! how they lie, and the panel is put together from them. Nothing is routed on the panel.

use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::CopperGeometry;
use zap_lang::facts::panel::{self as asking, Asked};
use zap_lang::facts::production::{self, ChangeClass};
use zap_lang::query::design::Design;
use zap_lang::query::settle::Chosen;
use zap_lang::query::value::{ModuleValue, Value};
use zap_model::Path;
use zap_solvers::board::LayoutSolution;
use zap_solvers::board::panel::{BoardShape, Laid, PanelInput, PanelSolver, compose, plan};
use zap_solvers::board::pinned::{Asker, Outcome, Solve, Wanted, outcome};
use zap_solvers::solver::{PinFile, pins};

use crate::build::{Build, BuildOptions, Layout};
use crate::pins::{PinWrite, UNNAMED, unreadable};
use crate::{routed, target};

#[cfg(test)]
mod tests;

/// The directory of the pins of the panel solver.
pub const PANEL: &str = "panel";
/// A panel cannot be made as it is asked for (error, at the panel).
pub const PANEL_UNSOLVED: Code = Code("panel.unsolved");

/// What a build is that makes one board of a panel or of a device.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub of: Arc<ModuleValue>,
    /// Who uses its pins.
    pub user: String,
    /// The components chosen for it, or for the first of its copies, by their paths on the board.
    pub chosen: Vec<Chosen>,
}

/// The panel of a build.
pub(crate) struct Panel {
    /// The design boards, by their number in `of`.
    pub boards: Vec<Build>,
    /// The instances of each on the panel, the first one first.
    pub copies: Vec<Vec<Path>>,
    pub outcome: Outcome,
    /// The module of the panel, which its pins belong to.
    pub subject: String,
    unreadable: Option<Diagnostic>,
    /// The fab reads the V-scores from a file of their own.
    pub scores_apart: bool,
    /// The parameter `plan` with its value.
    pub given: Vec<(Arc<str>, Value)>,
}

impl Build {
    /// The panel the design is, once it is built.
    pub(crate) fn panel(&self) -> Option<&Panel> {
        self.design();
        self.panel.get()?.as_deref()
    }

    /// Lays the boards out and asks the solver; `None` where `design`, built without a plan, is no panel that waits for one.
    pub(crate) fn planned(&self, design: &Design) -> Option<Panel> {
        let context = self.context().ok()?;
        let program = self.checked();
        let values = program.values(self.outside());
        let production = production::of(&values, design);
        let asked = asking::asked(&values, context, design, &production)?;
        let subject = "Panel".to_owned();
        let name = context.map(|def| program.checked.program.def(def).name.clone());
        let name = name.unwrap_or_else(|| UNNAMED.to_owned());

        let designs = asked.designs.iter().enumerate();
        let boards: Vec<Build> = designs.map(|(i, of)| self.board_of(i, of, &name)).collect();
        let shapes: Option<Vec<BoardShape>> = boards.iter().map(shape).collect();
        let input = PanelInput {
            designs: shapes?,
            array: asked.array,
            score: asked.score,
            most: asked.most,
            thickness: boards.first()?.layout().board.stackup.thickness(),
            rules: asked.rules.clone(),
            limits: asked.limits,
        };

        let at = self.is_main().then(|| pins::path(PANEL, &subject));
        let text = at.and_then(|at| target::read(self.world(), &at));
        let (file, unreadable) = match text.map(|(id, text)| (id, text.and_then(|t| read_pins(&t)))) {
            Some((_, Ok(file))) => (Some(file), None),
            Some((id, Err(why))) => (None, Some(unreadable(PANEL, &subject, id, &why))),
            None => (None, None),
        };
        let asker = Asker {
            user: &pins::user(&name, &Path::root()),
            frozen: production.allow == ChangeClass::Frozen,
            gap: self.options().solve.gap,
        };
        let ask = Wanted::ask(self.options().solve.panel.as_ref(), Clone::clone);
        let (answer, outcome) = outcome(&PanelSolver, &input, file.as_ref(), &ask, asker);
        let plan = plan(&input, &answer.result)?;
        let given = given(&values, &asked, &plan)?;
        let copies = (0..boards.len()).map(|i| {
            let of = plan.boards.iter().filter(|(_, b)| b.of == i);
            of.filter_map(|((x, y), _)| Path::parse(&format!("board[({x}, {y})]")))
                .collect()
        });
        Some(Panel {
            copies: copies.collect(),
            boards,
            outcome,
            subject,
            unreadable,
            scores_apart: asked.rules.scores_apart,
            given,
        })
    }

    fn board_of(&self, number: usize, of: &Arc<ModuleValue>, context: &str) -> Build {
        // All copies are made alike: the one in the lowest row stands for them.
        let first = format!("board[({number}, 0)].");
        self.build_of(of, pins::user(context, &Path::root()), &first)
    }

    /// The build of one design as it is alone, in the context of this one: `user` uses its pins, and the paths of its
    /// instances begin with `prefix` here.
    pub(crate) fn build_of(&self, of: &Arc<ModuleValue>, user: String, prefix: &str) -> Build {
        let options = BuildOptions {
            // The components are chosen for the whole.
            as_written: true,
            solve: Solve {
                panel: None,
                designators: None,
                arrange: None,
                ..self.options().solve.clone()
            },
            ..self.options().clone()
        };
        let chosen = self.components().iter().filter_map(|c| {
            Some(Chosen {
                instance: c.instance.strip_prefix(prefix)?.to_owned(),
                ..c.clone()
            })
        });
        let part = Part {
            of: Arc::clone(of),
            user,
            chosen: chosen.collect(),
        };
        Build::part_of(self, options, part)
    }

    /// The board of the panel from the boards on it.
    pub(crate) fn composed(&self, panel: &Panel) -> Layout {
        let e = self.elaborated();
        let layouts: Vec<_> = panel
            .boards
            .iter()
            .map(|b| (b.elaborated(), b.layout()))
            .collect();
        let boards = panel
            .copies
            .iter()
            .zip(&layouts)
            .flat_map(|(copies, (own, laid))| {
                copies.iter().map(|at| Laid {
                    at,
                    design: &own.design,
                    layout: &own.layout,
                    board: &laid.board,
                })
            });
        let boards: Vec<Laid<'_>> = boards.collect();
        let board = compose(&e.design, &e.placements, &e.layout, self.setup(), &boards);
        Layout {
            joins: Default::default(),
            solution: LayoutSolution {
                placements: board.placements.clone(),
                moved: Vec::new(),
                solved: layouts.iter().all(|(_, l)| l.solution.solved),
                diagnostics: Vec::new(),
            },
            board,
            places: routed::places(&e.layout),
            pinned: None,
        }
    }

    /// What is wrong with the panel itself and with the routing of its boards.
    pub(crate) fn panel_findings(&self) -> Vec<Diagnostic> {
        let Some(panel) = self.panel() else {
            return Vec::new();
        };
        let at = self.elaborated().design.instances().get(&Path::root());
        let at = at.map_or(Span::DETACHED, |i| i.span);
        let open = panel.outcome.unsolved.iter().chain(&panel.outcome.conflicts);
        let mut whys: Vec<&String> = open.map(|c| &c.why).collect();
        whys.dedup();
        let mut out: Vec<Diagnostic> = whys
            .into_iter()
            .map(|why| {
                Diagnostic::error(
                    PANEL_UNSOLVED,
                    at,
                    format!("the panel cannot be made like this: {why}"),
                )
            })
            .collect();
        for (board, copies) in panel.boards.iter().zip(&panel.copies) {
            let Some(first) = copies.first() else { continue };
            out.extend(board.route_findings().into_iter().map(|d| {
                Diagnostic {
                    path: d
                        .path
                        .as_deref()
                        .and_then(Path::parse)
                        .map(|p| first.join(&p).to_string()),
                    ..d
                }
            }));
        }
        out
    }

    /// The instances whose routing nobody asked for yet.
    pub(crate) fn unrouted_copies(&self) -> BTreeSet<Path> {
        let Some(panel) = self.panel() else {
            return BTreeSet::new();
        };
        let boards = panel.boards.iter().zip(&panel.copies);
        let open = boards.filter(|(board, _)| board.is_waiting());
        open.flat_map(|(_, copies)| copies.iter().cloned()).collect()
    }

    /// `pin.stale` and the like of the boards, and of the array.
    pub(crate) fn panel_pin_findings(&self) -> Vec<Diagnostic> {
        let Some(panel) = self.panel() else {
            return Vec::new();
        };
        let mut out: Vec<Diagnostic> = panel.unreadable.iter().cloned().collect();
        out.extend(panel.boards.iter().flat_map(Build::layout_pin_findings));
        out
    }

    /// The pins of the boards and of the array.
    pub(crate) fn panel_writes(&self) -> Vec<PinWrite> {
        let Some(panel) = self.panel() else {
            return Vec::new();
        };
        let mut out: Vec<PinWrite> = Vec::new();
        for write in panel.boards.iter().flat_map(Build::layout_writes) {
            if out.iter().all(|w| w.path != write.path) {
                out.push(write);
            }
        }
        let anew = self.options().solve.panel.as_ref().is_some_and(|w| w.fresh);
        if panel.unreadable.is_some() && !anew {
            return out;
        }
        let known = self.known_contexts();
        out.extend(panel.outcome.file.clone().map(|mut file: PinFile| {
            file.retain_users(|user| known.contains(user.split(':').next().unwrap_or(user)));
            PinWrite {
                path: pins::path(PANEL, &panel.subject),
                text: file.to_text(),
            }
        }));
        out
    }

    /// How the panel solver came to the array; `None` where the design is no panel.
    pub fn panel_outcome(&self) -> Option<&Outcome> {
        self.panel().map(|p| &p.outcome)
    }

    /// The outcomes of the boards on a panel or in a device, with the names of their modules.
    pub fn board_outcomes(&self) -> Vec<(String, &crate::Outcomes)> {
        let boards = self.panel().into_iter().flat_map(|p| &p.boards);
        let boards = boards.chain(self.device().unwrap_or_default().iter().map(|b| &b.build));
        boards
            .filter_map(|b| Some((b.pins()?.subject.clone(), b.layout().pinned.as_ref()?)))
            .collect()
    }

    /// How many boards of each design are on one panel; empty where the design is none.
    pub fn boards_per_panel(&self) -> Vec<(String, usize)> {
        let design = &self.elaborated().design;
        let Some(panel) = self.panel() else {
            return Vec::new();
        };
        let named = panel.copies.iter().filter_map(|copies| {
            let of = design.instances().get(copies.first()?)?;
            Some((of.type_name().to_owned(), copies.len()))
        });
        named.collect()
    }
}

fn read_pins(text: &str) -> Result<PinFile, String> {
    PinFile::from_text(text).map_err(|e| e.to_string())
}

fn given(
    values: &zap_lang::query::world::World<'_>,
    asked: &Asked,
    plan: &zap_model::PanelPlan,
) -> Option<Vec<(Arc<str>, Value)>> {
    Some(vec![(asking::PLAN.into(), asking::value(values, asked, plan)?)])
}

/// What the panel solver sees of a finished board; `None` without a design.
fn shape(of: &Build) -> Option<BoardShape> {
    of.design()?;
    let board = &of.layout().board;
    let design = &of.elaborated().design;
    let parts = zap_rules::drc::part_boxes(design, board, &of.setup().footprints);
    let tracks = board.copper.iter().filter_map(|c| match &c.geometry {
        CopperGeometry::Track { points, width } => Some((points, *width)),
        // A zone ends at one distance all along the edge: no place for a tab is better than another.
        CopperGeometry::Area(_) => None,
    });
    let tracks = tracks.flat_map(|(points, width)| {
        let half = width.0 / 2;
        points.windows(2).map(move |w| {
            let (a, b) = (w[0], w[1]);
            let low = Point2::new(Nm(a.x.0.min(b.x.0) - half), Nm(a.y.0.min(b.y.0) - half));
            (
                low,
                Point2::new(Nm(a.x.0.max(b.x.0) + half), Nm(a.y.0.max(b.y.0) + half)),
            )
        })
    });
    let vias = board.vias.iter().map(|v| {
        let half = v.diameter.0 / 2;
        let low = Point2::new(Nm(v.at.x.0 - half), Nm(v.at.y.0 - half));
        (low, Point2::new(Nm(v.at.x.0 + half), Nm(v.at.y.0 + half)))
    });
    Some(BoardShape {
        outline: board.outline.outer.clone(),
        parts: parts.iter().map(|b| (b.min, b.max)).collect(),
        copper: tracks.chain(vias).collect(),
    })
}
