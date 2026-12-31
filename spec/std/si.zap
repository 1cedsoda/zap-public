/// Signal and power integrity (spec section 12.8): what a design asks of the way its signals and supplies take over the
/// finished board. The rules that judge it are in `std::layout::signal`.

use std::units::*
use std::electrical::*
use std::layers::Layer
use std::layout::ImpedanceProfile

/// The impedance of a trace alone, of a pair with `gap` between its halves, or of both, over the planes of `reference`.
/// `route(.., profile:)` and `profile(tracks, to:)` give copper the width that the stackup in force asks for on each
/// layer; without `on` every layer may be used. The finished lines are held to the same impedance.
fn impedance_profile(
  single: Option<Impedance> = None, diff: Option<Impedance> = None, on: [Layer] = [], reference: Conn, gap: Length = 0.2mm,
) -> ImpedanceProfile {
  ImpedanceProfile { single, diff, layers: on, reference, gap }
}

// ---- signals over several nets ---------------------------------------------------------------------------------------------

fact(any) struct XSignal { name: String, from: Conn, to: Conn }
/// A signal from pin to pin over any number of nets: through resistors, capacitors and inductors, over conductors to other
/// boards, and through what `passes` says. Its length and delay are those of the copper on this board and of the
/// conductors that state a length.
fn xsignal(key name: String, from: Conn, to: Conn) -> XSignal { XSignal { name, from, to } }

fact(any) struct PassThrough { a: Conn, b: Conn }
/// A part passes a signal on from `a` to `b`: an ESD array with separate pins, a common mode choke, a level shifter.
fn passes(a: Conn, key b: Conn) -> PassThrough { PassThrough { a, b } }

// ---- length and delay --------------------------------------------------------------------------------------------------------

fact(any) struct LengthMatch { group: [Subject], within: Length, to: Option<Subject> }
/// The lengths of the nets and xSignals of `group` differ by at most `within`: from that of `to`, else from the longest.
fn match_length(group: [Subject], within: Length, to: Option<Subject> = None) -> LengthMatch {
  LengthMatch { group, within, to }
}
fact(any) struct DelayMatch { group: [Subject], within: Time, to: Option<Subject> }
/// As `match_length`, for signals on layers of different speed.
fn match_delay(group: [Subject], within: Time, to: Option<Subject> = None) -> DelayMatch {
  DelayMatch { group, within, to }
}
fact(any) struct LengthLimit { of: Subject, max: Length }
/// The most a net, each net of an interface, or an xSignal may measure from pin to pin.
fn max_length(of: Subject, key max: Length) -> LengthLimit { LengthLimit { of, max } }
fact(any) struct DelayLimit { of: Subject, max: Time }
fn max_delay(of: Subject, key max: Time) -> DelayLimit { DelayLimit { of, max } }

// ---- neighbours and planes ---------------------------------------------------------------------------------------------------

fact(any) struct ParallelLimit {
  aggressor: Set<Conn>, victim: Option<Set<Conn>>, length: Length, gap: Option<Length>, widths: Ratio, across: Bool,
}
/// How far another signal may run beside an `aggressor`: at most `length` in all while the copper is closer than `gap`, or
/// without it than `widths` times the width of the aggressor. `across` compares neighbouring layers instead of one.
/// Without `victim` it holds for every signal.
fn max_parallel(
  aggressor: Set<Conn>, key victim: Option<Set<Conn>> = None, length: Length, gap: Option<Length> = None,
  widths: Ratio = 3.0, key across: Bool = false,
) -> ParallelLimit {
  ParallelLimit { aggressor, victim, length, gap, widths, across }
}
fact(any) struct ReturnPath { of: Set<Conn>, margin: Length, within: Length }
/// Asks for a reference plane under all of these nets that reaches `margin` beyond the track, and for a way for the return
/// current `within` this distance of a via that changes the plane. What is `HighSpeed` is asked without it.
fn return_path(of: Set<Conn>, margin: Length = 0.2mm, within: Length = 2mm) -> ReturnPath {
  ReturnPath { of, margin, within }
}

// ---- supplies ----------------------------------------------------------------------------------------------------------------

fact(any) struct SupplyVias { pins: Set<Conn>, count: Int, drill: Length, within: Length }
/// Each of these pins has `count` vias to its plane, drilled at least as wide as `drill`, `within` this distance of its pad.
/// A via counts for the pads that copper joins it to; pads of one pin that neither copper nor the part joins each need theirs.
fn supply_vias(pins: Set<Conn>, count: Int = 1, drill: Length = 0mm, within: Length = 1mm) -> SupplyVias {
  SupplyVias { pins, count, drill, within }
}
fact(any) struct PlaneCover { part: Instance, of: Conn, layer: Layer, min: Ratio }
/// The copper of a net on a layer covers at least this share of the area under a part.
fn plane_cover(under: Instance, key of: Conn, key on: Layer, min: Ratio = 80%) -> PlaneCover {
  PlaneCover { part: under, of, layer: on, min }
}
fact(any) struct PlaneNeck { of: Conn, layer: Option<Layer>, min: Length }
/// No area of a net is narrower than `min` anywhere.
fn plane_neck(of: Conn, key on: Option<Layer> = None, min: Length) -> PlaneNeck { PlaneNeck { of, layer: on, min } }
fact(any) struct DropLimit { of: Set<Conn>, max: Voltage }
/// The copper of a net loses at most `max` between its source and any pin that draws current from it.
fn max_drop(of: Set<Conn>, key max: Voltage) -> DropLimit { DropLimit { of, max } }
