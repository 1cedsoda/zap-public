//! What a statement says about a field: its kind ([`Kind`]), a requirement with its reason ([`Req`]) and
//! a preference ([`Pref`]), each written as Zap.

use crate::sdk::Q;
use crate::sdk::quantity::Misuse;

/// The declared type of a parameter or field (`Voltage`, a non-negative `Resistance`, an enum), optionally
/// with a default written as `= value` on the declaration.
#[derive(Clone, Debug)]
pub struct Kind {
    ty: String,
    /// The zero of a quantity type (`0V`), for [`Kind::nonnegative`].
    zero: Option<String>,
    nonnegative: bool,
    default: Option<Req>,
}

impl Kind {
    /// A type by its Zap name; `zero` is its zero (`0V`) if it is a quantity type.
    pub fn named(ty: impl Into<String>, zero: Option<&str>) -> Kind {
        Kind {
            ty: ty.into(),
            zero: zero.map(str::to_owned),
            nonnegative: false,
            default: None,
        }
    }
    fn quantity(ty: &str, zero: &str) -> Kind {
        Kind::named(ty, Some(zero))
    }
    pub fn voltage() -> Kind {
        Kind::quantity("Voltage", "0V")
    }
    pub fn current() -> Kind {
        Kind::quantity("Current", "0A")
    }
    pub fn resistance() -> Kind {
        Kind::quantity("Resistance", "0Ohm")
    }
    pub fn capacitance() -> Kind {
        Kind::quantity("Capacitance", "0F")
    }
    pub fn inductance() -> Kind {
        Kind::quantity("Inductance", "0H")
    }
    /// Electrical power (`Wattage` in std, since `Power` is the supply interface).
    pub fn power() -> Kind {
        Kind::quantity("Wattage", "0W")
    }
    pub fn frequency() -> Kind {
        Kind::quantity("Frequency", "0Hz")
    }
    pub fn time() -> Kind {
        Kind::quantity("Time", "0s")
    }
    pub fn length() -> Kind {
        Kind::quantity("Length", "0m")
    }
    pub fn temperature() -> Kind {
        Kind::quantity("Temperature", "0K")
    }
    /// A dimensionless number (ratios, gains).
    pub fn ratio() -> Kind {
        Kind::quantity("Ratio", "0")
    }

    /// Only values `>= 0` (resistances, currents into a load): a statement `x = >= 0V` in the declaring
    /// component. No effect on a type without a zero.
    pub fn nonnegative(mut self) -> Kind {
        self.nonnegative = self.zero.is_some();
        self
    }
    /// A default value or range, which an argument replaces (origin `default`).
    pub fn defaults_to(mut self, value: impl Into<Req>) -> Kind {
        self.default = Some(value.into());
        self
    }

    pub(crate) fn has_default(&self) -> bool {
        self.default.is_some()
    }

    pub fn ty(&self) -> &str {
        &self.ty
    }

    /// `name: Type = default` for a declaration, and the statement for `nonnegative`.
    pub(crate) fn declaration(&self, name: &str) -> Result<(String, Option<String>), Misuse> {
        let mut text = format!("{name}: {}", self.ty);
        if let Some(default) = &self.default {
            text.push_str(" = ");
            text.push_str(&default.text()?);
        }
        let bound = match (&self.zero, self.nonnegative) {
            (Some(zero), true) => Some(format!("{name} = >= {zero}")),
            _ => None,
        };
        Ok((text, bound))
    }
}

/// A Zap string literal: `"…"` with `\` and `"` escaped.
pub(crate) fn string_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A requirement: a value or range and, optionally, why it is there (`because "…"`).
#[derive(Clone, Debug)]
pub struct Req {
    value: Q,
    reason: Option<String>,
}

impl Req {
    pub fn because(mut self, reason: impl Into<String>) -> Req {
        self.reason = Some(reason.into());
        self
    }
    pub fn value(&self) -> &Q {
        &self.value
    }
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
    /// The Zap expression: `10kOhm +- 1% because "…"`.
    pub(crate) fn text(&self) -> Result<String, Misuse> {
        let mut text = self.value.raw()?;
        if let Some(reason) = &self.reason {
            text.push_str(" because ");
            text.push_str(&string_literal(reason));
        }
        Ok(text)
    }
}

impl From<Q> for Req {
    fn from(value: Q) -> Req {
        Req { value, reason: None }
    }
}

/// A preference (`prefer lower`, `prefer 10kOhm`, `prefer 20mOhm .. 50mOhm`), optionally with a reason.
#[derive(Clone, Debug)]
pub struct Pref {
    form: Result<String, Misuse>,
    reason: Option<String>,
}

impl Pref {
    fn of(form: Result<String, Misuse>) -> Pref {
        Pref { form, reason: None }
    }
    /// Flat: every acceptable value is equally good.
    pub fn any() -> Pref {
        Pref::of(Ok("any".to_owned()))
    }
    pub fn lower() -> Pref {
        Pref::of(Ok("lower".to_owned()))
    }
    pub fn higher() -> Pref {
        Pref::of(Ok("higher".to_owned()))
    }
    /// A peak at `q`.
    pub fn toward(q: Q) -> Pref {
        Pref::of(q.raw())
    }
    /// A flat band: `Pref::band(mohm(20).to(mohm(50)))`.
    pub fn band(q: Q) -> Pref {
        Pref::toward(q)
    }
    pub fn because(mut self, reason: impl Into<String>) -> Pref {
        self.reason = Some(reason.into());
        self
    }
    /// `prefer … because "…"`, appended to the statement it belongs to.
    pub(crate) fn text(&self) -> Result<String, Misuse> {
        let mut text = format!("prefer {}", self.form.clone()?);
        if let Some(reason) = &self.reason {
            text.push_str(" because ");
            text.push_str(&string_literal(reason));
        }
        Ok(text)
    }
}
