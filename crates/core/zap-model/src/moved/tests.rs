use zap_base::diag::Span;

use super::{Move, Moves};
use crate::Path;

fn p(text: &str) -> Path {
    Path::parse(text).expect("path")
}

fn mv(old: &str, new: &str) -> Move {
    Move {
        old: p(old),
        new: p(new),
        span: Span::DETACHED,
        lines: Span::DETACHED,
        used: false,
    }
}

#[test]
fn follows_the_nearest_prefix_and_carries_the_rest() {
    let moves = Moves::new(vec![mv("fb", "div"), mv("fb.r_hi", "div.top")]);
    assert_eq!(
        moves.follow(&p("fb.r_lo.a")).map(|(_, p)| p),
        Some(p("div.r_lo.a"))
    );
    assert_eq!(
        moves.follow(&p("fb.r_hi.a")).map(|(_, p)| p),
        Some(p("div.top.a"))
    );
    assert_eq!(moves.follow(&p("fbx")), None);
    assert_eq!(moves.follow_text("fb.r_lo"), "div.r_lo");
    assert_eq!(moves.follow_text("u1"), "u1");
    let origins: Vec<Path> = moves.origins(&p("div.top.a")).collect();
    assert_eq!(origins, [p("fb.top.a"), p("fb.r_hi.a")]);
}

#[test]
fn a_move_is_stale_when_nothing_needs_it() {
    let mut moves = Moves::new(vec![mv("r1", "r_in"), mv("r2", "r_out"), mv("c1", "c_in")]);
    let (used, _) = moves.follow(&p("c1")).expect("c1");
    moves.mark_used(used);
    let keys = [p("r2.x")];
    let stale: Vec<&Path> = moves.stale(&keys).map(|m| &m.old).collect();
    assert_eq!(stale, [&p("r1")]);
}
