//! Pouring a zone again after an edit: only around what changed.
//!
//! What a zone is at a place follows from the copper near it, down to how the polygon engine rounds a crossing: it
//! splits edges only where they cross each other. So a window around the change is poured twice, with the copper of
//! before and with that of now, and what differs between the two is exchanged in the zone. Where the window ends the
//! two are wrong alike, and that is not exchanged.
//!
//! Anything that does not fit is poured as a whole: a change of the zone or its outline, one that reaches farther than
//! the window, and a neck near it, whose sides give way in an order that the whole zone decides.

use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::num::Point2;
use zap_model::fast::FastMap;

use super::{Element, Zone};
use crate::board::near::{Area, area_of, grown};
use crate::poly::{Edge, Shape};

#[cfg(test)]
mod tests;
/// More windows than this, or half of the copper in them, and the whole zone is no more work.
const MOST_WINDOWS: usize = 32;

/// A zone as it was poured last, before the pieces that reach nothing are taken away.
#[derive(Clone, Debug)]
pub(super) struct Last {
    pub elements: Vec<(u128, Arc<Element>)>,
    pub raw: Shape,
}

struct Window {
    /// Where the result may differ.
    inner: Area,
    /// The copper that is poured around.
    outer: Area,
}

fn around(a: Area, b: Area) -> Area {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

fn meets(a: Area, b: Area) -> bool {
    a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
}

fn holds(a: Area, p: Point2) -> bool {
    a.0 <= p.x.0 && p.x.0 <= a.2 && a.1 <= p.y.0 && p.y.0 <= a.3
}

/// The elements of one state of the zone. The windows are few, so each looks at all boxes.
struct Side<'a> {
    elements: &'a [(u128, Arc<Element>)],
}

impl Side<'_> {
    fn near(&self, area: Area) -> impl Iterator<Item = &Arc<Element>> {
        let all = self.elements.iter().map(|(_, e)| e);
        all.filter(move |e| meets(e.area, area))
    }

    /// `area` with every element that meets it.
    fn widened(&self, area: Area) -> Area {
        self.near(area).fold(area, |a, e| around(a, e.area))
    }

    fn within(&self, area: Area) -> Vec<Arc<Element>> {
        self.near(area).map(Arc::clone).collect()
    }

    /// The boxes of the elements the other side has fewer of.
    fn missing_in(&self, other: &Side<'_>) -> Vec<Area> {
        let mut there: FastMap<u128, usize> = FastMap::default();
        for (key, _) in other.elements {
            *there.entry(*key).or_default() += 1;
        }
        let mut out = Vec::new();
        for (key, element) in self.elements {
            match there.get_mut(key) {
                Some(n) if *n > 0 => *n -= 1,
                _ => out.push(element.area),
            }
        }
        out
    }
}

/// `zone` around `now`, where it was `last` before; `None` if it has to be poured as a whole. Also the number of windows.
pub(super) fn refill(zone: &Zone<'_>, last: &Last, now: &[(u128, Arc<Element>)]) -> Option<(Shape, usize)> {
    let before = Side {
        elements: &last.elements,
    };
    let after = Side { elements: now };
    let mut changed = before.missing_in(&after);
    changed.extend(after.missing_in(&before));
    let windows = windows(zone, &before, &after, changed)?;
    let (mut gone, mut come): (BTreeSet<Edge>, BTreeSet<Edge>) = Default::default();
    let mut poured = 0;
    for window in &windows {
        let (old, new) = (before.within(window.outer), after.within(window.outer));
        poured += old.len().max(new.len());
        if poured * 2 > now.len() {
            return None;
        }
        let (old, new) = (zone.raw(&old, true).ok()?, zone.raw(&new, true).ok()?);
        let (was, is) = (old.shape.edges(), new.shape.edges());
        let differ: Vec<Edge> = was.symmetric_difference(&is).copied().collect();
        let ends = || differ.iter().flat_map(|(a, b)| [a, b]);
        if !ends().all(|p| holds(window.inner, *p)) {
            return None;
        }
        let near = grown(area_of(ends()), zone.reach());
        if old.necks.iter().chain(&new.necks).any(|neck| meets(*neck, near)) {
            return None;
        }
        gone.extend(was.difference(&is));
        come.extend(is.difference(&was));
    }
    Some((last.raw.patched(&gone, &come)?, windows.len()))
}

/// Windows around the boxes of what changed that do not meet each other.
fn windows(zone: &Zone<'_>, before: &Side<'_>, after: &Side<'_>, changed: Vec<Area>) -> Option<Vec<Window>> {
    let reach = zone.reach();
    // An edge at the change may end at copper beside it, and that copper's edge at the copper beside that.
    let widened = |area: Area| grown(around(before.widened(area), after.widened(area)), reach);
    let window = |area: Area| {
        let inner = widened(area);
        Window {
            inner,
            outer: widened(inner),
        }
    };
    let mut areas: Vec<Area> = Vec::new();
    for area in changed {
        let mut area = grown(area, reach);
        // Changes beside each other are one.
        while let Some(i) = areas.iter().position(|a| meets(*a, area)) {
            area = around(area, areas.swap_remove(i));
        }
        areas.push(area);
        if areas.len() > 4 * MOST_WINDOWS {
            return None;
        }
    }
    let mut out: Vec<(Area, Window)> = Vec::new();
    for mut area in areas {
        let mut made = window(area);
        while let Some(i) = out.iter().position(|(_, w)| meets(w.outer, made.outer)) {
            area = around(area, out.swap_remove(i).0);
            made = window(area);
        }
        out.push((area, made));
    }
    (out.len() <= MOST_WINDOWS).then(|| out.into_iter().map(|(_, w)| w).collect())
}
