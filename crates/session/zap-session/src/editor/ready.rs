//! The verdict about a context as data ([`zap_protocol::Query::Ready`]).

use zap_base::diag::{Diagnostic, Report};
use zap_build::Build;
use zap_build::ready::{Cause, FAB_NO_PART, Ready, Reason};
use zap_lang::project::Sources;
use zap_protocol::CommandId;
use zap_protocol::ready::{ReadyCause, ReadyFix, ReadyReason, ReadyReport};

/// `ready` of `build` for people and programs; `sources` has the files its findings point into. While the rules are
/// `checking`, nothing is ready.
pub(crate) fn report(build: &Build, ready: &Ready, mut sources: Sources, checking: bool) -> ReadyReport {
    let all = ready.blocks.iter().chain(&ready.looks);
    // The verdict has findings of its own.
    let found: Vec<Diagnostic> = all.map(|r| r.finding.clone()).collect();
    sources.add(build.world(), &found);
    let context = ready.context.clone().unwrap_or_default();
    let reasons = |of: &[Reason]| of.iter().map(|r| reason(build, r, &sources, &context)).collect();
    ReadyReport {
        ready: ready.is_ready() && !checking,
        checking,
        blocks: reasons(&ready.blocks),
        looks: reasons(&ready.looks),
        context: context.clone(),
    }
}

fn reason(build: &Build, reason: &Reason, sources: &Sources, context: &str) -> ReadyReason {
    let finding = Report::new(&reason.finding, sources);
    let place = || {
        let at = finding.location.as_ref()?;
        Some(match at.start {
            Some(start) => format!("{}:{start}", at.file),
            None => at.file.clone(),
        })
    };
    let what = finding.path.clone().filter(|p| !p.is_empty()).or_else(place);
    ReadyReason {
        cause: cause(reason.cause),
        what: what.unwrap_or_else(|| context.to_owned()),
        why: reason.cause.why().to_owned(),
        todo: reason.todo(),
        fixes: fixes(build, reason, &finding),
        finding,
    }
}

/// What an editor can run about `reason`.
fn fixes(build: &Build, reason: &Reason, finding: &Report) -> Vec<ReadyFix> {
    let path = finding.path.as_deref();
    let mut out = Vec::new();
    if let Some(path) = path.filter(|_| reason.finding.code == FAB_NO_PART) {
        // What stands together with another package is for the form that sets both.
        let ways = build.ways_out(path).into_iter().filter(|way| way.also.is_none());
        for way in ways.filter(|way| ["value", "package"].contains(&way.what.as_str())) {
            for value in &way.instead {
                let mut fix = ReadyFix::new(CommandId::EditParts, &[("param", &way.what), ("value", value)]);
                fix.args.insert("paths".to_owned(), vec![path.to_owned()].into());
                out.push(fix);
            }
        }
    }
    out.extend(ReadyFix::of(finding.code.as_str(), path));
    if out.is_empty() && reason.cause == Cause::Open {
        out.push(ReadyFix::new(CommandId::RouteNetAuto, &[]));
    }
    out
}
fn cause(cause: Cause) -> ReadyCause {
    match cause {
        Cause::Error => ReadyCause::Error,
        Cause::Code => ReadyCause::Code,
        Cause::Target => ReadyCause::Target,
        Cause::Open => ReadyCause::Open,
        Cause::Unrouted => ReadyCause::Unrouted,
        Cause::Pins => ReadyCause::Pins,
        Cause::NoPart => ReadyCause::NoPart,
        Cause::Number => ReadyCause::Number,
        Cause::Ratings => ReadyCause::Ratings,
        Cause::Unknown => ReadyCause::Unknown,
        Cause::Limits => ReadyCause::Limits,
        Cause::Waiver => ReadyCause::Waiver,
        Cause::Look => ReadyCause::Look,
    }
}
