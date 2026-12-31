/// Production stages and quotes (spec section 10.4).

use std::units::*
use std::layers::Side
use std::fab::{AssemblyService, FabProfile, Provider}
use std::supply::SupplyLayer

enum Stock { provider, consigned, layers([SupplyLayer]) }
enum PanelBy { none, provider }

/// The limits of the board are those of the `target` of its `fab` stage, else of the context, else the standard two-layer
/// service of the provider. A profile of another maker is an error.
/// The `service` of an `smt` or `tht` stage says what may be assembled. Without one it is the first of the provider that does
/// the work: at `Jlcpcb` the economic one for one side of up to 50 boards, else the standard one.
enum Stage {
  fab(by: Provider, target: Option<FabProfile> = None, panel: PanelBy = none),
  smt(
    by: Provider, side: Side = top, parts: Set<Instance> = all, stock: Stock = provider,
    service: Option<AssemblyService> = None,
  ),
  tht(by: Provider, parts: Set<Instance>, stock: Stock = provider, service: Option<AssemblyService> = None),
  hand(by: Provider, parts: Set<Instance>, stock: Stock = consigned, per_joint: Money = 0USD),
  /// Needles touch the nets: from one `side` or from both, places at least `min_pad` wide and `pitch` apart. `probes` are pins
  /// that may be touched although their part stands on them, or nets, for all their pins.
  test(by: Provider, side: Option<Side> = None, probes: Option<Set<Conn>> = None, min_pad: Length = 0.6mm, pitch: Length = 1.27mm),
  ship(to: String),
}

/// The rules of a provider's price. The entries of a `quote` are expressions over the request below.
struct QuoteRules {
  setup: Money = 0USD, per_board: Money = 0USD, per_part: Money = 0USD, per_unique_part: Money = 0USD,
  per_joint: Money = 0USD, stencil: Money = 0USD, minimum: Money = 0USD,
}
/// The names in scope of a `quote` body.
struct QuoteRequest {
  quantity: Int, sides: Int, layers: Int, parts: Int, unique_parts: Int, joints: Int, width: Length, height: Length,
}
