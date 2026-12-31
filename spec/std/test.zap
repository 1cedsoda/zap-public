/// Tests over a design with a simulator behind a port (spec section 11.3).

use std::units::*
use std::electrical::*

struct Waveform { min: Voltage, max: Voltage }
struct Stimulus { at: Conn, from: Voltage, to: Voltage, in: Time, after: Time }
enum ResultKind { operating_point, transient, ac }
struct Result { kind: ResultKind }

/// Holds `at` from outside: at `from`, then from `after` on to `to` within `in`. It replaces what the design says
/// provides that net.
fn ramp(at: Conn, from: Voltage, to: Voltage, in: Time, after: Time = 0s) -> Stimulus {
  Stimulus { at, from, to, in, after }
}
/// The rest at the end of every ramp, over all tolerances.
extern fn operating_point(supply: [Stimulus]) -> Result from kernel
/// The course from 0 s to `stop` with every value at its nominal, in steps of at most `step`.
extern fn transient(stop: Time, step: Time, supply: [Stimulus]) -> Result from kernel
/// The response to a small signal on the net `input`, around the rest at the end of every ramp.
extern fn ac(input: Conn, from: Frequency, to: Frequency, supply: [Stimulus]) -> Result from kernel
/// The voltage of a net over the run.
extern fn v(r: Result, at: Conn) -> Waveform from kernel
/// From `by` on it stays `within` its value at the end of the run, whatever that is.
extern fn settled(w: Waveform, within: Ratio, by: Time) -> Bool from kernel
/// From `by` on it stays inside `to`.
extern fn reaches(w: Waveform, to: Voltage, by: Time) -> Bool from kernel
/// The voltage at a time.
extern fn level(w: Waveform, at: Time) -> Voltage from kernel
/// How large the small signal is on a net, relative to the one on `input`, and how far it is ahead.
extern fn gain(r: Result, at: Conn, frequency: Frequency) -> Ratio from kernel
extern fn phase(r: Result, at: Conn, frequency: Frequency) -> Angle from kernel
/// The worst value over the corners of every tolerance the value depends on.
extern fn worst_case<T>(x: T) -> T from kernel

fact(any) struct TestPlan { alternates: Bool, samples: Int, seed: Int }
/// Runs the test for every verified alternate, or as `samples` seeded Monte Carlo runs.
fn plan(alternates: Bool = false, samples: Int = 0, seed: Int = 0) -> TestPlan { TestPlan { alternates, samples, seed } }
