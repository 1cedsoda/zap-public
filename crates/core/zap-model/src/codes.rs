//! The codes of the connectivity findings of [`Design::netlist`](crate::Design::netlist), so callers and
//! tests compare against a constant instead of a string.

use zap_base::diag::Code;

/// A pin marked `nc` is connected.
pub const NC_CONNECTED: Code = Code("model.nc_connected");
/// A pin is connected to no other pin and no root port.
pub const UNCONNECTED_PIN: Code = Code("model.unconnected_pin");
/// Two named nets of one scope end up in one net without a direct connection between them.
pub const NAMED_NETS_CONNECTED: Code = Code("model.named_nets_connected");
/// A `moved old -> new` nothing needs any more: no source was matched through it and nothing outside the
/// sources (the lock) names the old path. Deleting the statement changes nothing (`zap lint --fix`).
pub const MOVED_STALE: Code = Code("moved.stale");
