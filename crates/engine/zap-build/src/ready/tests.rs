use zap_base::diag::{Code, Diagnostic, Severity, Span};

use super::{Cause, Reason, cause};

fn found(severity: Severity, code: &'static str) -> Option<Cause> {
    cause(&Diagnostic::new(severity, Code(code), Span::DETACHED, "x"))
}

#[test]
fn a_finding_blocks_by_what_it_says_and_not_by_its_severity() {
    use Severity::{Error, Hint, Info, Warning};
    for (severity, code, expected) in [
        (Error, "drc.clearance", Some(Cause::Error)),
        (Warning, "drc.unrouted", Some(Cause::Open)),
        (Info, "pin.missing", Some(Cause::Unrouted)),
        (Warning, "pin.stale", Some(Cause::Pins)),
        (Warning, "lock.stale", Some(Cause::Pins)),
        (Warning, "lock.unrated", Some(Cause::Ratings)),
        (Info, "fab.unverified", Some(Cause::Limits)),
        (Warning, "limits.unknown", Some(Cause::Unknown)),
        (Error, "limits.unknown", Some(Cause::Unknown)),
        (Error, "fab.not_assembled", Some(Cause::Number)),
        (Error, "fab.no_part", Some(Cause::NoPart)),
        (Info, "fab.no_part", Some(Cause::Look)),
        (Warning, "wasm.personal", Some(Cause::Code)),
        (Error, "wasm.untrusted", Some(Cause::Code)),
        (Warning, "waive.expired", Some(Cause::Waiver)),
        (Warning, "erc.obligation", Some(Cause::Look)),
        (Warning, "drc.silk_over_pad", Some(Cause::Look)),
        (Info, "fab.no_stage", Some(Cause::Look)),
        (Info, "fab.rotation", Some(Cause::Look)),
        (Warning, "lint.unused_let", None),
        (Hint, "drc.clearance", None),
    ] {
        assert_eq!(found(severity, code), expected, "{severity:?} {code}");
    }
}

#[test]
fn what_to_do_is_the_hint_of_the_finding_or_what_helps_against_its_cause() {
    let plain = Diagnostic::error(Code("drc.clearance"), Span::DETACHED, "x");
    let reason = |finding: Diagnostic| Reason {
        cause: Cause::Error,
        finding,
    };
    assert_eq!(
        reason(plain.clone()).todo(),
        "change the design at the place it names"
    );
    let other = plain
        .clone()
        .with_hint("also here: y")
        .with_hint("also involves `r1`");
    assert_eq!(reason(other).todo(), "change the design at the place it names");
    assert_eq!(reason(plain.with_hint("move it")).todo(), "move it");
}
