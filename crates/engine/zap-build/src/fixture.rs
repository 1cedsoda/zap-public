//! The needles of a test fixture (spec section 12.12). The fixture is the design; the board under test is built and laid
//! out as it is alone, from its own pins, and what can be touched on it goes to the parameter that asks.

use std::sync::Arc;

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::num::{Nm, Point2};
use zap_geom::layers::Side;
use zap_io::gerber::FabData;
use zap_lang::facts::needles::{self, Answer};
use zap_lang::facts::production::TestSetup;
use zap_lang::query::design::Design;
use zap_lang::query::value::Value;
use zap_model::Path;
use zap_solvers::solver::pins;

use crate::build::Build;
use crate::pins::UNNAMED;

/// Nets of the board under test that no needle reaches (information, at the root).
pub const UNREACHED: Code = Code("fixture.unreached");

/// Thinner holes hold a part and no pin of a fixture.
const LEAST_GUIDE: Nm = Nm(2_000_000);
/// What the design was asked for as a fixture.
#[derive(Debug)]
pub(crate) struct UnderTest {
    pub board: Build,
    /// The parameter with its answer.
    pub given: Vec<(Arc<str>, Value)>,
    /// The nets without a needle, and why.
    unreached: Vec<(String, &'static str)>,
}

/// The round holes without copper that a pin fits into.
fn guides(data: &FabData) -> impl Iterator<Item = (Point2, Nm)> {
    let bare = data.drills.iter().filter(|d| !d.plated && d.is_through());
    let holes = bare.flat_map(|d| &d.holes);
    let round = holes.filter(|h| h.end.is_none() && h.diameter >= LEAST_GUIDE);
    round.map(|h| (h.at, h.diameter))
}
impl Build {
    /// The board that the design tests, once it is built; `None` where the design is no fixture.
    pub(crate) fn under_test(&self) -> Option<&UnderTest> {
        self.design();
        self.under_test.get()?.as_deref()
    }

    /// Lays the board under test out; `None` where `design`, built without an answer, does not ask for one.
    pub(crate) fn needled(&self, design: &Design) -> Option<UnderTest> {
        let program = self.checked();
        let values = program.values(self.outside());
        let asked = needles::asked(&values, design)?;
        let context = self.context_name();
        let user = pins::user(context.as_deref().unwrap_or(UNNAMED), &Path::root());
        let board = self.build_of(&asked.of, user, &format!("{}.", asked.param));
        board.design()?;
        let setup = TestSetup {
            probes: Vec::new(),
            side: Some(asked.side),
            min_pad: asked.min_width,
            pitch: asked.pitch,
        };
        let data = board.fab_data();
        let nets = board.coverage(&data, &setup, board.fitted());
        // From above the needles a board that lies on its face is seen mirrored.
        let seen = |p: Point2| match asked.side {
            Side::Bottom => p,
            Side::Top => Point2::new(Nm(-p.x.0), p.y),
        };
        let needles = nets.iter().filter_map(|n| {
            let place = n.probe()?;
            Some((n.net.clone(), seen(place.at), place.size.0.min(place.size.1)))
        });
        let laid = &board.layout().board;
        let outline = std::iter::once(&laid.outline.outer).chain(&laid.outline.holes);
        let answer = Answer {
            needles: needles.collect(),
            guides: guides(&data).map(|(at, d)| (seen(at), d)).collect(),
            outline: outline
                .map(|ring| ring.iter().map(|p| seen(*p)).collect())
                .collect(),
        };
        let value = needles::value(&values, &asked, &answer)?;
        let unreached = nets.iter().filter_map(|n| Some((n.net.clone(), n.why?)));
        Some(UnderTest {
            unreached: unreached.collect(),
            given: vec![(asked.param, value)],
            board,
        })
    }

    /// What the board under test says about the fixture: which nets no needle reaches, and that its copper is not settled.
    pub(crate) fn fixture_findings(&self) -> Vec<Diagnostic> {
        let Some(test) = self.under_test() else {
            return Vec::new();
        };
        let root = self.elaborated().design.instance(&Path::root());
        let at = root.map_or(Span::DETACHED, |i| i.span);
        let mut out: Vec<Diagnostic> = test.board.layout_pin_findings();
        if !test.unreached.is_empty() {
            let mut names: Vec<String> = test.unreached.iter().map(|(net, _)| format!("`{net}`")).collect();
            let rest = names.len().saturating_sub(8);
            names.truncate(8);
            if rest > 0 {
                names.push(format!("{rest} more"));
            }
            let message = format!("no needle reaches these nets: {}", names.join(", "));
            let mut whys: Vec<&str> = test.unreached.iter().map(|(_, why)| *why).collect();
            whys.sort_unstable();
            whys.dedup();
            let found = Diagnostic::info(UNREACHED, at, message);
            out.push(whys.into_iter().fold(found, |d, why| d.with_hint(why)));
        }
        out
    }
}
