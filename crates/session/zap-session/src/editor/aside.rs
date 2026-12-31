//! Questions about another design than the one the session shows: another context ([`Query::context`]), or the texts as an
//! edit would leave them ([`zap_protocol::EditText::dry_run`], [`zap_protocol::Apply::dry_run`]). Each takes a build of its own, so an editor answers it in an
//! [`AsideJob`] off its thread, and what everybody sees stays as it is.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use zap_base::diag::{Report, report_all};
use zap_base::world::{Root, World as _};
use zap_build::{Build, Checks};
use zap_protocol::order::Solvable;
use zap_protocol::{Query, QueryResult, RequestId};

use super::core::reports;
use super::query::{NoAnswer, answer, in_context, read_only};
use super::solve::{Solved, solve};
use super::{ClientId, codes};
use crate::ops::Project;

use crate::rights::Actor;

/// How many builds are kept for the next question about the same text: that of the text itself and one of another context.
const KEPT: usize = 2;

#[derive(Clone, Debug)]
pub(super) enum Asked {
    /// About another context.
    Query(Box<Query>),
    /// About a part, which takes a small build of its own beside that of the session.
    Part(Box<Query>),
    /// What these texts would make worse.
    Texts(Box<Project>),
    /// What solving comes to; pinned at once for who wants that.
    Solve {
        of: Solvable,
        fresh: bool,
        pin: Option<Actor>,
    },
    /// What operations that lead to these texts would make worse.
    Operations(Box<Edited>),
}

/// The texts after operations, and what checking the operations found already.
#[derive(Clone, Debug)]
pub(super) struct Edited {
    pub after: Project,
    /// The new errors of the design.
    pub errors: Vec<Report>,
    pub notes: Vec<Report>,
}

impl Asked {
    /// The context of the build it takes; `None` for the design of the text as the session shows it.
    fn context(&self) -> Option<String> {
        match self {
            Asked::Query(query) => query.context().map(str::to_owned),
            Asked::Part(_) | Asked::Texts(_) | Asked::Operations(_) | Asked::Solve { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Told {
    Answer(QueryResult),
    Solved {
        of: Solvable,
        fresh: bool,
        pin: Option<Actor>,
        solved: Box<Solved>,
    },
    /// The findings that the edit would cause, and what there is to say besides.
    Findings {
        findings: Vec<Report>,
        notes: Vec<Report>,
    },
}

type Kept = (Option<String>, Arc<Build>);

/// A question to answer, anywhere.
#[derive(Clone, Debug)]
pub struct AsideJob {
    generation: u64,
    client: ClientId,
    id: RequestId,
    now: Arc<Build>,
    kept: Option<Arc<Build>>,
    asked: Asked,
}

/// What came of an [`AsideJob`], for [`crate::editor::Input::Aside`].
#[derive(Clone, Debug)]
pub struct AsideDone {
    generation: u64,
    pub(super) client: ClientId,
    pub(super) id: RequestId,
    kept: Option<Kept>,
    pub(super) told: Result<Told, NoAnswer>,
}

// A question is answered once.
impl PartialEq for AsideDone {
    fn eq(&self, other: &AsideDone) -> bool {
        (self.client, self.id) == (other.client, other.id)
    }
}

impl Eq for AsideDone {}

impl AsideJob {
    /// Answers it (slow: up to two builds with their checks).
    pub fn run(&self) -> AsideDone {
        if let Asked::Solve { of, fresh, pin } = &self.asked {
            let told = solve(&self.now, *of, *fresh).map(|solved| Told::Solved {
                of: *of,
                fresh: *fresh,
                pin: pin.clone(),
                solved: Box::new(solved),
            });
            return self.done(None, told);
        }
        if let Asked::Part(query) = &self.asked {
            return self.done(None, answer(&self.now, query, None).map(Told::Answer));
        }
        let made = match (&self.kept, self.asked.context()) {
            (Some(kept), _) => Ok(Arc::clone(kept)),
            (None, Some(context)) => in_context(&self.now, &context).map(Arc::new),
            (None, None) => {
                let options = read_only(&self.now);
                let build = Build::new(self.now.files().clone(), self.now.root(), options);
                Ok(Arc::new(build.after(&self.now)))
            }
        };
        let build = match made {
            Ok(build) => build,
            Err(no) => return self.done(None, Err(no)),
        };
        let told = match &self.asked {
            Asked::Query(query) | Asked::Part(query) => answer(&build, query, None).map(Told::Answer),
            Asked::Solve { of, fresh, .. } => solve(&build, *of, *fresh)
                .map(|solved| Told::Answer(QueryResult::Solve(Box::new(solved.report)))),
            Asked::Texts(after) => rebuilt(&build, after).map(|after| Told::Findings {
                findings: worse(all_findings(&build), all_findings(&after)),
                notes: Vec::new(),
            }),
            Asked::Operations(edited) => rebuilt(&build, &edited.after).map(|after| {
                let mut findings = edited.errors.clone();
                let of_board = worse(board_findings(&build), board_findings(&after));
                findings.extend(of_board.into_iter().filter(|f| !edited.errors.contains(f)));
                Told::Findings {
                    findings,
                    notes: edited.notes.clone(),
                }
            }),
        };
        self.done(Some((self.asked.context(), build)), told)
    }

    /// It ended without an answer, by a defect of the program: `why` is for people.
    pub fn failed(&self, code: &'static str, why: String) -> AsideDone {
        self.done(None, Err(NoAnswer::new(code, why)))
    }

    fn done(&self, kept: Option<Kept>, told: Result<Told, NoAnswer>) -> AsideDone {
        AsideDone {
            generation: self.generation,
            client: self.client,
            id: self.id,
            kept,
            told,
        }
    }
}

/// The build of the texts `after`, made from `before`. The two share what laying a board out leaves for the next one, so
/// that asking of one place after the other of a part that is being dragged costs what each changes.
fn rebuilt(before: &Build, after: &Project) -> Result<Build, NoAnswer> {
    let root = after.world().resolve(&Root::Project, after.root());
    let root = root.map_err(|_| {
        let message = format!("without `{}` the project has no root file", after.root());
        NoAnswer::new(codes::NO_DESIGN, message)
    })?;
    Ok(Build::new(Arc::new(after.world().clone()), root, before.options().clone()).after(before))
}

fn all_findings(build: &Build) -> Vec<Report> {
    let analysis = build.analysis(Checks::All);
    report_all(&analysis.diagnostics, &analysis.sources)
}

/// What the rules say that need the board.
fn board_findings(build: &Build) -> Vec<Report> {
    reports(build.world(), &build.rule_findings().found)
}

/// What is in `new` and not in `had`. A finding that only moved to another line is not new.
fn worse(had: Vec<Report>, mut new: Vec<Report>) -> Vec<Report> {
    let key = |r: &Report| (r.code.clone(), r.path.clone(), r.message.clone());
    let mut before = BTreeMap::new();
    for report in had {
        *before.entry(key(&report)).or_insert(0_usize) += 1;
    }
    new.retain(|report| match before.get_mut(&key(report)) {
        Some(left) if *left > 0 => {
            *left -= 1;
            false
        }
        _ => true,
    });
    new
}

/// The questions that wait, in the order they were asked, and the builds that may answer the next.
#[derive(Debug, Default)]
pub(super) struct Asides {
    waiting: VecDeque<(ClientId, RequestId, Asked)>,
    is_running: bool,
    /// The state of the texts that `kept` is of.
    of: u64,
    kept: Vec<Kept>,
}

impl Asides {
    pub fn ask(&mut self, client: ClientId, id: RequestId, asked: Asked) {
        self.waiting.push_back((client, id, asked));
    }

    /// The next one to answer about the text of `now`. One at a time.
    pub fn take_job(&mut self, now: Option<&Arc<Build>>, generation: u64) -> Option<AsideJob> {
        if self.of != generation {
            self.kept.clear();
        }
        if self.is_running {
            return None;
        }
        let now = Arc::clone(now?);
        let (client, id, asked) = self.waiting.pop_front()?;
        self.is_running = true;
        let context = asked.context();
        let kept = self.kept.iter().find(|(of, _)| *of == context);
        Some(AsideJob {
            generation,
            client,
            id,
            now,
            kept: kept.map(|(_, build)| Arc::clone(build)),
            asked,
        })
    }

    /// Takes the builds of `done` in. Returns whether it is about the texts of `generation`.
    pub fn finish(&mut self, done: &mut AsideDone, generation: u64) -> bool {
        self.is_running = false;
        let is_current = done.generation == generation;
        if let Some((context, build)) = done.kept.take().filter(|_| is_current) {
            self.of = generation;
            self.kept.retain(|(of, _)| *of != context);
            self.kept.push((context, build));
            let old = self.kept.len().saturating_sub(KEPT);
            self.kept.drain(..old);
        }
        is_current
    }
}
