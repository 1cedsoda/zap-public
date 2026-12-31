//! Tests (spec section 11.3) as elaboration sees them: the runs a test asks for, each with the design of its subject
//! and the conditions it states. What a condition reads of a run (`transient(..)`, `r.v(net)`) stays a call of the
//! kernel in it; whoever has a simulator answers those ([`super::geometry::force_condition`]).

use std::sync::Arc;

use super::super::program::{DefId, DefKind, Space};
use super::super::{Ref, Ty};
use super::context::{self, Context};
use super::design::{Design, build_made};
use super::eval::{Args, Bench, elaborate_bench, sweeps};
use super::fragment::{Assertion, Finding};
use super::value::{Loc, Value};
use super::world::World;

/// The most runs the lists of one test may ask for.
pub const MAX_CASES: usize = 1000;

/// A declared test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Test {
    pub def: DefId,
    /// The module it is about.
    pub subject: DefId,
}

/// A run of a test: one combination of the elements of its lists.
#[derive(Clone, Debug)]
pub struct Case {
    /// The parameters that differ between the runs of the test, as written.
    pub arguments: Vec<(Arc<str>, String)>,
    /// The subject with what the test adds; `None` where nothing could be built.
    pub design: Option<Design>,
    /// What the test asserts, in the order of its statements. References are relative to the subject.
    pub assertions: Vec<Assertion>,
    /// What is wrong with the test itself; the findings of the subject are those of the design.
    pub findings: Vec<Finding>,
    pub plan: Option<Plan>,
}

/// `plan(..)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub alternates: bool,
    pub samples: i64,
    pub seed: i64,
    pub loc: Loc,
}

/// The tests of the program that std does not declare, in the order of their files and statements.
pub fn tests(w: &World<'_>) -> Vec<Test> {
    let defs = w.program.def_ids();
    defs.filter_map(|def| {
        let of = w.program.def(def);
        if of.kind != DefKind::Module || w.program.is_std(of.file) || w.program.stmt(def).broken {
            return None;
        }
        let kind = w.signatures.modules.get(&def)?.kind.as_ref()?;
        if kind.name != "test" {
            return None;
        }
        let subject = w.module(def)?.subject.as_ref()?;
        match w.reference(of.file, subject.id)? {
            Ref::Def(subject) => Some(Test {
                def,
                subject: *subject,
            }),
            _ => None,
        }
    })
    .collect()
}

/// The runs of a test in the context `of` (`None`: the unnamed one), the last parameter changing fastest. An error if
/// there are more than [`MAX_CASES`].
pub fn cases(w: &World<'_>, test: &Test, of: Option<DefId>) -> Result<Vec<Case>, usize> {
    // First, as it says what a currency is worth.
    let subject = built_in(w, test.subject, of);
    let sweeps = sweeps(w, test.def);
    let count = sweeps
        .iter()
        .fold(1usize, |n, s| n.saturating_mul(s.values.len()));
    if count > MAX_CASES {
        return Err(count);
    }
    let mut out = Vec::with_capacity(count);
    for case in 0..count {
        let mut rest = case;
        let mut chosen: Vec<(Arc<str>, Value)> = Vec::new();
        let mut arguments = Vec::new();
        for sweep in sweeps.iter().rev() {
            let (value, text) = &sweep.values[rest % sweep.values.len()];
            rest /= sweep.values.len();
            chosen.push((Arc::clone(&sweep.name), value.clone()));
            if sweep.listed {
                arguments.push((Arc::clone(&sweep.name), text.clone()));
            }
        }
        arguments.reverse();
        out.push(run(w, test, subject.as_ref(), chosen, arguments));
    }
    Ok(out)
}

fn run(
    w: &World<'_>,
    test: &Test,
    subject: Option<&(Context, Args)>,
    values: Vec<(Arc<str>, Value)>,
    arguments: Vec<(Arc<str>, String)>,
) -> Case {
    let mut case = Case {
        arguments,
        design: None,
        assertions: Vec::new(),
        findings: Vec::new(),
        plan: None,
    };
    let Some((context, args)) = subject.cloned() else {
        return case;
    };
    let bench = Bench::new(test.def, values);
    let design = build_made(w, test.subject, args, context, &|args| {
        Arc::new(elaborate_bench(w, test.subject, args, &bench))
    });
    case.assertions = bench.assertions();
    let own = w.loc(w.program.def(test.def).file, w.program.stmt(test.def).span);
    let here = |loc: &Loc| (loc.file, loc.stmt) == (own.file, own.stmt);
    if let Some(design) = &design {
        let findings = design.findings.iter().filter(|(_, f)| here(&f.loc));
        case.findings = findings.map(|(_, f)| f.clone()).collect();
        let plan = w.program.std_def("test", Space::Value, "TestPlan");
        case.plan = design
            .facts()
            .find(|(_, f)| Some(f.value.def) == plan && here(&f.loc))
            .map(|(_, f)| {
                let whole = |name| match f.value.field(name).map(Value::plain) {
                    Some(Value::Int(i)) => *i,
                    _ => 0,
                };
                Plan {
                    alternates: f.value.field("alternates").map(Value::plain) == Some(&Value::Bool(true)),
                    samples: whole("samples"),
                    seed: whole("seed"),
                    loc: f.loc,
                }
            });
    }
    case.design = design;
    case
}

/// Whether `subject` is what the context `of` builds. Only of such a module does the project have chosen parts.
pub fn is_root(w: &World<'_>, subject: DefId, of: Option<DefId>) -> bool {
    context::evaluate(w, of)
        .1
        .is_some_and(|(root, _)| root == subject)
}

/// What the subject is built with: what the context `of` says where that is about the subject, else its defaults in the
/// unnamed context.
fn built_in(w: &World<'_>, subject: DefId, of: Option<DefId>) -> Option<(Context, Args)> {
    if let (context, Some((root, args))) = context::evaluate(w, of)
        && root == subject
    {
        return Some((context, args));
    }
    let sig = w.signatures.modules.get(&subject)?;
    let open = sig
        .params
        .iter()
        .all(|p| p.default.is_some() || matches!(p.ty, Ty::Quantity(_)));
    open.then(|| (context::evaluate(w, None).0, Args::default()))
}
