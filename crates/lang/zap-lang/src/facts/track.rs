//! Tracks: chains of nodes with stable ids, and the spans between them (spec section 12.4).

use std::collections::BTreeSet;
use std::sync::Arc;
use zap_base::diag::Span;
use zap_base::num::{Nm, Point2, Vec2};
use zap_model::{
    BackdrillSpec, Fill, NodePos, Path, PlaceAnchor, SpanMode, Stretch, Tent, TrackLayer, TrackNode,
    TrackSpanSpec, TrackSpec, ViaKind, ViaSpec, ZoneLayer,
};

use super::super::query::codes::DUPLICATE_KEY;
use super::super::query::facts::{Fact, Identity};
use super::super::query::fragment::Finding;
use super::super::query::path::Seg;
use super::super::query::select::Element;
use super::super::query::value::{Struct, Value};
use super::read::{Fields, Read};
use super::shape::{arg, call, given};
use super::{Lowered, codes, layout, model, stackup};

/// An item of a path.
enum Item<'v> {
    Node(TrackNode),
    /// A span left to the router.
    Auto {
        width: Option<Nm>,
        layer: Option<TrackLayer>,
    },
    /// Spans the router lays along nodes.
    Guided(&'v Value),
    /// A straight span, which is also what stands between two items without anything.
    Manual,
}

/// A `track` statement that gave a track without a finding, from nothing but itself, the structure of the design and,
/// where it `joins` another one, the statements of the other tracks.
#[derive(Clone, Debug)]
struct Known {
    at: usize,
    identity: Identity,
    value: Arc<Struct>,
    /// `None` where it has to be read again.
    spec: Option<Arc<TrackSpec>>,
    joins: bool,
}

impl Known {
    fn new(at: usize, fact: &Fact, spec: Option<&Arc<TrackSpec>>) -> Known {
        let spec = spec.filter(|_| fact.value.fields.iter().all(|(_, v)| is_settled(v)));
        let is_pad = |n: &TrackNode| matches!(n.pos, NodePos::Pad { .. });
        let joins = |s: &Arc<TrackSpec>| {
            ![s.nodes.first(), s.nodes.last()]
                .into_iter()
                .flatten()
                .all(is_pad)
        };
        Known {
            at,
            identity: fact.identity.clone(),
            value: Arc::clone(&fact.value),
            joins: spec.is_some_and(joins),
            spec: spec.cloned(),
        }
    }

    fn says(&self, at: usize, fact: &Fact) -> bool {
        self.at == at
            && self.identity == fact.identity
            && (Arc::ptr_eq(&self.value, &fact.value) || self.value == fact.value)
    }
}

/// The tracks of a design, for the next one of the same structure.
#[derive(Clone, Debug, Default)]
pub(super) struct Tracks {
    known: Vec<Known>,
    /// How many statements were read, not taken from the design before.
    pub read: usize,
}

/// Whether a value is the same for every state of the fields of the design.
pub(super) fn is_settled(value: &Value) -> bool {
    match value.plain() {
        Value::None
        | Value::Bool(_)
        | Value::Int(_)
        | Value::Str(_)
        | Value::Date(_)
        | Value::Quantity(_)
        | Value::Instance(_)
        | Value::Point(_)
        | Value::Object(_)
        | Value::Geometry(_) => true,
        Value::Some(of) => is_settled(of),
        Value::List(items) | Value::Tuple(items) => items.iter().all(is_settled),
        Value::Map(entries) => entries.iter().all(|(_, v)| is_settled(v)),
        Value::Variant { data, .. } => data.iter().all(|(_, v)| is_settled(v)),
        Value::Struct(of) => of.fields.iter().all(|(_, v)| is_settled(v)),
        Value::Kernel(call) => {
            matches!(&*call.name, "rel" | "pad_of" | "origin" | "center")
                && call.args.iter().all(|(_, v)| is_settled(v))
        }
        _ => false,
    }
}

/// `earlier` are the tracks of a design with the structure of this one.
pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered, earlier: Option<&Tracks>) -> Tracks {
    let facts: Vec<(usize, &Fact)> = read.facts("layout", "Track").collect();
    let before = earlier.map_or(&[][..], |t| &t.known);
    let says = |i: usize, at: usize, fact: &Fact| before.get(i).filter(|k| k.says(at, fact));
    let same: Vec<Option<&Known>> = facts
        .iter()
        .enumerate()
        .map(|(i, (at, f))| says(i, *at, f))
        .collect();
    let are_all_same = before.len() == facts.len() && same.iter().all(Option::is_some);
    let mut tracks = Tracks::default();
    for ((at, fact), same) in facts.into_iter().zip(same) {
        let known = same.filter(|k| k.spec.is_some() && (are_all_same || !k.joins));
        let known = match known {
            Some(known) => moved(known, fact, fact.loc.span(read.w.program)),
            None => {
                tracks.read += 1;
                let found = out.findings.len();
                let spec = track(read, out, at, fact).map(Arc::new);
                if let Some(spec) = &spec {
                    out.layout.tracks.push(Arc::clone(spec));
                    out.statements.tracks.push(read.element(at, fact));
                }
                let is_clean = out.findings.len() == found;
                tracks
                    .known
                    .push(Known::new(at, fact, spec.as_ref().filter(|_| is_clean)));
                continue;
            }
        };
        if let Some(spec) = &known.spec {
            out.layout.tracks.push(Arc::clone(spec));
            out.statements.tracks.push(read.element(at, fact));
        }
        tracks.known.push(known);
    }
    tracks
}

/// The same track, of a statement that stands at `span` now: every place in it is that of its statement.
fn moved(known: &Known, fact: &Fact, span: Span) -> Known {
    let mut known = known.clone();

    // The next comparison finds the very same value and need not go into it.
    known.value = Arc::clone(&fact.value);
    if let Some(spec) = known.spec.as_mut().filter(|s| s.span != span) {
        let spec = Arc::make_mut(spec);
        spec.span = span;
        spec.nodes.iter_mut().for_each(|n| n.span = span);
        spec.spans.iter_mut().for_each(|s| s.span = span);
    }
    known
}
/// The path of a track: its name, or what its call says where it has none. It does not depend on other statements.
pub(super) fn track_path(read: &Read<'_, '_>, at: usize, fact: &Fact) -> Path {
    let around = read.path_of(at);
    match &fact.identity {
        Identity::Named(name) => around.join(&model::path(name)),
        Identity::Site(site) => around.child(site.to_string().as_str()),
    }
}

fn wrong_path(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, message: &str) {
    out.found(
        read,
        at,
        Finding::error(codes::LAYOUT_TRACK_PATH, fact.loc, message),
    );
}

fn track(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact) -> Option<TrackSpec> {
    let field = |name| fact.value.field(name);
    let span = fact.loc.span(read.w.program);
    let all = field("ends")?.elements()?;
    let items = field("path").and_then(Value::elements).unwrap_or_default();
    // Along a path a net is no place: it says what net the track is on.
    let (named, ends): (Vec<_>, Vec<_>) = all
        .iter()
        .cloned()
        .partition(|(_, end)| !items.is_empty() && is_net(read, at, end));
    let net = named
        .first()
        .and_then(|(_, end)| read.nets(at, end).into_iter().next());
    if items.is_empty() && ends.len() < 2 {
        wrong_path(read, out, at, fact, "a track joins at least two points");
        return None;
    }
    if !items.is_empty() && ends.len() > 2 {
        let message = "a track with a `path` has at most two ends: split it at a junction";
        wrong_path(read, out, at, fact, message);
        return None;
    }
    let mut chain = Vec::new();
    for (_, end) in &ends {
        chain.push(TrackNode {
            pos: end_of(read, at, end)?,
            ..node(read, at, end, span)
        });
    }
    one_net(
        read,
        out,
        at,
        fact,
        &all.iter().map(|(_, v)| v).collect::<Vec<_>>(),
    );
    let layer = layout::layer(read, field("layer")).unwrap_or(TrackLayer::Top);
    let mut spec = TrackSpec {
        path: track_path(read, at, fact),
        instance: read.path_of(at),
        net,
        nodes: Vec::new(),
        spans: Vec::new(),
        width: read.length(at, field("width")),
        profile: None,
        clearance: read.length(at, field("clearance")),
        layer,
        cut: given(field("cut")).and_then(|v| read.zone_shape(at, Some(v))),
        span,
    };
    if items.is_empty() {
        spec.spans = vec![open_span(None, span); chain.len() - 1];
        spec.nodes = chain;
        return Some(spec);
    }
    let last = (chain.len() == 2).then(|| chain.pop()).flatten();
    spec.nodes = chain;
    // What stands between the last node and the next: `None` for nothing, a manual span.
    let mut between: Option<Option<Nm>> = None;
    let mut here = spec.layer.clone();
    let push = |spec: &mut TrackSpec, node: TrackNode, between: Option<Option<Nm>>| {
        if !spec.nodes.is_empty() {
            spec.spans.push(match between {
                Some(width) => open_span(width, node.span),
                None => TrackSpanSpec {
                    mode: SpanMode::Manual(Vec::new()),
                    width: None,
                    span: node.span,
                },
            });
        }
        spec.nodes.push(node);
    };
    for (_, value) in &items {
        if let Some(message) = via_size_problem(read, at, value) {
            wrong_path(read, out, at, fact, message);
            return None;
        }
        let next = item(read, at, value, &here, span)?;
        if spec.nodes.is_empty() && !matches!(next, Item::Node(_)) {
            let message = "a track without an end starts at an item with a place";
            wrong_path(read, out, at, fact, message);
            return None;
        }
        match next {
            Item::Manual => between = None,
            Item::Node(node) => {
                here = node.via.clone().unwrap_or(here);
                push(&mut spec, node, between.take());
            }
            Item::Auto { width, layer } => {
                here = layer.unwrap_or(here);
                between = Some(width);
            }
            Item::Guided(inner) => {
                for (_, value) in inner.elements()? {
                    if let Item::Node(node) = item(read, at, &value, &here, span)? {
                        here = node.via.clone().unwrap_or(here);
                        push(&mut spec, node, Some(None));
                    }
                }
                between = Some(None);
            }
        }
    }
    // A via on a net that is stated is copper by itself: it stands in a pour.
    let is_lone_via = spec.net.is_some() && matches!(spec.nodes.as_slice(), [n] if n.via.is_some());
    match last {
        Some(last) => push(&mut spec, last, between),
        None if between.is_some() || spec.nodes.len() < 2 && !is_lone_via => {
            let message = "a track without a second end stops at an item with a place";
            wrong_path(read, out, at, fact, message);
            return None;
        }
        None => {}
    }
    // Without the ends, which are called what they stand on: a track may go back to its pin.
    let own = usize::from(!ends.is_empty())..spec.nodes.len() - usize::from(ends.len() == 2);
    let mut ids = BTreeSet::new();
    if let Some(twice) = spec.nodes[own]
        .iter()
        .map(|n| &n.name)
        .find(|id| !ids.insert(*id))
    {
        // The id is how others name the item, and how its wire is found again in the lock.
        let message = format!("the path has two items with the id `{twice}`");
        out.found(read, at, Finding::error(DUPLICATE_KEY, fact.loc, message));
        return None;
    }
    let free = |n: &TrackNode| matches!(n.pos, NodePos::Free);
    let stuck = spec
        .spans
        .iter()
        .zip(spec.nodes.windows(2))
        .any(|(s, ends)| matches!(s.mode, SpanMode::Manual(_)) && ends.iter().any(free));
    if stuck {
        let message = "a manual span is straight between two known points: state `at` of the item, or put `auto()` \
                       between it and its neighbours";
        wrong_path(read, out, at, fact, message);
        return None;
    }
    Some(spec)
}

/// What is wrong with the size a via states.
fn via_size_problem(read: &Read<'_, '_>, at: usize, item: &Value) -> Option<&'static str> {
    let (kind, data) = read.data(item)?;
    let length = |name: &str| {
        let mut fields = data.iter();
        let (_, value) = fields.find(|(n, _)| n.as_deref() == Some(name))?;
        read.length(at, Some(value))
    };
    if kind != "via" {
        return None;
    }
    match (length("drill"), length("diameter")) {
        (None, None) => None,
        (Some(drill), Some(diameter)) if Nm::ZERO < drill && drill < diameter => None,
        (Some(_), Some(_)) => Some("the drill of a via is above zero and below its diameter"),
        _ => Some("a via states its `drill` and its `diameter` together"),
    }
}

fn open_span(width: Option<Nm>, span: Span) -> TrackSpanSpec {
    TrackSpanSpec {
        mode: SpanMode::Auto,
        width,
        span,
    }
}

/// A node at an end, named by what it is.
fn node(read: &Read<'_, '_>, at: usize, end: &Value, span: Span) -> TrackNode {
    let name = read
        .points(at, end)
        .first()
        .map(|(i, p)| read.point_path(*i, *p).to_string());
    TrackNode {
        name: name.unwrap_or_default(),
        pos: NodePos::Free,
        grid: None,
        angle: None,
        width: None,
        via: None,
        via_size: None,
        via_style: None,
        span,
    }
}

fn is_net(read: &Read<'_, '_>, at: usize, end: &Value) -> bool {
    matches!(read.elements(at, end).as_slice(), [Element::Net(_)])
}

/// Where an end is: a pad, or an item of another track.
fn end_of(read: &Read<'_, '_>, at: usize, end: &Value) -> Option<NodePos> {
    if let Some(PlaceAnchor::Pin { part, pin }) = read.anchor(at, end) {
        return Some(NodePos::Pad { part, pin });
    }
    if let Some((track, node)) = item_ref(read, at, end) {
        return Some(NodePos::Junction { track, node });
    }
    position(read, at, given(Some(end))?)
}

/// `main.tap`: the track and the id of its item.
pub(super) fn item_ref(read: &Read<'_, '_>, at: usize, value: &Value) -> Option<(Path, String)> {
    let Value::Object(path) = value.plain() else {
        return None;
    };
    let (instance, rest) = read.below(at, path)?;
    let (Seg::Name(id), track) = rest.segs().split_last()? else {
        return None;
    };
    let of = read.design.instances.get(instance)?;
    let mut facts = of.fragment.facts.iter();
    let found = facts.any(|f| matches!(&f.identity, Identity::Named(name) if name.segs() == track));
    let mut name = read.path_of(instance);
    for seg in track {
        name = name.with(model::seg(seg));
    }
    found.then(|| (name, id.to_string()))
}

/// The stretch of a track between two of its items or ends; `of` are the tracks it may be of, or any.
pub(super) fn stretch(
    read: &Read<'_, '_>,
    out: &Lowered,
    at: usize,
    (a, b): (&Value, &Value),
    of: Option<&[&Path]>,
) -> Option<Stretch> {
    let end = |value: &Value| match item_ref(read, at, value) {
        Some((track, name)) => Some((Some(track), name)),
        None => {
            let points = read.points(at, value);
            let (i, p) = points.first()?;
            Some((None, read.point_path(*i, *p).to_string()))
        }
    };
    let ((on_a, a), (on_b, b)) = (end(a)?, end(b)?);
    let mut tracks = out.layout.tracks.iter().filter(|t| {
        let is_on = |on: &Option<Path>| on.as_ref().is_none_or(|on| *on == t.path);
        is_on(&on_a) && is_on(&on_b) && of.is_none_or(|of| of.contains(&&t.path))
    });
    let found = tracks.find(|t| zap_geom::board::relation::tracks::stretch(t, &a, &b).is_some())?;
    Some(Stretch {
        track: found.path.clone(),
        from: a,
        to: b,
    })
}

fn position(read: &Read<'_, '_>, at: usize, value: &Value) -> Option<NodePos> {
    if let Some(point) = read.point(at, Some(value)) {
        return Some(NodePos::Fixed(point));
    }
    let call = call(value).filter(|c| &*c.name == "rel")?;
    let Point2 { x, y } = read.point(at, arg(call, "by"))?;
    let anchor = read.anchor(at, arg(call, "anchor")?)?;
    let offset = Vec2::new(x, y);
    Some(NodePos::Relative { anchor, offset })
}

fn item<'v>(
    read: &Read<'_, '_>,
    at: usize,
    value: &'v Value,
    here: &TrackLayer,
    span: Span,
) -> Option<Item<'v>> {
    let (kind, data): (_, &'v Fields) = read.data(value)?;
    let field = |name: &str| {
        data.iter()
            .find(|(n, _)| n.as_deref() == Some(name))
            .map(|(_, v)| v)
    };
    let layer = |value| layout::layer(read, value);
    match kind {
        "auto" => {
            return Some(Item::Auto {
                width: read.length(at, field("width")),
                layer: layer(field("layer")),
            });
        }
        "guided" => return Some(Item::Guided(&data.first()?.1)),
        "manual" => return Some(Item::Manual),
        _ => {}
    }
    let Value::Str(id) = field("id")?.plain() else {
        return None;
    };
    let pos = match given(field("at")) {
        Some(at_) => position(read, at, at_)?,
        None => NodePos::Free,
    };
    let mut via = None;
    let mut via_size = None;
    let mut via_style = None;
    if let ("via", Some(Value::Tuple(ends))) = (kind, field("span").map(Value::plain)) {
        let [a, b] = &**ends else { return None };
        let (a, b) = (layer(Some(a))?, layer(Some(b))?);
        via = Some(if a == *here { b.clone() } else { a.clone() });
        via_size = read
            .length(at, field("diameter"))
            .zip(read.length(at, field("drill")));
        via_style = style(read, at, &field, (a, b)).map(Box::new);
    }
    Some(Item::Node(TrackNode {
        name: id.to_string(),
        pos,
        grid: None,
        angle: None,
        width: read.length(at, field("width")),
        via,
        via_size,
        via_style,
        span,
    }))
}

/// How a via is made; `None` for one through the board without anything special.
fn style<'v>(
    read: &Read<'_, '_>,
    at: usize,
    field: &dyn Fn(&str) -> Option<&'v Value>,
    span: (ZoneLayer, ZoneLayer),
) -> Option<ViaSpec> {
    let named = |name| field(name).and_then(|v| read.variant(v));
    let backdrill = field("backdrill").and_then(Value::elements).unwrap_or_default();
    let backdrill = backdrill.iter().filter_map(|(_, value)| {
        let Value::Struct(of) = value.plain() else {
            return None;
        };
        Some(BackdrillSpec {
            from_bottom: stackup::side(read, of.field("from")) == zap_geom::layers::Side::Bottom,
            to: layout::layer(read, of.field("to"))?,
            stub: read.length(at, of.field("stub"))?,
        })
    });
    let spec = ViaSpec {
        kind: named("kind").and_then(ViaKind::named).unwrap_or(ViaKind::Through),
        span,
        fill: match named("fill") {
            Some("filled") => Fill::Filled,
            Some("capped") => Fill::Capped,
            _ => Fill::None,
        },
        tent: match named("tent") {
            Some("open") => Tent::Open,
            Some("plugged") => Tent::Plugged,
            _ => Tent::Tented,
        },
        backdrill: backdrill.collect(),
    };
    let common = spec.kind == ViaKind::Through
        && spec.fill == Fill::None
        && spec.tent == Tent::Tented
        && spec.backdrill.is_empty();
    (!common).then_some(spec)
}
/// The ends of a track are on one net.
fn one_net(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact, ends: &[&Value]) {
    let mut nets: Vec<Path> = ends.iter().flat_map(|end| end_nets(read, at, end, 0)).collect();
    nets.sort();
    nets.dedup();
    if nets.len() > 1 {
        let names: Vec<String> = nets.iter().map(|n| format!("`{n}`")).collect();
        let message = format!(
            "the ends of this track are on different nets: {}",
            names.join(" and ")
        );
        out.found(
            read,
            at,
            Finding::error(codes::LAYOUT_TRACK_NET, fact.loc, message),
        );
    }
}

/// The nets of an end; of an item those of the track it is on.
fn end_nets(read: &Read<'_, '_>, at: usize, end: &Value, depth: usize) -> Vec<Path> {
    let own = read.nets(at, end);
    // Tracks that end on each other join nothing.
    if !own.is_empty() || depth > 8 {
        return own;
    }
    let Some((track, _)) = item_ref(read, at, end) else {
        return own;
    };
    let Some((at, fact)) = read.track(&track) else {
        return own;
    };
    let ends = fact
        .value
        .field("ends")
        .and_then(Value::elements)
        .unwrap_or_default();
    ends.iter()
        .flat_map(|(_, e)| end_nets(read, at, e, depth + 1))
        .collect()
}
