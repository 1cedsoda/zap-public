//! A device of several boards (spec section 14.4): each board is built and laid out as it is alone, from its own pins, and
//! stands where the `place`s and the mated connectors have it. A device has no copper of its own: what is made is its
//! boards.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::num::Nm;
use zap_geom::board::{Board, Placements};
use zap_geom::cad::Pose;
use zap_geom::footprint::Body3d;
use zap_geom::mech::device::{Assembled, Cable, Device, beside_each_other, body_of, exit, hang, reach};
use zap_geom::sketch::Polygon;
use zap_geom::stack::{FoldState, Folded};
use zap_lang::facts::mech::device as stated;
use zap_model::Path;
use zap_rules::drc::bodies::device::{Beside, Standing, Thing, between_boards};
use zap_solvers::board::LayoutSolution;
use zap_solvers::solver::pins;

use crate::build::{Build, COLLISION, Layout};
use crate::pins::{PinWrite, UNNAMED};

/// A mate or a `place` that cannot be, because the boards already stand otherwise (error, at the mate).
pub const MISFIT: Code = Code("mech.misfit");
/// A mated connector that does not say where it meets its other half (information, at the mate).
pub const FACELESS: Code = Code("mech.no_face");
/// Nothing says which connector is the plug or the socket of a mate (warning, at the mate).
pub const UNCLEAR: Code = Code("mech.unclear_mate");
/// A cable that is shorter than the way between its plugs (error, at the cable).
pub const SHORT: Code = Code("mech.short_cable");

/// Files for a fab are asked of a device, which has none of its own (error, at its header).
pub const NO_FILES: Code = Code("fab.device");
/// One board of a device, built as it is alone.
#[derive(Debug)]
pub struct DeviceBoard {
    pub path: Path,
    pub build: Build,
}

/// What stands beside the boards: an enclosure, a screw, a plug or a cable.
#[derive(Clone, Debug)]
pub struct Loose {
    pub path: Path,
    pub pose: Pose,
    pub body: Body3d,
}

/// A device put together: where everything stands.
#[derive(Debug)]
pub struct Assembly {
    /// Where each board stands, in the order of [`Build::device`].
    pub boards: Vec<Pose>,
    pub loose: Vec<Loose>,
    pub cables: Vec<Loose>,
    /// What is in each other's way.
    pub colliding: BTreeSet<(Thing, Thing)>,
    found: Vec<Diagnostic>,
}

impl DeviceBoard {
    /// The board as the device holds it: its bends closed.
    fn folded(&self) -> Option<Folded> {
        let stack = &self.build.layout().board.regions;
        let is_bent = !stack.bends.is_empty();
        is_bent.then(|| stack.fold(&FoldState::Bent).ok()).flatten()
    }

    /// A finding about this board alone, as the device says it.
    fn raised(&self, d: Diagnostic) -> Diagnostic {
        let path = match d.path.as_deref() {
            None | Some("") => Some(self.path.clone()),
            Some(text) => Path::parse(text).map(|p| self.path.join(&p)),
        };
        Diagnostic {
            path: path.map(|p| p.to_string()).or(d.path),
            ..d
        }
    }
}

impl Build {
    /// The boards of the design where it is a device of several, or one with mated connectors.
    pub fn device(&self) -> Option<&[DeviceBoard]> {
        let boards = self.device.get_or_init(|| {
            self.elaborated().mechanics.device.as_ref()?;
            let context = self.context_name();
            let context = context.as_deref().unwrap_or(UNNAMED);
            let program = self.checked();
            let boards = stated::boards(&program.values(self.outside()), self.design()?);
            let boards = boards.into_iter().map(|(path, of)| DeviceBoard {
                build: self.build_of(&of, pins::user(context, &path), &format!("{path}.")),
                path,
            });
            Some(boards.collect())
        });
        boards.as_deref()
    }

    /// The boards where they stand, with what is beside them. Lays every board out.
    pub fn assembly(&self) -> Option<&Assembly> {
        self.assembly
            .get_or_init(|| {
                let device = self.elaborated().mechanics.device.as_ref()?;
                Some(self.put_together(device, self.device()?))
            })
            .as_ref()
    }

    /// Whether [`Build::assembly`] has nothing left to do.
    pub fn is_assembled(&self) -> bool {
        self.device().is_none() || self.assembly.get().is_some()
    }

    fn put_together(&self, device: &Device, boards: &[DeviceBoard]) -> Assembly {
        let folded: Vec<Option<Folded>> = boards.iter().map(DeviceBoard::folded).collect();
        let on_board = |board: &Path, part: &Path| {
            let index = boards.iter().position(|b| b.path == *board)?;
            let board = &boards[index].build.layout().board;
            let world = board.placements.world(part)?;
            Some(board.body_pose(folded[index].as_ref(), &world))
        };
        let mut placed = device.assemble(&on_board);
        let models = &self.with_models().models;
        let bodies: BTreeMap<&Path, Body3d> = device
            .beside
            .iter()
            .map(|b| (&b.path, body_of(b, models).unwrap_or_default()))
            .collect();
        apart(&mut placed, device, boards, &bodies);
        let pose_of = |path: &Path| placed.standing.get(path).map(|s| s.pose);

        let poses: Vec<Pose> = boards
            .iter()
            .map(|b| pose_of(&b.path).unwrap_or_default())
            .collect();
        // A plug of which nobody knows where it is stands nowhere.
        let is_lost = |path: &Path| {
            device.is_loose(path)
                && placed.faceless.iter().any(|(mate, _)| {
                    let mate = device.mates.get(*mate);
                    mate.is_some_and(|m| m.plug == *path || m.socket == *path)
                })
        };
        let loose = bodies.iter().filter_map(|(path, body)| {
            let known = pose_of(path);
            Some(Loose {
                path: (*path).clone(),
                pose: match known {
                    Some(pose) => pose,
                    None if is_lost(path) => return None,
                    None => device.frame(path),
                },
                body: body.clone(),
            })
        });
        let loose: Vec<Loose> = loose.collect();

        let mut found = Vec::new();
        found.extend(misfits(device, &placed));
        let cables: Vec<Loose> = device
            .cables
            .iter()
            .filter_map(|cable| self.laid(cable, device, &placed, &bodies, &mut found))
            .collect();

        let standing: Vec<Standing<'_>> = boards
            .iter()
            .zip(&poses)
            .zip(&folded)
            .map(|((b, pose), folded)| Standing {
                path: &b.path,
                pose: *pose,
                design: &b.build.elaborated().design,
                board: &b.build.layout().board,
                layout: &b.build.elaborated().layout,
                footprints: &b.build.with_models().footprints,
                folded: folded.as_ref(),
            })
            .collect();
        let is_plug = |path: &Path| device.mates.iter().any(|m| m.plug == *path || m.socket == *path);
        let beside: Vec<Beside<'_>> = loose
            .iter()
            .map(|l| Beside {
                path: &l.path,
                pose: l.pose,
                body: &l.body,
                is_plug: is_plug(&l.path),
            })
            .collect();
        let mated: Vec<(Path, Path)> = device
            .mates
            .iter()
            .map(|m| (m.plug.clone(), m.socket.clone()))
            .collect();
        let colliding = between_boards(&standing, &beside, &mated);
        found.extend(colliding.iter().map(|(a, b)| self.collision(a, b)));
        Assembly {
            boards: poses,
            loose,
            cables,
            colliding,
            found,
        }
    }

    /// The picture of a cable; `None` where one of its plugs has no mating face to leave from.
    fn laid(
        &self,
        cable: &Cable,
        device: &Device,
        placed: &Assembled,
        bodies: &BTreeMap<&Path, Body3d>,
        found: &mut Vec<Diagnostic>,
    ) -> Option<Loose> {
        let end = |of: &Path| {
            let standing = placed.standing.get(of)?;
            let nothing = Body3d::default();
            let body = bodies.get(of).unwrap_or(&nothing);
            Some((exit(body, device.faces.get(of)?, &standing.pose), standing.group))
        };
        let ((a, group), (b, other)) = (end(&cable.ends[0])?, end(&cable.ends[1])?);
        let way = reach(&a, &b);
        // Boards that nothing but the cable relates stand beside each other in the picture alone.
        let longest = cable.length.map(|(_, high)| high).filter(|_| group == other);
        if let Some(longest) = longest.filter(|l| *l < way) {
            let message = format!(
                "`{}` is {} long at most, and its ends are {} apart",
                cable.path,
                mm(longest),
                mm(way)
            );
            let of = Diagnostic::error(SHORT, cable.span, message).with_path(cable.path.to_string());
            found.push(of.with_hint("make the cable longer, or put the boards nearer to each other"));
        }
        let long = cable
            .length
            .map_or(way.0 + way.0 / 10, |(low, high)| low.0.midpoint(high.0));
        Some(Loose {
            path: cable.path.clone(),
            pose: Pose::default(),
            body: hang(&a, &b, Nm(long.max(way.0)), cable.diameter),
        })
    }

    /// `mech.collision` for two things of a device, as the check says it of two on one board.
    fn collision(&self, a: &Thing, b: &Thing) -> Diagnostic {
        let named = |thing: &Thing| match thing {
            Thing::Part(path) => (format!("`{path}`"), path.clone()),
            Thing::Board(path) => (format!("the board `{path}`"), path.clone()),
        };

        let ((first, path), (second, other)) = (named(a), named(b));
        let message = format!("{first} and {second} are in each other's way");
        Diagnostic::error(COLLISION, self.span_of(&path), message)
            .with_label(self.span_of(&other), second)
            .with_path(path.to_string())
            .with_hint("move one of them, or waive the pair when they are made to fit")
    }

    /// What a view colours: the things in each other's way that nobody waived.
    pub fn device_collisions(&self) -> BTreeSet<&Thing> {
        let Some(assembly) = self.assembly() else {
            return BTreeSet::new();
        };
        let is_found = |(a, b): &&(Thing, Thing)| {
            let mut found = vec![self.collision(a, b)];
            zap_lang::project::waive(&self.elaborated().waivers, &mut found, &Placements::new());
            !found.is_empty()
        };
        let hits = assembly.colliding.iter().filter(is_found);
        hits.flat_map(|(a, b)| [a, b]).collect()
    }

    fn span_of(&self, path: &Path) -> Span {
        let design = &self.elaborated().design;
        design.instance(path).map_or(Span::DETACHED, |i| i.span)
    }

    /// What is wrong with how the device goes together, and what each of its boards has to say of its copper.
    pub(crate) fn device_findings(&self) -> Vec<Diagnostic> {
        let Some(boards) = self.device() else {
            return Vec::new();
        };
        let mut out: Vec<Diagnostic> = self.assembly().map_or_else(Vec::new, |a| a.found.clone());
        for b in boards {
            out.extend(b.build.copper_findings().into_iter().map(|d| b.raised(d)));
            out.extend(b.build.solved_relations().into_iter().map(|d| b.raised(d)));
        }
        out
    }

    /// Why there are no files of the design for a fab: it is a device, and its boards are made.
    pub fn is_made_in_parts(&self) -> Option<Diagnostic> {
        let names: Vec<String> = self.device()?.iter().map(|b| format!("`{}`", b.path)).collect();
        let message = format!(
            "a device is made as its boards ({}), and has no files of its own for a fab",
            names.join(", ")
        );
        let of = Diagnostic::error(NO_FILES, self.span_of(&Path::root()), message);
        Some(of.with_hint("export each board from a context that has it as its root: `context MainBoard { root: MainBoard() }`"))
    }
    /// `pin.stale` and the like of the boards.
    pub(crate) fn device_pin_findings(&self) -> Vec<Diagnostic> {
        let boards = self.device().unwrap_or_default().iter();
        boards
            .flat_map(|b| b.build.layout_pin_findings().into_iter().map(|d| b.raised(d)))
            .collect()
    }

    /// The pins of the boards.
    pub(crate) fn device_writes(&self) -> Vec<PinWrite> {
        let boards = self.device().unwrap_or_default().iter();
        let mut out: Vec<PinWrite> = Vec::new();
        for write in boards.flat_map(|b| b.build.layout_writes()) {
            if out.iter().all(|w| w.path != write.path) {
                out.push(write);
            }
        }
        out
    }

    /// The layout of a device: none. Its boards have theirs.
    pub fn without_board(&self) -> Layout {
        Layout {
            board: Board::new(Polygon::new(Vec::new()), self.setup().stackup.clone()),
            joins: Default::default(),
            solution: LayoutSolution {
                placements: Placements::new(),
                moved: Vec::new(),
                solved: true,
                diagnostics: Vec::new(),
            },
            places: Vec::new(),
            pinned: None,
        }
    }
}

fn mm(v: Nm) -> String {
    format!("{:.1} mm", v.0 as f64 / 1e6)
}

/// Sets the groups that nothing relates to the device beside each other.
fn apart(placed: &mut Assembled, device: &Device, boards: &[DeviceBoard], bodies: &BTreeMap<&Path, Body3d>) {
    let groups = placed.standing.values().map(|s| s.group + 1).max().unwrap_or(1);
    let mut extents: Vec<Option<(Nm, Nm)>> = vec![None; groups];
    let mut take = |group: usize, points: &mut dyn Iterator<Item = [Nm; 3]>| {
        for [x, ..] in points {
            let of = extents[group].get_or_insert((x, x));
            *of = (of.0.min(x), of.1.max(x));
        }
    };
    for b in boards {
        let Some(standing) = placed.standing.get(&b.path) else {
            continue;
        };
        let board = &b.build.layout().board;
        let top = board.stackup.thickness();
        let corners = board
            .outline
            .outer
            .iter()
            .flat_map(|p| [[p.x, p.y, Nm::ZERO], [p.x, p.y, top]]);
        take(standing.group, &mut corners.map(|p| standing.pose.apply(p)));
    }
    for (path, body) in bodies {
        let Some((lo, hi)) = body.bounds() else { continue };
        let (pose, group) = match placed.standing.get(*path) {
            Some(standing) => (standing.pose, standing.group),
            None => (device.frame(path), 0),
        };
        let corner = |i: usize| [0, 1, 2].map(|k| if i >> k & 1 == 0 { lo[k] } else { hi[k] });
        take(group, &mut (0..8).map(|i| pose.apply(corner(i))));
    }
    let shifts = beside_each_other(&extents);
    for standing in placed.standing.values_mut() {
        let x = &mut standing.pose.at[0];
        *x = Nm(x.0.saturating_add(shifts[standing.group].0));
    }
}

/// A mate in a message: the instance that states it, which the device itself is where `mated` stands in it.
fn mate_name(path: &Path) -> String {
    if path.is_root() {
        return "a mate of the device".to_owned();
    }
    format!("`{path}`")
}

/// What keeps the mates from being as they are stated.
fn misfits(device: &Device, placed: &Assembled) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for misfit in &placed.misfits {
        let Some(mate) = device.mates.get(misfit.mate) else {
            continue;
        };
        let turn = misfit.turn.0 as f64 / 1e6;
        let message = format!(
            "{} cannot be closed: `{}` and `{}` are {} apart and turned by {turn:.1}° where the boards stand",
            mate_name(&mate.path),
            mate.plug,
            mate.socket,
            mm(misfit.gap)
        );
        let of = Diagnostic::error(MISFIT, mate.span, message).with_path(mate.path.to_string());
        out.push(of.with_hint(
            "one connector is enough to say where a board stands: move the other one on its board, or take back a `place`",
        ));
    }
    for (mate, part) in &placed.faceless {
        let Some(mate) = device.mates.get(*mate) else {
            continue;
        };
        let message = format!(
            "nothing says where `{part}` meets its other half, so {} does not say how the boards stand",
            mate_name(&mate.path)
        );
        let of = Diagnostic::info(FACELESS, mate.span, message).with_path(mate.path.to_string());
        out.push(of.with_hint(
            "give the connector a package that states a `mating_face`, or state one in the component",
        ));
    }
    out.extend(device.unclear.iter().map(|(path, span, why)| {
        let message = format!("{} does not say how the boards stand: {why}", mate_name(path));
        Diagnostic::warning(UNCLEAR, *span, message).with_path(path.to_string())
    }));
    out
}
