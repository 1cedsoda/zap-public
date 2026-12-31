/// A second medium, as proof that the kernel knows no electricity: heat flowing between thermal nodes.

use std::units::*

connection Heat: thermal {
  across temperature: Temperature
  through flow: Wattage
}
