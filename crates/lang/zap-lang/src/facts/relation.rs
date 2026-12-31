//! Relations between placeables, and what parts are for (spec sections 9.4 and 12.3).

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::Nm;
use zap_model::field::{Prefer, Shape};
use zap_model::{BundleSpec, Path, Purpose};

use super::super::codes as language;
use super::super::query::facts::{Fact, Identity, Site};
use super::super::query::fragment::Finding;
use super::super::query::path::Key;
use super::super::query::quantity::Quantity;
use super::super::query::value::{Struct, Value, Wish};
use super::read::Read;
use super::shape::given;
use super::{Lowered, layout, placed, track, tracked};

/// The gap between the tracks of a bundle that states none.
const BUNDLE_SPACING: Nm = Nm(200_000);

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    let purposes = purposes(read, out);
    // What is stated comes before what a purpose implies.
    let (stated, implied): (Vec<_>, Vec<_>) = read
        .facts("relations", "Relation")
        .partition(|(_, f)| f.by.is_none());
    let excluded = contradictions(read, out, &stated);
    for (at, fact) in stated.into_iter().chain(implied) {
        // One that contradicts another has its finding; the placer keeps the other one.
        if &*fact.facet == "schematic" || excluded.iter().any(|e| std::ptr::eq(*e, fact)) {
            continue;
        }
        let purpose = fact
            .by
            .as_ref()
            .and_then(|by| purposes.get(&(at, (**by).clone())).copied());
        relation(read, out, at, fact, purpose);
    }
    for (at, fact) in read.facts("relations", "Relation") {
        skew(read, out, at, fact);
    }
    tracked::straighten(out);
    for (bundle, spacing) in pair_gaps(out) {
        if let Some(bundle) = out.layout.bundles.get_mut(bundle) {
            bundle.spacing = spacing;
        }
    }
}

/// Relations of tracks that act on what is stated elsewhere, or that the rules over the finished board judge; `false`
/// where nothing does.
fn of_tracks(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, kind: &str) -> bool {
    let subjects = fact.value.field("subjects").and_then(Value::elements);
    let subjects: Vec<Value> = subjects.unwrap_or_default().into_iter().map(|(_, v)| v).collect();
    let tracks: Vec<Path> = subjects.iter().filter_map(|t| track_of(read, at, t)).collect();
    match kind {
        "profile" => {
            let profile = option(&fact.value, "profile");
            let pair = tracks.len() == 2;
            let profile = profile.and_then(|p| layout::impedance(read, at, &p, pair));
            if profile.is_some() {
                for track in &mut out.layout.tracks {
                    if tracks.contains(&track.path) {
                        Arc::make_mut(track).profile.clone_from(&profile);
                    }
                }
            }
            profile.is_some() && !tracks.is_empty()
        }
        "skew" => true,
        kind => super::signal::is_judged(read, out, at, &subjects, kind),
    }
}

/// Lets the router match a pair as closely as the design asks.
fn skew(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact) {
    if fact.value.field("kind").and_then(|k| read.variant(k)) != Some("skew") {
        return;
    }
    let subjects = fact.value.field("subjects").and_then(Value::elements);
    let tracks = subjects.unwrap_or_default().into_iter();
    let tracks: Vec<Path> = tracks.filter_map(|(_, t)| track_of(read, at, &t)).collect();
    let most = hard(read, at, &fact.value).and_then(|b| b.hull().upper());
    let most = most.and_then(|m| Nm::round_metres(&m)).map(|(nm, _)| nm);
    for bundle in &mut out.layout.bundles {
        if bundle.members.len() == 2 && bundle.members.iter().all(|m| tracks.contains(m)) {
            bundle.skew = most;
        }
    }
}
/// The gap that an impedance profile gives a pair of tracks, by the place of the bundle.
fn pair_gaps(out: &Lowered) -> Vec<(usize, Nm)> {
    let gap = |bundle: &BundleSpec| {
        let mut tracks = bundle
            .members
            .iter()
            .map(|m| out.layout.tracks.iter().find(|t| t.path == *m));
        let first = tracks.next()??.profile.as_ref()?;
        let one = tracks.all(|t| t.is_some_and(|t| t.profile.as_ref() == Some(first)));
        first.gap.filter(|_| one)
    };
    let bundles = out.layout.bundles.iter().enumerate();
    bundles.filter_map(|(i, b)| Some((i, gap(b)?))).collect()
}
/// An option of a relation.
pub(super) fn option(relation: &Struct, name: &str) -> Option<Value> {
    let options = relation.field("options").and_then(Value::elements)?;
    let mut found = options
        .into_iter()
        .filter(|(k, _)| matches!(k, Key::Name(n) if **n == *name));
    given(found.next().map(|(_, v)| v).as_ref()).cloned()
}

/// The purposes by the instance that states them and their name.
fn purposes(read: &Read<'_, '_>, out: &mut Lowered) -> BTreeMap<(usize, Identity), usize> {
    let mut known = BTreeMap::new();
    for (at, fact) in read.facts("design", "Purpose") {
        let part = fact.value.field("part").and_then(|p| read.instance(at, p));
        let (Some(part), Some(Value::Meaning(meaning, args))) =
            (part, fact.value.field("meaning").map(Value::plain))
        else {
            continue;
        };
        known.insert((at, fact.identity.clone()), out.purposes.len());
        let args = args
            .iter()
            .filter_map(|(_, v)| read.points(at, v).first().copied());
        out.purposes.push(Purpose {
            part: read.path_of(part),
            meaning: read.w.name(meaning.def).to_owned(),
            args: args.map(|(i, p)| read.point_path(i, p)).collect(),
            span: fact.loc.span(read.w.program),
            scope: read.path_of(at),
        });
    }
    known
}

// ---- hard bounds --------------------------------------------------------------------------------------------------------------

/// The values the hard part admits.
pub(super) fn hard(read: &Read<'_, '_>, at: usize, relation: &Struct) -> Option<Quantity> {
    let Some(Value::Struct(bound)) = relation.field("hard").map(Value::plain) else {
        return None;
    };
    let side = |name| read.quantity(at, given(bound.field(name))?);
    let sides = [
        side("eq"),
        side("min").map(|q| q.at_least()),
        side("max").map(|q| q.at_most()),
    ];
    sides.into_iter().flatten().reduce(|a, b| a.intersect(&b))
}

/// Reports two relations of one kind between the same objects whose bounds exclude each other, and gives the later ones.
fn contradictions<'f>(read: &Read<'_, '_>, out: &mut Lowered, stated: &[(usize, &'f Fact)]) -> Vec<&'f Fact> {
    let mut excluded = Vec::new();
    type Bounded<'f> = (usize, &'f Fact, Quantity);
    let mut by_pair: BTreeMap<(String, Vec<Path>), Vec<Bounded<'_>>> = BTreeMap::new();
    for (at, fact) in stated {
        let subjects = fact
            .value
            .field("subjects")
            .and_then(Value::elements)
            .unwrap_or_default();
        let paths: Option<Vec<Path>> = subjects.iter().map(|(_, s)| subject(read, *at, s)).collect();
        let kind = fact.value.field("kind").and_then(|k| read.variant(k));
        if let (Some(kind), Some(mut paths), Some(bound)) = (kind, paths, hard(read, *at, &fact.value)) {
            // A distance has no direction, an offset has.
            if matches!(kind, "dist" | "near" | "apart" | "clearance" | "skew") {
                paths.sort();
            }
            // What reaches for one distance is one pair, whatever the relation is called.
            let kind = if matches!(kind, "near" | "apart") {
                "near"
            } else {
                kind
            };
            let stretch = ["between", "within"].map(|f| given(fact.value.field(f)).map(|v| format!("{v:?}")));
            let key = (format!("{kind}{stretch:?}"), paths);
            by_pair.entry(key).or_default().push((*at, fact, bound));
        }
    }
    for mut same in by_pair.into_values().filter(|s| s.len() > 1) {
        same.sort_by_cached_key(|(at, f, _)| (read.depth(*at), read.path_of(*at), f.identity.to_string()));
        let mut all = Quantity::ENTIRE;
        let mut first: Option<&'f Fact> = None;
        for (at, fact, bound) in &same {
            let both = all.intersect(bound);
            match first {
                Some(first) if both.is_empty() => {
                    layout::conflict(read, out, (*at, fact), first, "bounds that no distance meets");
                    excluded.push(*fact);
                }
                _ => {
                    all = both;
                    first.get_or_insert(fact);
                }
            }
        }
    }
    excluded
}

fn subject(read: &Read<'_, '_>, at: usize, value: &Value) -> Option<Path> {
    if let Some(i) = read.instance(at, value) {
        return Some(read.path_of(i));
    }
    if let [(i, p)] = read.points(at, value).as_slice() {
        return Some(read.point_path(*i, *p));
    }
    match value.plain() {
        Value::Fact(name, _) | Value::Object(name) => Some(read.path_of(at).join(&super::model::path(name))),
        _ => None,
    }
}

// ---- the consumers ------------------------------------------------------------------------------------------------------------

fn relation(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, purpose: Option<usize>) {
    let of = &fact.value;
    let Some(kind) = of.field("kind").and_then(|k| read.variant(k)) else {
        return;
    };
    let subjects: Vec<Value> = match of.field("subjects").and_then(Value::elements) {
        Some(items) => items.into_iter().map(|(_, v)| v).collect(),
        None => return,
    };
    match kind {
        "bundle" => bundle(read, out, at, fact, subjects),
        "same_length" | "skew" | "path_length" | "profile" | "max_vias" => {
            if !of_tracks(read, out, at, fact, kind) {
                let message = if kind == "path_length" {
                    "`path_length` goes from one item or end of a track to another one of the same track"
                } else {
                    "`profile` takes tracks of this module, and an impedance for one track or for a pair"
                };
                no_tracks(read, out, at, fact, message);
            }
        }
        _ => {
            let stated = placed::Stated {
                read,
                at,
                fact,
                kind,
                subjects: &subjects,
                bound: hard(read, at, of),
                purpose,
            };
            placed::build(&stated, out);
        }
    }
}

/// A relation whose subjects are no tracks it can work with.
fn no_tracks(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, message: &str) {
    out.found(
        read,
        at,
        Finding::error(language::TYPE_MISMATCH, fact.loc, message),
    );
}
fn bundle(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, subjects: Vec<Value>) {
    let [order, spacing] = ["order", "spacing"].map(|name| option(&fact.value, name));
    let order = order.as_ref().and_then(Value::elements);
    let order: Vec<Value> = order.map_or(subjects, |o| o.into_iter().map(|(_, v)| v).collect());
    let members: Option<Vec<Path>> = order.iter().map(|t| track_of(read, at, t)).collect();
    let Some(members) = members else {
        no_tracks(read, out, at, fact, "`bundle` takes tracks of this module");
        return;
    };
    let path = match &fact.identity {
        Identity::Named(name) => read.path_of(at).join(&super::model::path(name)),
        Identity::Site(site) => read.path_of(at).child(site.to_string().as_str()),
    };
    out.statements.bundles.push(read.element(at, fact));
    out.layout.bundles.push(BundleSpec {
        path,
        members,
        spacing: read.length(at, spacing.as_ref()).unwrap_or(BUNDLE_SPACING),
        skew: None,
        span: fact.loc.span(read.w.program),
    });
}

/// A track as a subject: one bound with a name.
pub(super) fn track_of(read: &Read<'_, '_>, at: usize, value: &Value) -> Option<Path> {
    match value.plain() {
        Value::Fact(name, _) | Value::Object(name) => Some(read.path_of(at).join(&super::model::path(name))),
        Value::Struct(fact) => {
            let site: &Site = fact.site.as_deref()?;
            let mut facts = read.facts("layout", "Track");
            let found =
                facts.find(|(i, f)| *i == at && matches!(&f.identity, Identity::Site(s) if **s == *site));
            found.map(|(at, f)| track::track_path(read, at, f))
        }
        _ => None,
    }
}

pub(super) fn prefer(read: &Read<'_, '_>, at: usize, wish: &Wish) -> Option<Prefer> {
    let known = |q: &Quantity| q.single().and_then(|b| b.enclosure().single_point());
    let first = wish.args.first().and_then(|v| read.quantity(at, v));
    let shape = match &wish.shape {
        Some(("step", _)) => Shape::Step,
        Some((name @ ("exp" | "asymptotic"), args)) => {
            let arg = args
                .first()
                .and_then(|v| read.quantity(at, v))
                .as_ref()
                .and_then(known)?;
            match *name {
                "exp" => Shape::Exp { rate: arg },
                _ => Shape::Asymptotic { knee: arg },
            }
        }
        _ => Shape::Linear,
    };
    Some(match (wish.kind, first) {
        ("lower", _) => Prefer::Lower(shape),
        ("higher", _) => Prefer::Higher(shape),
        ("any", _) => Prefer::Any,
        ("toward", Some(q)) => Prefer::Toward {
            target: q.single()?,
            shape,
        },
        ("away_from", Some(q)) => Prefer::AwayFrom {
            value: q.single()?,
            shape,
        },
        ("band", Some(q)) => Prefer::Band {
            ideal: q.hull(),
            shape,
        },
        _ => return None,
    })
}
