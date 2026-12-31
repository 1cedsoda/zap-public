//! The currents through the copper of a build as data ([`zap_protocol::Query::Currents`]).

use zap_build::Build;
use zap_build::currents::{CopperCurrents, NetCurrent};
use zap_geom::board::Board;
use zap_geom::board::current::{Conductor, ConductorKind, NetDrop};
use zap_protocol::current::{
    ConductorInfo, CopperKind, CurrentPiece, CurrentReport, LoadInfo, NetCurrentInfo,
};

/// The conductors told of a net.
const TOLD: usize = 20;

/// Without a target nobody looks at the copper, and there is nothing to tell.
pub(crate) fn currents(build: &Build, net: Option<&str>, map: bool) -> CurrentReport {
    let known = build.currents();
    known.map_or_else(CurrentReport::default, |found| {
        report(found, &build.layout().board, net, map)
    })
}

pub(crate) fn report(found: &CopperCurrents, board: &Board, net: Option<&str>, map: bool) -> CurrentReport {
    let asked = || found.nets.iter().filter(|n| net.is_none_or(|name| n.net == name));
    let pieces = asked().filter(|_| map).filter_map(|n| n.drop.as_deref());
    CurrentReport {
        allowed_mk: found.rise_mk,
        nets: asked().map(|n| info(n, board, found.rise_mk)).collect(),
        map: pieces.flat_map(|drop| drawn(drop, board)).collect(),
    }
}

fn layer_name(board: &Board, index: usize) -> String {
    let layer = board.stackup.layer(index);
    layer.map(|l| l.name.to_string()).unwrap_or_default()
}

/// Nanovolts to microvolts.
fn micro(nv: i64) -> i64 {
    nv.saturating_add(500).div_euclid(1_000)
}

fn info(of: &NetCurrent, board: &Board, allowed: i64) -> NetCurrentInfo {
    let text = |paths: &[zap_model::Path]| paths.iter().map(ToString::to_string).collect();
    let drop = of.drop.as_deref();
    let mut loads: Vec<LoadInfo> = drop
        .iter()
        .flat_map(|d| &d.pins)
        .map(|p| LoadInfo {
            pin: p.pin.to_string(),
            current_ua: p.ua,
            drop_uv: p.nv.map(micro),
        })
        .collect();
    loads.sort_by_key(|l| (l.drop_uv.is_some(), std::cmp::Reverse(l.drop_uv)));
    let conductors = drop.map_or(&[][..], |d| &d.conductors);
    let warm = conductors.iter().filter(|c| c.rise_mk > allowed).count();
    NetCurrentInfo {
        net: of.net.clone(),
        total_ua: of.total_ua,
        is_return: of.is_return,
        sources: text(&of.sources),
        unstated: text(&of.unstated),
        loads,
        conductors: conductors
            .iter()
            .take(TOLD)
            .map(|c| conductor(c, board))
            .collect(),
        too_warm: u32::try_from(warm).unwrap_or(u32::MAX),
    }
}

fn conductor(c: &Conductor, board: &Board) -> ConductorInfo {
    let middle = c.at.min.midpoint(c.at.max);
    let kind = match c.kind {
        ConductorKind::Track => CopperKind::Track,
        ConductorKind::Neck => CopperKind::Neck,
        ConductorKind::Via => CopperKind::Via,
    };
    ConductorInfo {
        kind,
        layer: (kind != CopperKind::Via).then(|| layer_name(board, c.layer)),
        x_nm: middle.x.0,
        y_nm: middle.y.0,
        current_ua: c.ua,
        width_nm: c.width.0,
        density: c.density,
        rise_mk: c.rise_mk,
    }
}

fn drawn(drop: &NetDrop, board: &Board) -> Vec<CurrentPiece> {
    let pieces = drop.patches.iter().map(|p| CurrentPiece {
        net: drop.net.clone(),
        layer: layer_name(board, p.layer),
        a_nm: [p.a.x.0, p.a.y.0],
        b_nm: [p.b.x.0, p.b.y.0],
        width_nm: p.width.map(|w| w.0),
        drop_uv: micro(p.nv),
        density: p.density,
    });
    pieces.collect()
}
