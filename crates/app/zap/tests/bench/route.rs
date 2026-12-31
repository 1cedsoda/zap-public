//! The interactive router on the boards of `benches/route`: what the bench times does real work and
//! leaves the board as legal as it was.

use std::collections::BTreeSet;

use zap_solvers::route::interactive::{Outcome, Status, World};

use crate::boards::{Bench, LAYERS, NETS, reference, sensor_node};
use crate::drags::{Aim, TOOLS, Tally, Tool, run};

/// The conflicts of a board as unordered pairs of keys and nets, however its lines are cut.
fn conflicts(bench: &Bench, world: &World) -> BTreeSet<String> {
    world
        .conflicts(&bench.rules)
        .into_iter()
        .map(|(id, c)| {
            let net = world.line(id).and_then(|l| l.net);
            let (a, b) = (format!("{net:?}"), format!("{:?} {:?}", c.with.net, c.with.kind));
            format!("{a} - {b} on {}", c.layer)
        })
        .collect()
}

fn drags_stay_legal(bench: &Bench) {
    let before = conflicts(bench, &bench.world);
    assert!(before.is_empty(), "{}: {before:?}", bench.name);
    for (name, tool) in TOOLS {
        if tool == Tool::Route(3) {
            continue;
        }
        let mut last: Option<Outcome> = None;
        let (mut moves, mut found) = (0usize, 0usize);
        let check = |world: &World, outcome: &Outcome| {
            let new: Vec<String> = conflicts(bench, &world.with(outcome))
                .difference(&before)
                .cloned()
                .collect();
            assert!(new.is_empty(), "{} {name}: {new:?}\n{outcome:?}", bench.name);
            let (after, done) = world.commit(&bench.rules, outcome);
            let new: Vec<String> = conflicts(bench, &after).difference(&before).cloned().collect();
            assert!(
                new.is_empty(),
                "{} {name}, smoothed: {new:?}\n{done:?}",
                bench.name
            );
        };
        run(bench, Aim::Random, tool, 3, |m| {
            moves += 1;
            found += usize::from(m.outcome.status != Status::Blocked);
            // Every twentieth position in full.
            if moves % 20 == 0 {
                check(m.world, &m.outcome);
            }
            last = Some(m.outcome);
        });
        // Random pads: some lie behind copper that nothing gets past, pairs most often.
        assert!(
            found * 4 > moves,
            "{} {name}: only {found} of {moves} moves found a way",
            bench.name
        );
        assert!(last.is_some());
    }
}

/// Drags along ground that is known to have room: a push may give up in few places only, and a pair finds
/// its way nearly always.
fn drags_in_a_channel_find_their_way(bench: &Bench) {
    for (tool, fallbacks, blocked) in [(Tool::Route(1), 5, 1), (Tool::Pair, 13, 12)] {
        let mut tally = Tally::default();
        run(bench, Aim::Channel, tool, 25, |m| tally.add(&m));
        let percent = |n: usize| 100 * n / tally.times.len().max(1);
        let got = (percent(tally.fell_back), percent(tally.blocked));
        assert!(
            got.0 <= fallbacks && got.1 <= blocked,
            "{} {tool:?}: {got:?} % fell back, blocked",
            bench.name
        );
    }
}

#[test]
fn drags_in_a_channel_of_the_reference_board_find_their_way() {
    drags_in_a_channel_find_their_way(&reference());
}

#[test]
fn drags_in_a_channel_of_the_sensor_node_find_their_way() {
    drags_in_a_channel_find_their_way(&sensor_node().expect("examples/sensor-node"));
}

#[test]
fn drags_on_the_reference_board_stay_legal() {
    let bench = reference();
    let nets: BTreeSet<_> = bench.starts.iter().map(|s| s.net).collect();
    assert_eq!(
        (nets.len(), bench.world.layers()),
        (NETS, LAYERS),
        "{}",
        bench.summary
    );
    drags_stay_legal(&bench);
}

#[test]
fn drags_on_the_sensor_node_stay_legal() {
    let bench = sensor_node().expect("examples/sensor-node");
    drags_stay_legal(&bench);
}
