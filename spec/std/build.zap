/// The build context (spec section 10).

use std::units::*
use std::i18n::Lang
use std::design::{Role, ChangeClass}
use std::fab::FabProfile
use std::insulation::Environment
use std::production::Stage
use std::supply::{SupplyLayer, LibraryLayer, Selection}

enum DesignatorScope { root, board, panel, each(module) }
enum Policy {
  path_order, position, locked, prefix_board(Template), hundreds(module),
  /// The text for a part, from the part and the number `path_order` gives it in its scope.
  by((Instance, Int) -> String),
}
enum Numbering { scope(of: DesignatorScope, policy: Policy = path_order), same_as(Role) }
struct Designators { print: Numbering = scope(of: board), assembly: Numbering = same_as(print) }

enum Base { none, release(String) }

struct Context {
  root: module,
  target: Option<FabProfile> = None,
  stages: [Stage] = [],
  quantity: Choice<Int> = 1,
  plan_quantity: Option<Int> = None,
  libraries: [LibraryLayer] = [project, generic],
  supply: [SupplyLayer] = [],
  selection: Selection = Selection {},
  environment: Environment = Environment {},
  designators: Designators = Designators {},
  language: Lang = en,
  base: Base = none,
  allow: ChangeClass = Structural,
  /// What this context makes is a release: nothing in it is a draft, obsolete or unverified (spec 10.8).
  release: Bool = false,
  date: Option<Date> = None,
  rates: {String: Ratio} = {},
  /// How much warmer than its surroundings the current may make copper.
  copper_rise: Temperature = 10K,
}

/// Several contexts ordered together.
struct Campaign { contexts: [context] }
fn campaign(contexts: [context]) -> Campaign { Campaign { contexts } }
