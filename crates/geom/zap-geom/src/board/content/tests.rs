use std::collections::BTreeSet;

use zap_base::diag::{FileId, Span};
use zap_base::num::{Nm, Point2};
use zap_model::{LayoutRule, NodePos, SpanMode, TrackLayer, TrackRule, ZoneConnect, ZoneLayer, ZoneShape};

use super::*;
use crate::layers::Stackup;
use crate::poly::Shape;
use crate::stack::{Lamination, LayerStack};

fn p(text: &str) -> Path {
    Path::parse(text).unwrap()
}

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

/// A layout with a statement of the kinds a routed board has, all of them written at `span`.
fn layout(span: Span) -> BoardLayout {
    let node = |name: &str, x: i64| TrackNode {
        name: name.to_owned(),
        pos: NodePos::Fixed(at(x, 0)),
        grid: None,
        angle: None,
        width: None,
        via: None,
        via_size: None,
        via_style: Default::default(),
        span,
    };
    let piece = TrackSpanSpec {
        mode: SpanMode::Manual(vec![at(5, 5)]),
        width: None,
        span,
    };
    BoardLayout {
        tracks: vec![Arc::new(TrackSpec {
            path: p("t"),
            instance: Path::root(),
            net: None,
            nodes: vec![node("a", 0), node("b", 10)],
            spans: vec![piece],
            width: Some(Nm(200)),
            profile: None,
            clearance: None,
            layer: TrackLayer::Top,
            cut: None,
            span,
        })],
        zones: vec![ZoneSpec {
            net: p("gnd"),
            instance: Path::root(),
            layer: ZoneLayer::Top,
            shape: ZoneShape::Outline,
            clearance: Nm(200),
            connect: ZoneConnect::Solid,
            priority: 0,
            keep_islands: false,
            keepouts: Vec::new(),
            span,
        }],
        ..BoardLayout::default()
    }
}

fn constraint(scope: &str) -> LayoutConstraint {
    LayoutConstraint {
        rule: LayoutRule::Pattern {
            parts: vec![p("r1"), p("r2")],
            step: (Nm(100), Nm(0)),
        },
        span: Span::DETACHED,
        scope: p(scope),
    }
}

#[test]
fn a_statement_that_moves_in_the_text_keeps_its_key() {
    let moved = Span::new(FileId(3), 100, 200);
    assert_eq!(content_key(&layout(Span::DETACHED)), content_key(&layout(moved)));
}

fn bend(min: i64) -> TrackRelation {
    TrackRelation {
        rule: TrackRule::BendRadius {
            track: p("t"),
            min: Nm(min),
        },
        between: None,
        within: None,
        span: Span::DETACHED,
        scope: Path::root(),
    }
}

#[test]
fn whatever_a_statement_says_changes_the_key() {
    let span = Span::DETACHED;
    let edits: [fn(&mut BoardLayout); 16] = [
        |_| {},
        |l| Arc::make_mut(&mut l.tracks[0]).nodes[1].pos = NodePos::Fixed(at(11, 0)),
        |l| Arc::make_mut(&mut l.tracks[0]).nodes[1].name = "c".to_owned(),
        |l| Arc::make_mut(&mut l.tracks[0]).nodes[0].via = Some(TrackLayer::Bottom),
        |l| Arc::make_mut(&mut l.tracks[0]).spans[0].mode = SpanMode::Auto,
        |l| Arc::make_mut(&mut l.tracks[0]).width = None,
        |l| Arc::make_mut(&mut l.tracks[0]).clearance = Some(Nm(200)),
        |l| l.zones[0].priority = 1,
        |l| l.zones[0].net = p("vcc"),
        |l| l.tracks.push(l.tracks[0].clone()),
        |l| l.constraints.push(constraint("a")),
        |l| l.constraints.push(constraint("b")),
        |l| l.implied.push((constraint("a"), 0)),
        |l| l.implied.push((constraint("a"), 1)),
        |l| l.track_relations.push(bend(100)),
        |l| l.track_relations.push(bend(200)),
    ];
    let keys: BTreeSet<u128> = edits
        .iter()
        .map(|edit| {
            let mut l = layout(span);
            edit(&mut l);
            content_key(&l)
        })
        .collect();
    assert_eq!(keys.len(), edits.len());
}
#[test]
fn the_presses_of_a_region_change_the_key() {
    let area = Shape::rect(at(0, 0), at(100, 100)).unwrap();
    let pressed = |a, b| {
        let mut stack = LayerStack::of(Stackup::four_layer_fr4());
        stack.lamination = Lamination {
            presses: vec![crate::stack::Span::new(a, b)],
        };
        content_key(&BoardStack {
            regions: vec![Region::new("board", stack, area.clone())],
            ..BoardStack::default()
        })
    };
    assert_ne!(pressed(0, 3), pressed(1, 2));
}

#[test]
fn words_that_look_alike_have_keys_of_their_own() {
    // Zeros, single bits, order and length: what a weak hash of small integers mixes up.
    let mut seen = BTreeSet::new();
    let mut count = 0;
    for a in 0..64_u64 {
        for b in 0..64_u64 {
            let values: [Vec<u64>; 3] = [vec![a, b], vec![1 << a, 1 << b], vec![a << 32, 0, b]];
            for v in values {
                count += usize::from(seen.insert((v.clone(), key_of(&v))));
            }
        }
    }
    let keys: BTreeSet<u128> = seen.iter().map(|(_, k)| *k).collect();
    let values: BTreeSet<&Vec<u64>> = seen.iter().map(|(v, _)| v).collect();
    assert_eq!((keys.len(), values.len()), (count, count));
}
