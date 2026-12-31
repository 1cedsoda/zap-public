// A measurement prints what it measured.
#![allow(clippy::print_stderr)]
//! Where a settled sensor-node board's time goes, a part moved each time (ignored: a measurement, run by
//! hand with `cargo nextest run -p zap --test bench --release --run-ignored only board_settle --no-capture`).

use std::time::Instant;

use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_lang::outcome::Elaborated;
use zap_solvers::board::pinned::{FromPins, PinnedBoard};
use zap_solvers::board::{BoardSetup, LayoutCache, layout_design};

use crate::boards::sensor_node_build;

#[test]
#[ignore = "measurement"]
fn board_settle() {
    let build = sensor_node_build().expect("examples/sensor-node");
    let mut e = Elaborated::clone(build.elaborated());
    let setup = BoardSetup::of(Some(&JLCPCB_STANDARD_2L));
    let part = zap_model::Path::parse("c_core").unwrap();
    let laid = |e: &Elaborated, cache: &mut LayoutCache| -> PinnedBoard {
        let (design, from) = (&e.design, FromPins::none());
        layout_design(
            design,
            &e.placements,
            &e.layout,
            &e.affinities,
            &setup,
            cache,
            &from,
        )
    };
    let mut cache = LayoutCache::default();
    let _ = laid(&e, &mut cache);
    for i in 0..6 {
        if let Some(p) = e.placements.get_mut(&part) {
            p.position.x.0 += if i % 2 == 0 { 100_000 } else { -50_000 };
        }
        let t = Instant::now();
        let board = laid(&e, &mut cache).board;
        let layout = t.elapsed();
        let t = Instant::now();
        let cold = laid(&e, &mut LayoutCache::default()).board;
        let cold_time = t.elapsed();
        assert!(
            cold == board,
            "move {i}: the cached board differs from a cold build"
        );
        eprintln!(
            "move {i}: layout {layout:?} (cold {cold_time:?}), {} vias",
            board.vias.len()
        );
        eprintln!("  searches (memo hits, run): {:?}", cache.route_searches());
    }
}
