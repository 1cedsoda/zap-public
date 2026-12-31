// The sensor node on its test fixture, to look at: `zap view --context OnBench --board --3d --png bench.png`.
use std::design::waive
use std::fixture::*
use ./main::Main

device NodeOnFixture(plan: NeedlePlan = needles(of: Main())) {
  let fixture = Fixture(plan: plan)
  // Nothing but the needles touches the node.
  let node = Main() { _: nc }
  waive("mech.collision", at: fixture.needle, because: "a needle is a spring: the pins of the UART header push it in by 1.4 mm")
  waive("connect.rest_hides", at: node, because: "the node is fed through its header")
}
