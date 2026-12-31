//! Checks of stackups and vias against the lamination and a fab's limits.

use crate::layers::Side;
use crate::poly::{PolyError, Shape, clearance_violation};
use zap_base::diag::{Code, Diagnostic, Span as SourceSpan, Value};
use zap_base::num::{Nm, Point2};

use super::fab::within_aspect;
use super::{
    Backdrill, Fill, LayerStack, LegalSpan, Named, SheetKind, Source, Span, StackFab, StackKind, TOLERANCE,
    ViaKind, ViaStyle, codes,
};

/// A via at its place. The name becomes the path of the findings.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PlacedVia {
    pub name: String,
    pub net: Option<String>,
    pub at: Point2,
    pub style: ViaStyle,
}

pub(super) fn error(code: Code, name: &str, message: String) -> Diagnostic {
    Diagnostic::error(code, SourceSpan::DETACHED, message).with_path(name)
}

pub(super) fn warning(code: Code, name: &str, message: String) -> Diagnostic {
    Diagnostic::warning(code, SourceSpan::DETACHED, message).with_path(name)
}

/// Adds whose limit it is and where it was read.
pub(super) fn limited(finding: Diagnostic, fab: &StackFab, source: Option<Source>) -> Diagnostic {
    let hint = match source {
        Some(s) => format!("limit of {}: {} (read {})", fab.name, s.url, s.read),
        None => format!("limit of {}, unverified", fab.name),
    };
    finding
        .with_hint(hint)
        .with_arg("fab", Value::text(fab.name.as_ref()))
        .with_arg("verified", Value::Bool(source.is_some()))
}

/// `0.15mm`.
pub(super) fn mm(n: Nm) -> String {
    let sign = if n.0 < 0 { "-" } else { "" };
    let abs = n.0.unsigned_abs();
    let digits = format!("{}.{:06}", abs / 1_000_000, abs % 1_000_000);
    format!("{sign}{}mm", digits.trim_end_matches('0').trim_end_matches('.'))
}

/// `16`, `7.5` from tenths.
pub(super) fn ratio(tenths: u32) -> String {
    if tenths.is_multiple_of(10) {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// `1 copper layer`, `4 copper layers`.
pub(super) fn describe(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// Findings about a stackup: a lamination that does not work, and what `fab` does not make.
pub fn check_stack(stack: &LayerStack, fab: Option<&StackFab>) -> Vec<Diagnostic> {
    let name = stack.name();
    let mut out: Vec<Diagnostic> = stack
        .lamination_faults()
        .into_iter()
        .map(|fault| error(codes::LAMINATION, name, format!("stackup `{name}`: {fault}")))
        .collect();
    let Some(fab) = fab else {
        return out;
    };
    let mut fault = |text: String, source: Option<Source>| {
        let finding = error(codes::FAB_STACKUP, name, format!("stackup `{name}`: {text}"));
        out.push(limited(finding, fab, source));
    };
    if !fab.makes(stack.kind) {
        let (what, source) = match stack.kind {
            StackKind::Rigid => ("rigid", fab.rigid.source),
            StackKind::Flex => ("flexible", fab.layers.source),
        };
        fault(format!("the process makes no {what} boards"), source);
        return out;
    }
    let copper = stack.copper_count();
    let layers = match (&fab.flex, stack.kind) {
        // The flexible part of a rigid-flex board has fewer layers than the board.
        (Some(f), StackKind::Flex) => (
            if f.rigid_flex.value { 1 } else { fab.layers.value.0 },
            f.layers.value,
        ),
        _ => fab.layers.value,
    };
    if copper < layers.0 || copper > layers.1 {
        fault(
            format!(
                "{}, the process makes {} to {}",
                describe(copper, "copper layer"),
                layers.0,
                layers.1
            ),
            fab.layers.source,
        );
    }
    let thickness = match stack.kind {
        StackKind::Flex => stack.body_thickness(),
        StackKind::Rigid => stack.depth(Span::new(0, copper.saturating_sub(1))),
    };
    if !fab.thickness.value.contains(thickness) {
        fault(
            format!(
                "{} thick, the process makes {} to {}",
                mm(thickness),
                mm(fab.thickness.value.min),
                mm(fab.thickness.value.max)
            ),
            fab.thickness.source,
        );
    }
    let build_ups = build_ups(stack);
    if build_ups > fab.build_ups.value {
        fault(
            format!(
                "{} per side, the process does {}",
                describe(build_ups, "build-up step"),
                fab.build_ups.value
            ),
            fab.build_ups.source,
        );
    }
    out
}

/// Presses that add to a piece an earlier press made, or the build-up sheets on one side if there are more:
/// around a single core the first press is a build-up step too.
fn build_ups(stack: &LayerStack) -> usize {
    let gaps: Vec<bool> = (0..stack.copper_count().saturating_sub(1))
        .map(|g| stack.gap(g).iter().any(|s| s.kind == SheetKind::BuildUp))
        .collect();
    let above = gaps.iter().take_while(|b| **b).count();
    let below = gaps.iter().rev().take_while(|b| **b).count();
    let presses = stack.lamination.presses.len().saturating_sub(1);
    presses.max(above).max(below)
}
/// Findings about one via on a board of one stackup: that its kind fits its span, that the lamination and
/// `fab` make it, and that its drill, ring, depth, fill and backdrills are within the limits.
pub fn check_via(stack: &LayerStack, fab: Option<&StackFab>, via: &PlacedVia) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let copper = stack.copper_count();
    let (name, style) = (via.name.as_str(), &via.style);
    let span = style.span;
    if span.top >= span.bottom || span.bottom >= copper {
        out.push(error(
            codes::VIA_SPAN,
            name,
            format!(
                "a via from copper {} to copper {} on a stackup with {}",
                span.top + 1,
                span.bottom + 1,
                describe(copper, "copper layer")
            ),
        ));
        return out;
    }
    let kind = match style.kind {
        ViaKind::Micro => ViaKind::Micro,
        _ => span.via_kind(copper),
    };
    if kind != style.kind {
        out.push(error(
            codes::VIA_KIND,
            name,
            format!(
                "a via {} is {}, not {}",
                stack.span_name(span),
                kind.name(),
                style.kind.name()
            ),
        ));
    }
    if let Some(finding) = check_span(stack, fab, name, kind, span) {
        out.push(finding);
        return out;
    }
    if style.drill.0 <= 0 || style.diameter <= style.drill {
        out.push(error(
            codes::VIA_RING,
            name,
            format!(
                "a pad of {} around a hole of {} leaves no ring",
                mm(style.diameter),
                mm(style.drill)
            ),
        ));
        return out;
    }
    if let Some(fab) = fab {
        check_hole(stack, fab, name, kind, style, &mut out);
    }
    check_in_pad(stack, fab, name, kind, style, &mut out);
    for (i, b) in style.backdrill.iter().enumerate() {
        if style.backdrill[..i].iter().any(|o| o.from == b.from) {
            out.push(error(
                codes::VIA_BACKDRILL,
                name,
                format!("two backdrills from the {}", b.from.name()),
            ));
            continue;
        }
        check_backdrill(stack, fab, name, kind, style, b, &mut out);
    }
    if !style.backdrill.is_empty() && kind == ViaKind::Through && style.connected().is_none() {
        out.push(error(
            codes::VIA_BACKDRILL,
            name,
            "the backdrills leave no two layers joined".to_owned(),
        ));
    }
    out
}

fn check_span(
    stack: &LayerStack,
    fab: Option<&StackFab>,
    name: &str,
    kind: ViaKind,
    span: Span,
) -> Option<Diagnostic> {
    let is = |l: &LegalSpan| l.span == span && l.kind == kind;
    let legal = stack.legal_spans();
    let offered = fab.map(|f| f.offered_spans(stack));
    if offered.as_ref().unwrap_or(&legal).iter().any(is) {
        return None;
    }
    let what = format!("a {} via {}", kind.name(), stack.span_name(span));
    let pressed = legal.iter().any(is);
    let mut finding = match fab {
        Some(fab) if pressed => {
            let (reason, source) = refusal(stack, fab, kind, span);
            limited(
                error(codes::VIA_SPAN, name, format!("{what}: {reason}")),
                fab,
                source,
            )
        }
        _ => {
            let reason = if kind == ViaKind::Micro && span.bottom - span.top > 1 {
                "a microvia goes through one dielectric; join more layers with one per dielectric"
            } else if kind == ViaKind::Micro {
                "no press leaves this dielectric on the outside, or it is too thick for a laser"
            } else {
                "no step of the lamination has exactly these layers on its outside"
            };
            error(codes::VIA_SPAN, name, format!("{what} cannot be made: {reason}"))
        }
    };
    let all = [ViaKind::Micro, ViaKind::Blind, ViaKind::Buried, ViaKind::Through];
    let instead =
        super::lamination::smallest(offered.as_ref().unwrap_or(&legal), span.top, span.bottom, &all);
    if let Some(l) = instead {
        finding = finding.with_hint(format!(
            "the smallest via that joins them is {} {}",
            l.kind.name(),
            stack.span_name(l.span)
        ));
    }
    Some(finding)
}

/// Why a fab does not make a via that the lamination allows.
fn refusal(stack: &LayerStack, fab: &StackFab, kind: ViaKind, span: Span) -> (String, Option<Source>) {
    if kind == ViaKind::Micro {
        let Some(m) = &fab.micro else {
            return ("the fab makes no microvias".to_owned(), fab.layers.source);
        };
        let depth = stack.dielectric(span);
        if !m.depth.value.contains(depth) {
            let text = format!(
                "the dielectric is {}, the laser drills {} to {}",
                mm(depth),
                mm(m.depth.value.min),
                mm(m.depth.value.max)
            );
            return (text, m.depth.source);
        }
        return (
            too_deep(depth, m.drill.value.max, m.aspect.value),
            m.aspect.source,
        );
    }
    match fab.mechanical(stack, kind, span) {
        None => (
            format!("the fab makes no {} vias", kind.name()),
            fab.layers.source,
        ),
        Some(d) => (
            too_deep(stack.depth(span), d.drill.value.max, d.aspect.value),
            d.aspect.source,
        ),
    }
}

fn too_deep(depth: Nm, drill: Nm, aspect: u32) -> String {
    format!(
        "{} deep, more than {} times the drill of {}",
        mm(depth),
        ratio(aspect),
        mm(drill)
    )
}

fn check_hole(
    stack: &LayerStack,
    fab: &StackFab,
    name: &str,
    kind: ViaKind,
    style: &ViaStyle,
    out: &mut Vec<Diagnostic>,
) {
    let (drill, ring, aspect, depth) = match (kind, &fab.micro) {
        (ViaKind::Micro, Some(m)) => (m.drill, m.ring, m.aspect, stack.dielectric(style.span)),
        _ => match fab.mechanical(stack, kind, style.span) {
            Some(d) => (d.drill, d.ring, d.aspect, stack.depth(style.span)),
            None => return,
        },
    };
    let kind = kind.name();
    if !drill.value.contains(style.drill) {
        let text = if style.drill < drill.value.min {
            format!(
                "a {kind} via drill of {} is below {}",
                mm(style.drill),
                mm(drill.value.min)
            )
        } else {
            format!(
                "a {kind} via drill of {} is above {}",
                mm(style.drill),
                mm(drill.value.max)
            )
        };
        out.push(limited(error(codes::VIA_DRILL, name, text), fab, drill.source));
    }
    if style.ring() < ring.value {
        let text = format!(
            "the ring of a {kind} via is {}, below {}",
            mm(style.ring()),
            mm(ring.value)
        );
        out.push(limited(error(codes::VIA_RING, name, text), fab, ring.source));
    }
    if !within_aspect(depth, style.drill, aspect.value) {
        let text = format!("a {kind} via is {}", too_deep(depth, style.drill, aspect.value));
        out.push(limited(error(codes::VIA_ASPECT, name, text), fab, aspect.source));
    }
}

fn check_in_pad(
    stack: &LayerStack,
    fab: Option<&StackFab>,
    name: &str,
    kind: ViaKind,
    style: &ViaStyle,
    out: &mut Vec<Diagnostic>,
) {
    let outside = style.span.top == 0 || style.span.bottom + 1 == stack.copper_count();
    // Below a pad, a buried via is out of the solder's reach.
    if !style.in_pad || !outside {
        return;
    }
    if style.fill != Fill::Capped {
        out.push(error(
            codes::VIA_IN_PAD,
            name,
            "a via in a pad has to be filled and capped, or it draws the solder in".to_owned(),
        ));
        return;
    }
    // Microvias are filled with copper when they are plated.
    let Some(fab) = fab.filter(|_| kind != ViaKind::Micro) else {
        return;
    };
    match fab.in_pad {
        None => out.push(limited(
            error(
                codes::VIA_IN_PAD,
                name,
                format!("the fab does not fill and cap {} vias", kind.name()),
            ),
            fab,
            fab.layers.source,
        )),
        Some(w) if !w.value.contains(style.drill) => {
            let text = format!(
                "the fab fills and caps drills of {} to {}, not {}",
                mm(w.value.min),
                mm(w.value.max),
                mm(style.drill)
            );
            out.push(limited(error(codes::VIA_IN_PAD, name, text), fab, w.source));
        }
        Some(_) => {}
    }
}

fn check_backdrill(
    stack: &LayerStack,
    fab: Option<&StackFab>,
    name: &str,
    kind: ViaKind,
    style: &ViaStyle,
    b: &Backdrill,
    out: &mut Vec<Diagnostic>,
) {
    let last = stack.copper_count().saturating_sub(1);
    if kind != ViaKind::Through {
        out.push(error(
            codes::VIA_BACKDRILL,
            name,
            format!("only a through via is backdrilled, this one is {}", kind.name()),
        ));
        return;
    }
    let gap = match b.from {
        Side::Top if b.to > 0 && b.to <= last => Span::new(b.to - 1, b.to),
        Side::Bottom if b.to < last => Span::new(b.to, b.to + 1),
        _ => {
            out.push(error(
                codes::VIA_BACKDRILL,
                name,
                format!(
                    "a backdrill from the {} down to copper {} removes nothing",
                    b.from.name(),
                    b.to + 1
                ),
            ));
            return;
        }
    };
    let Some(fab) = fab else {
        return;
    };
    let Some(limits) = &fab.backdrill else {
        out.push(limited(
            error(
                codes::VIA_BACKDRILL,
                name,
                "the fab does not backdrill".to_owned(),
            ),
            fab,
            fab.layers.source,
        ));
        return;
    };
    let mut fault = |text: String, source: Option<Source>| {
        out.push(limited(error(codes::VIA_BACKDRILL, name, text), fab, source));
    };
    let board = stack.depth(Span::new(0, last));
    if board < limits.board.value {
        fault(
            format!(
                "the board is {} thick, the fab backdrills from {}",
                mm(board),
                mm(limits.board.value)
            ),
            limits.board.source,
        );
    }
    if !limits.drill.value.contains(style.drill) {
        fault(
            format!(
                "the fab backdrills vias of at least {}, not {}",
                mm(limits.drill.value.min),
                mm(style.drill)
            ),
            limits.drill.source,
        );
    }
    let dielectric = stack.dielectric(gap);
    if dielectric < limits.target.value {
        fault(
            format!(
                "the drill stops in {}, which is {} thick and has to be {}",
                stack.span_name(gap),
                mm(dielectric),
                mm(limits.target.value)
            ),
            limits.target.source,
        );
        return;
    }
    let worst = limits.worst_stub(dielectric);
    if worst > b.stub {
        fault(
            format!(
                "up to {} of the barrel can stay beyond {}, more than {}",
                mm(worst),
                stack.copper_name(b.to),
                mm(b.stub)
            ),
            limits.tolerance.source.and(limits.remainder.source),
        );
    }
}

/// [`check_via`] for each via, and what they do to each other: holes that meet, stacks and staggers.
pub fn check_vias(stack: &LayerStack, fab: Option<&StackFab>, vias: &[PlacedVia]) -> Vec<Diagnostic> {
    let mut out: Vec<Diagnostic> = vias.iter().flat_map(|v| check_via(stack, fab, v)).collect();
    // A sweep from left to right: only vias whose holes can be within the largest gap are compared.
    let mut order: Vec<&PlacedVia> = vias.iter().filter(|v| v.style.drill.0 > 0).collect();
    order.sort_by(|a, b| (a.at, &a.name).cmp(&(b.at, &b.name)));
    let widest = order.iter().map(|v| v.style.drill.0).max().unwrap_or(0);
    let gap = fab.map_or(0, |f| {
        let micro = f.micro.map_or(0, |m| m.stagger_gap.value.0);
        f.hole_gap.value.0.max(f.hole_gap_same_net.value.0).max(micro)
    });
    let reach = i128::from(widest) + i128::from(gap);
    for (i, a) in order.iter().enumerate() {
        for b in &order[i + 1..] {
            if i128::from(b.at.x.0) - i128::from(a.at.x.0) > reach {
                break;
            }
            out.extend(check_pair(stack, fab, a, b));
        }
    }
    if let Some((fab, limit)) = fab
        .and_then(|f| Some((f, f.micro?.one_side)))
        .filter(|(_, l)| l.value)
    {
        let copper = stack.copper_count();
        let side = |v: &PlacedVia| {
            if v.style.span.top + v.style.span.bottom < copper {
                Side::Top
            } else {
                Side::Bottom
            }
        };
        let mut micro = vias.iter().filter(|v| v.style.kind == ViaKind::Micro);
        if let Some(first) = micro.next() {
            for v in micro.filter(|v| side(v) != side(first)) {
                let text = format!(
                    "a microvia from the {}, but `{}` is from the {}; the fab makes them on one side of a board",
                    side(v).name(),
                    first.name,
                    side(first).name()
                );
                out.push(limited(error(codes::VIA_SPAN, &v.name, text), fab, limit.source));
            }
        }
    }
    out
}

/// Whether the holes of two vias are at least `gap` apart, exactly.
fn apart(a: &PlacedVia, b: &PlacedVia, gap: Nm) -> bool {
    let (dx, dy) = (
        i128::from(a.at.x.0) - i128::from(b.at.x.0),
        i128::from(a.at.y.0) - i128::from(b.at.y.0),
    );
    // Doubled, so that odd drills stay whole.
    let need = 2 * i128::from(gap.0) + i128::from(a.style.drill.0) + i128::from(b.style.drill.0);
    need <= 0 || 4 * (dx * dx + dy * dy) >= need * need
}

fn check_pair(stack: &LayerStack, fab: Option<&StackFab>, a: &PlacedVia, b: &PlacedVia) -> Vec<Diagnostic> {
    let (s, t) = (a.style.span, b.style.span);
    let meets = s.bottom == t.top || t.bottom == s.top;
    if !s.crosses(t) && !meets {
        return Vec::new();
    }
    let same_net = a.net.is_some() && a.net == b.net;
    if meets && !apart(a, b, Nm::ZERO) {
        return check_stacked(stack, fab, a, b, same_net);
    }
    let micro = a.style.kind == ViaKind::Micro && b.style.kind == ViaKind::Micro;
    let limit = fab.map(|f| match &f.micro {
        Some(m) if meets && micro && same_net => m.stagger_gap,
        _ if same_net => f.hole_gap_same_net,
        _ => f.hole_gap,
    });
    let gap = limit.map_or(Nm::ZERO, |l| l.value);
    if apart(a, b, gap) {
        return Vec::new();
    }
    let overlap = !apart(a, b, Nm::ZERO);
    let text = if overlap {
        format!("the hole runs into that of `{}`", a.name)
    } else {
        format!("the hole is closer than {} to that of `{}`", mm(gap), a.name)
    };
    let finding = error(codes::VIA_SPACING, &b.name, text);
    vec![match (fab, limit) {
        (Some(fab), Some(limit)) if !overlap => limited(finding, fab, limit.source),
        _ => finding,
    }]
}

/// Two vias on top of each other that meet on a layer.
fn check_stacked(
    stack: &LayerStack,
    fab: Option<&StackFab>,
    a: &PlacedVia,
    b: &PlacedVia,
    same_net: bool,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if !same_net {
        out.push(error(
            codes::VIA_STACKING,
            &b.name,
            format!("stands on `{}`, which is on another net", a.name),
        ));
        return out;
    }
    let legal = fab.map_or_else(|| stack.legal_spans(), |f| f.offered_spans(stack));
    let step = |v: &PlacedVia| {
        legal
            .iter()
            .find(|l| l.span == v.style.span && l.kind == v.style.kind)
            .map(|l| l.step)
    };
    // A span nobody can make is reported on its own.
    let (Some(first), Some(second)) = (step(a), step(b)) else {
        return out;
    };
    let (below, above) = if first <= second { (a, b) } else { (b, a) };
    if first == second {
        out.push(error(
            codes::VIA_STACKING,
            &above.name,
            format!(
                "stands on `{}`, but both are drilled in the same step; stagger them",
                below.name
            ),
        ));
        return out;
    }
    if let Some((fab, limit)) = fab
        .and_then(|f| Some((f, f.micro?.stacked)))
        .filter(|(_, l)| !l.value)
    {
        out.push(limited(
            error(
                codes::VIA_STACKING,
                &above.name,
                format!(
                    "stands on `{}`; the fab makes staggered microvias only",
                    below.name
                ),
            ),
            fab,
            limit.source,
        ));
    }
    if below.style.fill != Fill::Capped {
        out.push(error(
            codes::VIA_STACKING,
            &above.name,
            format!("stands on `{}`, which is not filled and capped", below.name),
        ));
    }
    out
}

/// Findings about the openings of the coverlay on one side: the webs between them, and copper of the layer
/// below (`covered`, without the pads the openings are for) that they come too close to.
pub fn check_coverlay(
    fab: &StackFab,
    openings: &[Named],
    covered: &[Named],
) -> Result<Vec<Diagnostic>, PolyError> {
    let mut out = Vec::new();
    let Some(limits) = fab.flex.as_ref().and_then(|f| f.coverlay) else {
        return Ok(out);
    };
    let close = |a: &Shape, b: &Shape, gap: Nm| {
        Ok::<_, PolyError>(!clearance_violation(a, b, gap, TOLERANCE)?.is_empty())
    };
    for (i, a) in openings.iter().enumerate() {
        for b in &openings[..i] {
            // Openings that overlap are one opening.
            if !a.shape.overlaps(&b.shape) && close(&a.shape, &b.shape, limits.bridge.value)? {
                let text = format!(
                    "the coverlay between this opening and `{}` is narrower than {}",
                    b.name,
                    mm(limits.bridge.value)
                );
                out.push(limited(
                    error(codes::FAB_COVERLAY, &a.name, text),
                    fab,
                    limits.bridge.source,
                ));
            }
        }
        for c in covered {
            if close(&a.shape, &c.shape, limits.clearance.value)? {
                let text = format!(
                    "the coverlay opening is closer than {} to `{}`",
                    mm(limits.clearance.value),
                    c.name
                );
                out.push(limited(
                    error(codes::FAB_COVERLAY, &a.name, text),
                    fab,
                    limits.clearance.source,
                ));
            }
        }
    }
    Ok(out)
}
