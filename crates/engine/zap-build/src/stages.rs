//! The assembly stages of the context in force (spec section 10.4): which parts each one puts on the board, where they
//! come from, and what its files say about them.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::Diagnostic;
use zap_base::num::{Angle, Point2};
use zap_geom::layers::Side;
use zap_io::gerber::probe::{self, NetCoverage, TestStage};
use zap_io::gerber::{Assembler, FabData, FabInput, StageParts, stage_lines};
use zap_lang::facts::production::{Production, Stage, StageKind, Stock, SupplyLayer, TestSetup};
use zap_model::{Path, refdes};
use zap_solvers::supply::{Draw, LayerKind, LayerName};

use crate::Build;

/// The provider that has a parts library of its own.
const JLCPCB: &str = "Jlcpcb";

/// The form of the files for the provider `by`, as `std::fab::Provider` calls it.
fn assembler(by: &str) -> Assembler {
    match by {
        JLCPCB => Assembler::Jlcpcb,
        "Pcbway" => Assembler::Pcbway,
        _ => Assembler::Generic,
    }
}

/// The directory of a test stage.
const TEST: &str = "test";

/// A test stage and where its needles can touch the nets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probing {
    /// The directory of its files: `test`, and `test-2` for the second one.
    pub dir: String,
    /// Empty without a stage.
    pub by: String,
    /// By name.
    pub nets: Vec<NetCoverage>,
}

impl Probing {
    pub fn coverage_csv(&self) -> String {
        probe::write_coverage(&self.nets)
    }

    pub fn fixture_csv(&self) -> String {
        probe::write_fixture(&self.nets)
    }

    /// How many of the nets a needle of the fixture touches, and all of them.
    pub fn touched(&self) -> (usize, usize) {
        let touched = self.nets.iter().filter(|n| n.probe.is_some()).count();
        (touched, self.nets.len())
    }
}

/// A stage that puts parts on the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssemblyStage {
    /// The directory of its files: `smt`, and `smt-2` for the second one of a kind.
    pub dir: String,
    pub kind: StageKind,
    pub by: String,
    pub parts: BTreeSet<Path>,
}

impl AssemblyStage {
    /// The form its files have.
    pub fn form(&self) -> Assembler {
        assembler(&self.by)
    }
}

/// A part somebody places by hand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandPart {
    pub path: Path,
    /// As printed on the board: the person has the board, not the files of an assembler.
    pub designator: String,
    pub part: String,
    pub value: String,
    pub package: String,
    /// The shelf or the offer the lock has it from; empty without one.
    pub source: String,
    /// `None` for a part without a place.
    pub at: Option<(Point2, Angle, Side)>,
}

/// The layer in files and messages.
pub(crate) fn layer_name(layer: &SupplyLayer) -> LayerName {
    match layer {
        SupplyLayer::Shelf(name) => LayerName::new(LayerKind::Shelf, name),
        SupplyLayer::JlcpcbPrivate(name) => LayerName::new(LayerKind::JlcpcbPrivate, name),
        SupplyLayer::Jlcpcb => LayerName::new(LayerKind::Jlcpcb, ""),
        SupplyLayer::Distributors(_) => LayerName::new(LayerKind::Distributors, ""),
    }
}

/// The layers a stage takes its parts from, in the order of the context's `supply`.
fn layers_of(stage: &Stage, supply: &[SupplyLayer]) -> Vec<LayerName> {
    let of_provider = |kind: LayerKind| match stage.by.as_str() {
        JLCPCB => matches!(kind, LayerKind::Jlcpcb | LayerKind::JlcpcbPrivate),
        // Who assembles in house has no stock but the shelves and what is ordered for it.
        "InHouse" => kind != LayerKind::JlcpcbPrivate,
        _ => kind == LayerKind::Distributors,
    };
    // Parts in the account of a customer at JLCPCB do not leave JLCPCB.
    let sent = |kind: LayerKind| kind != LayerKind::JlcpcbPrivate || stage.by == JLCPCB;
    let all = supply.iter().map(layer_name);
    let mut out: Vec<LayerName> = match &stage.stock {
        Stock::Layers(layers) => layers.iter().map(layer_name).collect(),
        Stock::Provider => all.filter(|l| of_provider(l.kind)).collect(),
        Stock::Consigned => all.filter(|l| sent(l.kind)).collect(),
    };
    let mut seen = BTreeSet::new();
    out.retain(|l| seen.insert(l.clone()));
    out
}

/// Who assembles each part and which layers it may come from; nothing for a context without assembly stages.
pub(crate) fn draws(production: &Production) -> BTreeMap<Path, Draw> {
    let mut out = BTreeMap::new();
    for stage in production.stages.iter().filter(|s| s.kind.assembles()) {
        let draw = Draw {
            by: stage.by.clone(),
            layers: layers_of(stage, &production.supply),
        };
        out.extend(stage.parts.iter().map(|path| (path.clone(), draw.clone())));
    }
    out
}

impl Build {
    /// The stages that put parts on the board, in the order of the context.
    pub fn assembly_stages(&self) -> Vec<AssemblyStage> {
        let stages = self.production().map_or(&[][..], |p| &p.stages);
        let mut of_kind: BTreeMap<&str, usize> = BTreeMap::new();
        let assembling = stages.iter().filter(|s| s.kind.assembles());
        assembling
            .map(|stage| {
                let name = stage.kind.name();
                let count = of_kind.entry(name).or_default();
                *count += 1;
                AssemblyStage {
                    dir: match *count {
                        1 => name.to_owned(),
                        n => format!("{name}-{n}"),
                    },
                    kind: stage.kind,
                    by: stage.by.clone(),
                    parts: stage.parts.iter().cloned().collect(),
                }
            })
            .collect()
    }

    /// The test stages of the context with what they can touch, in their order.
    pub fn test_stages(&self) -> Vec<Probing> {
        let stages = self.production().map_or(&[][..], |p| &p.stages);
        let mut standing: BTreeSet<Path> = BTreeSet::new();
        let mut out = Vec::new();
        for stage in stages {
            standing.extend(stage.parts.iter().cloned());
            let Some(setup) = &stage.test else { continue };
            let dir = match out.len() {
                0 => TEST.to_owned(),
                n => format!("{TEST}-{}", n + 1),
            };
            out.push(self.probing(dir, &stage.by, setup, standing.clone()));
        }
        out
    }

    /// The test stages of the context; without one what could be touched on the finished board.
    pub fn test_stages_or_usual(&self) -> Vec<Probing> {
        let stages = self.test_stages();
        if !stages.is_empty() {
            return stages;
        }
        vec![self.probing(TEST.to_owned(), "", &TestSetup::default(), self.fitted())]
    }

    /// The parts of the finished board.
    pub(crate) fn fitted(&self) -> BTreeSet<Path> {
        let design = &self.elaborated().design;
        let all = design.instances().keys().cloned();
        all.filter(|path| design.is_fitted(path)).collect()
    }

    /// What the fab gets, with the designators of the assembly.
    pub(crate) fn fab_data(&self) -> FabData {
        let input = FabInput {
            designators: Some(&self.designators().assembly),
            ..FabInput::new(
                self.name(),
                &self.elaborated().design,
                &self.layout().board,
                &self.setup().footprints,
            )
        };
        zap_io::gerber::collect(&input).0
    }

    /// Where the nets of `data`, the board of this build with the parts `standing` on it, can be touched.
    pub(crate) fn coverage(
        &self,
        data: &FabData,
        setup: &TestSetup,
        standing: BTreeSet<Path>,
    ) -> Vec<NetCoverage> {
        let stage = TestStage {
            standing,
            named: setup.probes.iter().map(Path::to_string).collect(),
            side: setup.side,
            min_pad: setup.min_pad,
            pitch: setup.pitch,
        };
        probe::coverage(data, &stage)
    }

    fn probing(&self, dir: String, by: &str, setup: &TestSetup, standing: BTreeSet<Path>) -> Probing {
        Probing {
            dir,
            by: by.to_owned(),
            nets: self.coverage(&self.fab_data(), setup, standing),
        }
    }

    /// The stages as the parts lists and placement files are divided.
    pub(crate) fn stage_parts(&self) -> Vec<StageParts> {
        let stages = self.assembly_stages().into_iter();
        stages
            .map(|s| StageParts {
                by: assembler(&s.by),
                by_hand: s.kind == StageKind::Hand,
                parts: s.parts,
            })
            .collect()
    }

    /// What somebody has to place in `stage`, by the designators on the board.
    pub fn hand_parts(&self, stage: &AssemblyStage) -> Result<Vec<HandPart>, Diagnostic> {
        let design = &self.elaborated().design;
        let setup = self.setup();
        let board = &self.layout().board;
        let input = FabInput {
            supply: self
                .supplier()?
                .map(|s| s as &dyn zap_io::gerber::bom::BomSupplier),
            ..FabInput::new(self.name(), design, board, &setup.footprints)
        };
        let parts = StageParts {
            by: Assembler::Generic,
            by_hand: true,
            parts: stage.parts.clone(),
        };
        let print = &self.designators().print;
        let mut out = Vec::new();
        for line in stage_lines(&input, &Default::default(), &parts) {
            let bought = line.manufacturer.iter().chain(&line.mpn);
            let bought = bought.map(String::as_str).collect::<Vec<_>>().join(" ");
            let part = match bought.is_empty() {
                true => line.part.rsplit("::").next().unwrap_or_default().to_owned(),
                false => bought,
            };
            let source = line.supply.as_ref().map_or_else(String::new, |s| {
                format!("{} {}", s.distributor, s.sku).trim().to_owned()
            });
            for path in line.references.iter().filter_map(|r| Path::parse(r)) {
                let world = board.placements.world(&path);
                out.push(HandPart {
                    designator: print.get(&path).map_or_else(|| path.to_string(), str::to_owned),
                    part: part.clone(),
                    value: line.value.as_ref().map_or_else(String::new, |v| v.text.clone()),
                    package: line.footprint.clone(),
                    source: source.clone(),
                    at: world.map(|w| {
                        let to = w.frame.translation;
                        (Point2::new(to.x, to.y), w.frame.rotation.normalized(), w.side)
                    }),
                    path,
                });
            }
        }
        out.sort_by(|a, b| refdes::compare(&a.designator, &b.designator));
        Ok(out)
    }
}
