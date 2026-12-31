use super::{AbiError, Cbor, Int};
use crate::num::{Bound, Interval, Limits, Nm, Point2, Rational};

/// A type with an encoding of spec section 6.7.
pub trait Encode {
    fn encode(&self) -> Cbor;
}

/// The reverse of [`Encode`]. A value whose encoding differs from `item` is [`AbiError::mismatch`], so what was read
/// is written back as the same bytes.
pub trait Decode: Sized {
    fn decode(item: &Cbor) -> Result<Self, AbiError>;
}

/// `item` is not `expected`.
pub(super) fn mismatch(expected: &'static str, item: &Cbor) -> AbiError {
    AbiError::mismatch(String::new(), expected, item.what())
}

impl Encode for Cbor {
    fn encode(&self) -> Cbor {
        self.clone()
    }
}
impl Decode for Cbor {
    fn decode(item: &Cbor) -> Result<Cbor, AbiError> {
        Ok(item.clone())
    }
}

impl<T: Encode + ?Sized> Encode for &T {
    fn encode(&self) -> Cbor {
        (**self).encode()
    }
}

impl Encode for bool {
    fn encode(&self) -> Cbor {
        Cbor::Bool(*self)
    }
}
impl Decode for bool {
    fn decode(item: &Cbor) -> Result<bool, AbiError> {
        match item {
            Cbor::Bool(b) => Ok(*b),
            _ => Err(mismatch("a Bool", item)),
        }
    }
}

impl Encode for Int {
    fn encode(&self) -> Cbor {
        Cbor::Int(self.clone())
    }
}
impl Decode for Int {
    fn decode(item: &Cbor) -> Result<Int, AbiError> {
        match item {
            Cbor::Int(n) => Ok(n.clone()),
            _ => Err(mismatch("an Int", item)),
        }
    }
}

macro_rules! whole {
    ($($type:ty),*) => {$(
        impl Encode for $type {
            fn encode(&self) -> Cbor {
                Cbor::Int(Int::from(i128::from(*self)))
            }
        }
        impl Decode for $type {
            fn decode(item: &Cbor) -> Result<$type, AbiError> {
                match item {
                    Cbor::Int(n) => n.to_i128().and_then(|n| <$type>::try_from(n).ok()),
                    _ => None,
                }
                .ok_or_else(|| mismatch(concat!("an Int that fits ", stringify!($type)), item))
            }
        }
    )*};
}
whole!(i32, i64, u32, u64);

impl Encode for str {
    fn encode(&self) -> Cbor {
        Cbor::text(self)
    }
}
impl Encode for String {
    fn encode(&self) -> Cbor {
        Cbor::text(self.as_str())
    }
}
impl Decode for String {
    fn decode(item: &Cbor) -> Result<String, AbiError> {
        match item {
            Cbor::Text(text) => Ok(text.clone()),
            _ => Err(mismatch("a text", item)),
        }
    }
}

impl<T: Encode> Encode for Option<T> {
    fn encode(&self) -> Cbor {
        self.as_ref().map_or(Cbor::Null, Encode::encode)
    }
}
impl<T: Decode> Decode for Option<T> {
    fn decode(item: &Cbor) -> Result<Option<T>, AbiError> {
        match item {
            Cbor::Null => Ok(None),
            _ => T::decode(item).map(Some),
        }
    }
}

impl<T: Encode> Encode for [T] {
    fn encode(&self) -> Cbor {
        Cbor::Array(self.iter().map(Encode::encode).collect())
    }
}
/// Also a keyed collection, as the vector of its `(key, value)` pairs in key order.
impl<T: Encode> Encode for Vec<T> {
    fn encode(&self) -> Cbor {
        self.as_slice().encode()
    }
}
impl<T: Decode> Decode for Vec<T> {
    fn decode(item: &Cbor) -> Result<Vec<T>, AbiError> {
        let Cbor::Array(items) = item else {
            return Err(mismatch("an array", item));
        };
        items
            .iter()
            .enumerate()
            .map(|(i, item)| T::decode(item).map_err(|e| e.within(&i.to_string())))
            .collect()
    }
}

macro_rules! tuple {
    ($what:literal, $($name:ident $index:tt),*) => {
        impl<$($name: Encode),*> Encode for ($($name,)*) {
            fn encode(&self) -> Cbor {
                Cbor::Array(vec![$(self.$index.encode()),*])
            }
        }
        impl<$($name: Decode),*> Decode for ($($name,)*) {
            fn decode(item: &Cbor) -> Result<Self, AbiError> {
                const LEN: usize = [$($index),*].len();
                match item {
                    Cbor::Array(items) if items.len() == LEN => Ok((
                        $($name::decode(&items[$index]).map_err(|e| e.within(stringify!($index)))?,)*
                    )),
                    _ => Err(mismatch($what, item)),
                }
            }
        }
    };
}
tuple!("an array of two", A 0, B 1);
tuple!("an array of three", A 0, B 1, C 2);
tuple!("an array of four", A 0, B 1, C 2, D 3);

impl Encode for Nm {
    fn encode(&self) -> Cbor {
        self.0.encode()
    }
}
/// A coordinate. A `Length` is a [`Quantity`] in metres.
impl Decode for Nm {
    fn decode(item: &Cbor) -> Result<Nm, AbiError> {
        i64::decode(item).map(Nm)
    }
}

impl Encode for Point2 {
    fn encode(&self) -> Cbor {
        (self.x, self.y).encode()
    }
}
impl Decode for Point2 {
    fn decode(item: &Cbor) -> Result<Point2, AbiError> {
        <(Nm, Nm)>::decode(item).map(|(x, y)| Point2::new(x, y))
    }
}

impl Encode for Bound {
    fn encode(&self) -> Cbor {
        match self {
            Bound::Exact(r) => Cbor::Rational(r.numerator().into(), r.denominator().into()),
            Bound::Approx(interval) => {
                Cbor::Array(vec![Cbor::Float(interval.lo()), Cbor::Float(interval.hi())])
            }
        }
    }
}
impl Decode for Bound {
    fn decode(item: &Cbor) -> Result<Bound, AbiError> {
        let bound = match item {
            Cbor::Rational(num, den) => num
                .to_i128()
                .zip(den.to_i128())
                .and_then(|(num, den)| Rational::new(num, den))
                .map(Bound::Exact),
            Cbor::Array(ends) => match ends.as_slice() {
                [Cbor::Float(lo), Cbor::Float(hi)] => Some(Interval::new(*lo, *hi))
                    .filter(|i| !i.is_empty())
                    .map(Bound::approx),
                _ => None,
            },
            _ => None,
        };
        // Not in lowest terms, or a single float written as an interval.
        bound.filter(|bound| bound.encode() == *item).ok_or_else(|| {
            mismatch(
                "a number: tag 30 in lowest terms with 128 bits, or two floats",
                item,
            )
        })
    }
}

/// A quantity in coherent units (metres, hertz, ..): a set of numbers with an optional nominal (spec section 5.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quantity {
    set: Vec<Limits>,
    nominal: Option<Bound>,
}

impl Quantity {
    /// The union of `set`.
    pub fn new(set: impl IntoIterator<Item = Limits>, nominal: Option<Bound>) -> Quantity {
        Quantity {
            set: Limits::disjoint(set),
            nominal,
        }
    }

    /// One number, which is its own nominal.
    pub fn point(value: impl Into<Bound>) -> Quantity {
        let value = value.into();
        Quantity::new([Limits::point(value)], Some(value))
    }

    /// Disjoint, in ascending order.
    pub fn set(&self) -> &[Limits] {
        &self.set
    }

    pub fn nominal(&self) -> Option<Bound> {
        self.nominal
    }

    /// The nominal, or the only number of the set.
    pub fn value(&self) -> Option<Bound> {
        self.nominal.or_else(|| match self.set.as_slice() {
            [one] => one.point_value(),
            _ => None,
        })
    }
}

impl Encode for Quantity {
    fn encode(&self) -> Cbor {
        let set = Cbor::Array(
            self.set
                .iter()
                .map(|part| (part.lower(), part.upper()).encode())
                .collect(),
        );
        match self.nominal {
            Some(nominal) => Cbor::map([("set", set), ("nominal", nominal.encode())]),
            None => set,
        }
    }
}
impl Decode for Quantity {
    fn decode(item: &Cbor) -> Result<Quantity, AbiError> {
        let (set, nominal) = match item {
            Cbor::Map(_) => {
                let fields = record_fields(item, &["set", "nominal"])?;
                let nominal = Bound::decode(fields[1]).map_err(|e| e.within("nominal"))?;
                (fields[0], Some(nominal))
            }
            _ => (item, None),
        };
        let parts = Vec::<(Option<Bound>, Option<Bound>)>::decode(set)?;
        let quantity = Quantity::new(parts.into_iter().map(|(lo, hi)| Limits::between(lo, hi)), nominal);
        if quantity.encode() == *item {
            Ok(quantity)
        } else {
            Err(mismatch("disjoint intervals in ascending order", item))
        }
    }
}

/// The values of a struct or a parameter map in the order of `names`. Every name must be there and no other.
pub fn record_fields<'a>(item: &'a Cbor, names: &[&str]) -> Result<Vec<&'a Cbor>, AbiError> {
    let Cbor::Map(entries) = item else {
        return Err(mismatch("a map by name", item));
    };
    let mut found = vec![None; names.len()];
    for (key, value) in entries {
        let Cbor::Text(key) = key else {
            return Err(mismatch("a map with texts as keys", key));
        };
        match names.iter().position(|name| name == key) {
            Some(i) => found[i] = Some(value),
            None => return Err(AbiError::mismatch(key.clone(), "no such name", value.what())),
        }
    }
    found
        .into_iter()
        .zip(names)
        .map(|(value, name)| value.ok_or_else(|| AbiError::mismatch((*name).to_owned(), "a value", "none")))
        .collect()
}

/// A variant of an enum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub name: String,
    pub data: VariantData,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VariantData {
    None,
    /// A map by name; [`record_fields`] reads it.
    Named(Cbor),
    Positional(Vec<Cbor>),
}

impl Encode for Variant {
    fn encode(&self) -> Cbor {
        let data = match &self.data {
            VariantData::None => return self.name.encode(),
            VariantData::Named(fields) => fields.clone(),
            VariantData::Positional(items) => Cbor::Array(items.clone()),
        };
        Cbor::map([(self.name.as_str(), data)])
    }
}
impl Decode for Variant {
    fn decode(item: &Cbor) -> Result<Variant, AbiError> {
        let (name, data) = match item {
            Cbor::Text(name) => (name, VariantData::None),
            Cbor::Map(entries) => match entries.as_slice() {
                [(Cbor::Text(name), fields @ Cbor::Map(_))] => (name, VariantData::Named(fields.clone())),
                [(Cbor::Text(name), Cbor::Array(items))] => (name, VariantData::Positional(items.clone())),
                _ => return Err(mismatch("a variant with its data", item)),
            },
            _ => return Err(mismatch("a variant", item)),
        };
        Ok(Variant {
            name: name.clone(),
            data,
        })
    }
}
