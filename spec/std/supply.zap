/// Where definitions, offers and stock come from (spec section 10.5).

use std::units::*

enum LibraryLayer { project, generic, package(String) }
enum SupplyLayer { shelf(String), jlcpcb_private(String), jlcpcb, distributors([Distributor]) }
enum Distributor { Jlcpcb, Lcsc, Mouser, DigiKey }

/// How part selection weighs offers.
struct Selection {
  distributors: [Distributor] = [],
  /// Cost per unique part by offer attribute (`"jlcpcb.library=extended"`).
  fees: {String: Money} = {},
  /// What one full point of preference score is worth.
  rate: Money = 0.05USD,
  /// Second sources that may be chosen although they do not state every limit of the part they stand for.
  unrated: [module] = [],
}
