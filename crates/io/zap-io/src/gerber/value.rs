//! Parameters of a part as text: the value as written, or for a quantity parameter the field it became,
//! narrowed so far, printed around its nominal (`330Ω .. 360Ω` around `340Ω` prints as a tolerance).

use zap_base::num::Bound;
use zap_base::units::{DisplayOptions, Quantity, UnitTable, format_range};
use zap_model::{Design, Path, Value};

/// A quantity parameter: its range and the nominal stated for it, if any.
#[derive(Clone, Copy, Debug)]
pub struct Resolved {
    pub range: Quantity,
    pub nominal: Option<Quantity>,
}

impl Resolved {
    /// The text of the range around its nominal.
    pub fn text(&self, options: &DisplayOptions) -> String {
        quantity_text(&self.range, self.nominal.as_ref(), options)
    }

    /// The lower bound, the upper bound and the nominal, each as one value; an unbounded end is `None`.
    pub fn bounds(&self, options: &DisplayOptions) -> (Option<String>, Option<String>, Option<String>) {
        let point = |b: Bound| quantity_text(&Quantity::new(self.range.dim, b), None, options);
        let nominal = self.nominal.map(|n| quantity_text(&n, None, options));
        (
            self.range.si.lower().map(point),
            self.range.si.upper().map(point),
            nominal,
        )
    }
}

/// The parameter `name` of the instance at `path` as a quantity, if it is one with a single range.
pub fn resolved(design: &Design, path: &Path, name: &str) -> Option<Resolved> {
    let instance = design.instance(path)?;
    match instance.params.get(name) {
        Some(value @ (Value::Quantity(_) | Value::Range(_))) => {
            let nominal = match value {
                Value::Range(range) => range.nominal().and_then(|n| match n {
                    Value::Quantity(q) => Some(**q),
                    _ => None,
                }),
                _ => None,
            };
            let set = value.to_set()?;
            let (dim, si) = set.dim().zip(single(set.parts()))?;
            Some(Resolved {
                range: Quantity { dim, si },
                nominal,
            })
        }
        Some(_) => None,
        // A quantity parameter is a field of the instance (elaboration records only discrete ones as values).
        None => {
            let field = path.child(name);
            let set = design.field(&field)?.value();
            let (dim, si) = set.dim().zip(single(set.parts()))?;
            Some(Resolved {
                range: Quantity { dim, si },
                nominal: design.nominal(&field).map(|n| Quantity::new(dim, n)),
            })
        }
    }
}

/// The parameter `name` of the instance at `path` as text: its value as written (strings without quotes),
/// or for a quantity the range around its nominal in declared units.
pub fn param_text(design: &Design, path: &Path, name: &str, options: &DisplayOptions) -> Option<String> {
    let instance = design.instance(path)?;
    if let Some(resolved) = resolved(design, path, name) {
        return Some(resolved.text(options));
    }
    match instance.params.get(name) {
        Some(value) => Some(value_text(value)),
        None => design.field(&path.child(name)).map(|f| f.value().to_string()),
    }
}

/// A non-quantity parameter value in its plain form, strings without their quotes.
pub fn value_text(value: &Value) -> String {
    match value {
        Value::Str(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The one part of a set: a union (`3.3V | 5V`) has no single quantity and keeps its plain form.
fn single<T: Copy>(parts: Option<Vec<T>>) -> Option<T> {
    match parts?.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

fn quantity_text(quantity: &Quantity, nominal: Option<&Quantity>, options: &DisplayOptions) -> String {
    format_range(quantity, nominal, &UnitTable::standard(), None, options)
}
