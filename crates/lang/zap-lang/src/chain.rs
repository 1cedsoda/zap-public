//! Chains, `connect a -> r -> b` (spec section 7.8): the way through a module, and what is said where there is none.

use super::Signatures;
use super::sig::ModuleSig;
use super::ty::Ty;

/// The port a chain enters a module by, and the one it leaves by.
pub type Way = (String, String);

/// The way through an instance of type `ty`, or through each element of a collection of them. `None` for a connection
/// point, and for a module that has none.
pub fn way<'s>(ty: &Ty, signatures: &'s Signatures) -> Option<&'s Way> {
    match ty {
        Ty::Instance(def) => signatures.modules.get(def)?.through.as_ref(),
        Ty::List(t) | Ty::Map(_, t) => way(t, signatures),
        _ => None,
    }
}

/// Why no chain goes through `link`, an instance of `module`, and what to write.
pub(super) fn no_way(sig: &ModuleSig, link: &str, module: &str) -> (String, String) {
    let ports: Vec<&str> = sig.ports.iter().map(|p| p.name.as_str()).collect();
    let message = match ports.as_slice() {
        [] => format!("`{link}` (`{module}`) has no ports a chain could go through"),
        [one] => format!("`{link}` (`{module}`) has one port, {one}; a chain goes through two"),
        [a, b] => format!(
            "`{link}` (`{module}`) has the ports {a} and {b}, and nothing says which of them a chain enters by"
        ),
        _ => format!(
            "`{link}` (`{module}`) has the ports {}, and declares no way through",
            ports.join(", ")
        ),
    };
    let hint = match ports.as_slice() {
        [] => "leave it out of the chain".to_owned(),
        [one] => format!("name the port to join it with both sides: `{link}.{one}`"),
        [a, b, ..] => format!(
            "write the way, `({link}.{a}, {link}.{b})`, or declare it in the header of `{module}`: `through {a} -> {b}`"
        ),
    };
    (message, hint)
}

/// Why a chain cannot end at `link`, an instance, and what to write.
pub(super) fn open_end(sig: Option<&ModuleSig>, link: &str) -> (String, String) {
    let ports = sig.map_or(&[][..], |s| s.ports.as_slice());
    let named: Vec<String> = ports
        .iter()
        .take(4)
        .map(|p| format!("`{link}.{}`", p.name))
        .collect();
    let hint = if named.is_empty() {
        "end the chain at a net or a port".to_owned()
    } else {
        format!("name the port: {}", named.join(" or "))
    };
    (
        format!("a chain ends at a connection point, and `{link}` is a part"),
        hint,
    )
}
