//! Values as the ABI writes them, by their type in the signature: the type tells a point from two lengths in a row, and a
//! length from a number.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::abi::{self, AbiError, Cbor, Decode, Encode, Variant, VariantData, record_fields};
use zap_base::num::Point2;
use zap_geom::value::{Curve, Region, Solid};

use super::super::super::check::substitute;
use super::super::super::program::{DefId, Space};
use super::super::super::sig::ParamSig;
use super::super::super::ty::{Dim, Key as TyKey, Ty};
use super::super::codes;
use super::super::geometry::{point_of, point_value};
use super::super::path::Key;
use super::super::quantity::Quantity;
use super::super::value::{Geometry, Struct, Value};
use super::super::world::World;
use super::Stop;

pub(in super::super) struct Converter<'w, 'a> {
    w: &'w World<'a>,
    length: Option<Dim>,
}

fn mismatch(expected: &'static str, item: &Cbor) -> AbiError {
    AbiError::mismatch(String::new(), expected, item.what())
}

/// The type of a field with the type arguments in place of the type parameters.
fn typed(ty: &Ty, generics: &[String], args: &[Ty]) -> Ty {
    if generics.is_empty() {
        return ty.clone();
    }
    substitute(ty, &generics.iter().cloned().zip(args.iter().cloned()).collect())
}

impl<'w, 'a> Converter<'w, 'a> {
    pub(in super::super) fn new(w: &'w World<'a>) -> Converter<'w, 'a> {
        let length = w.program.std_def("units", Space::Dim, "Length").map(Dim::base);
        Converter { w, length }
    }

    fn is_point(&self, items: &[Ty]) -> bool {
        let length = |t: &Ty| matches!(t, Ty::Quantity(dim) if Some(dim) == self.length.as_ref());
        items.len() == 2 && items.iter().all(length)
    }

    // ---- to the module ------------------------------------------------------------------------------------------------

    /// The map of the parameters by name.
    pub(in super::super) fn arguments(
        &self,
        params: &[ParamSig],
        args: &[(Arc<str>, Value)],
    ) -> Result<Cbor, Stop> {
        let mut out = Vec::with_capacity(params.len());
        for param in params {
            let name = param.name.as_deref().unwrap_or("");
            let value = args.iter().find(|(n, _)| **n == *name).map(|(_, v)| v);
            let value = value.ok_or(Stop::Broken)?;
            let item = self.encode(&param.ty, value).map_err(|stop| match stop {
                Stop::Refused(mut refused) => {
                    refused.message = format!("`{name}`: {}", refused.message);
                    Stop::Refused(refused)
                }
                stop => stop,
            })?;
            out.push((name, item));
        }
        Ok(Cbor::map(out))
    }

    fn encode(&self, ty: &Ty, value: &Value) -> Result<Cbor, Stop> {
        let value = value.plain();
        match value {
            Value::Error => return Err(Stop::Broken),
            Value::Later(_) | Value::Kernel(_) | Value::Cond(_) => return Err(Stop::Later),
            _ => {}
        }
        let all = |ty: &Ty, items: &[Value]| -> Result<Cbor, Stop> {
            let items = items.iter().map(|v| self.encode(ty, v));
            Ok(Cbor::Array(items.collect::<Result<_, _>>()?))
        };
        Ok(match (ty, value) {
            (Ty::Option(_), Value::None) => Cbor::Null,
            (Ty::Option(of), Value::Some(v)) => self.encode(of, v)?,
            (Ty::Option(of) | Ty::Choice(of) | Ty::Prefer(of), v) if !matches!(v, Value::Choice(_)) => {
                self.encode(of, v)?
            }
            (Ty::Bool, Value::Bool(b)) => b.encode(),
            (Ty::Int, Value::Int(i)) => i.encode(),
            (Ty::String, Value::Str(s)) | (Ty::Date, Value::Date(s)) => s.encode(),
            (Ty::Quantity(_), Value::Int(i)) => abi::Quantity::point(*i).encode(),
            (Ty::Quantity(_), Value::Quantity(q)) => quantity(q),
            (Ty::Quantity(_), Value::Sym(s)) => quantity(&s.known().ok_or(Stop::Later)?),
            (Ty::Curve, Value::Geometry(g)) => match &**g {
                Geometry::Curve(c) => abi::Curve::from(c).encode(),
                _ => return Err(Stop::Broken),
            },
            (Ty::Region, Value::Geometry(g)) => match &**g {
                Geometry::Region(r) => abi::Region::from(r).encode(),
                _ => return Err(Stop::Broken),
            },
            (Ty::Solid, Value::Geometry(g)) => match &**g {
                Geometry::Solid(s) => abi::Solid::try_from(s)
                    .map_err(|e| Stop::refused(codes::WASM_ERROR, e.description()))?
                    .encode(),
                _ => return Err(Stop::Broken),
            },
            (Ty::Tuple(types), Value::Tuple(items)) if types.len() == items.len() => {
                if self.is_point(types) {
                    return encode_point(items);
                }
                let items = types.iter().zip(items.iter()).map(|(t, v)| self.encode(t, v));
                Cbor::Array(items.collect::<Result<_, _>>()?)
            }
            (Ty::List(of), Value::List(items)) => all(of, items)?,
            (Ty::Map(_, of), Value::Map(entries)) => {
                let mut entries: Vec<&(Key, Value)> = entries.iter().collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                let pairs = entries
                    .into_iter()
                    .map(|(k, v)| Ok(Cbor::Array(vec![self.encode_key(k), self.encode(of, v)?])));
                Cbor::Array(pairs.collect::<Result<_, Stop>>()?)
            }
            (Ty::Struct(def, args), Value::Struct(s)) => {
                let sig = self.w.signatures.structs.get(def).ok_or(Stop::Broken)?;
                let mut fields = Vec::with_capacity(sig.fields.len());
                for field in &sig.fields {
                    let name = field.name.as_deref().unwrap_or("");
                    let value = s.field(name).ok_or(Stop::Broken)?;
                    fields.push((name, self.encode(&typed(&field.ty, &sig.generics, args), value)?));
                }
                Cbor::map(fields)
            }
            (Ty::Enum(def, args), Value::Variant { index, data, .. }) => {
                let (generics, variants) = self.w.signatures.enums.get(def).ok_or(Stop::Broken)?;
                let sig = variants.get(*index as usize).ok_or(Stop::Broken)?;
                let mut items = Vec::with_capacity(data.len());
                for (param, (_, value)) in sig.data.iter().zip(data.iter()) {
                    items.push(self.encode(&typed(&param.ty, generics, args), value)?);
                }
                let data = match named(&sig.data) {
                    _ if sig.data.is_empty() => VariantData::None,
                    Some(names) => VariantData::Named(Cbor::map(names.into_iter().zip(items))),
                    None => VariantData::Positional(items),
                };
                let name = sig.name.clone();
                Variant { name, data }.encode()
            }
            (_, Value::Choice(_)) => {
                let message = "several alternatives are left to selection; a module takes one value";
                return Err(Stop::refused(codes::WASM_ERROR, message));
            }
            _ => {
                let message = format!(
                    "a value of the type {} cannot be given to a module",
                    ty.show(self.w.program)
                );
                return Err(Stop::refused(codes::WASM_ERROR, message));
            }
        })
    }

    fn encode_key(&self, key: &Key) -> Cbor {
        match key {
            Key::Int(i) => i.encode(),
            Key::Name(name) | Key::Variant(_, name) => name.encode(),
            Key::Tuple(keys) => Cbor::Array(keys.iter().map(|k| self.encode_key(k)).collect()),
        }
    }

    // ---- from the module ----------------------------------------------------------------------------------------------

    pub(in super::super) fn decode(&self, ty: &Ty, item: &Cbor) -> Result<Value, AbiError> {
        self.decode_with(ty, item, &mut |_| None)
    }

    /// `port` finds the point that a name stands for.
    pub(in super::super) fn decode_with(
        &self,
        ty: &Ty,
        item: &Cbor,
        port: &mut dyn FnMut(&str) -> Option<Value>,
    ) -> Result<Value, AbiError> {
        let geometry = |g: Geometry| Value::Geometry(Arc::new(g));
        let shape = |expected| AbiError::mismatch(String::new(), expected, "another one");
        Ok(match ty {
            Ty::Option(of) => match item {
                Cbor::Null => Value::None,
                item => Value::Some(Arc::new(self.decode_with(of, item, port)?)),
            },
            Ty::Choice(of) | Ty::Prefer(of) => self.decode_with(of, item, port)?,
            Ty::Bool => Value::Bool(bool::decode(item)?),
            Ty::Int => Value::Int(i64::decode(item)?),
            Ty::String => Value::text(String::decode(item)?),
            Ty::Date => Value::Date(String::decode(item)?.into()),
            Ty::Quantity(_) => {
                let q = abi::Quantity::decode(item)?;
                Quantity::of(q.set().iter().copied())
                    .with_nominal(q.nominal())
                    .into()
            }
            Ty::Curve => {
                let curve = Curve::try_from(&abi::Curve::decode(item)?);
                geometry(Geometry::Curve(curve.map_err(|_| shape("a valid curve"))?))
            }
            Ty::Region => {
                let region = Region::try_from(&abi::Region::decode(item)?);
                geometry(Geometry::Region(region.map_err(|_| shape("a valid region"))?))
            }
            Ty::Solid => {
                let solid = Solid::try_from(&abi::Solid::decode(item)?);
                geometry(Geometry::Solid(solid.map_err(|_| shape("a valid solid"))?))
            }
            Ty::Tuple(types) if self.is_point(types) => point_value(Point2::decode(item)?),
            Ty::Tuple(types) => {
                let Cbor::Array(items) = item else {
                    return Err(mismatch("an array", item));
                };
                if items.len() != types.len() {
                    return Err(mismatch("an array of another length", item));
                }
                let items = types.iter().zip(items).enumerate();
                let items = items.map(|(i, (t, item))| {
                    self.decode_with(t, item, port)
                        .map_err(|e| e.within(&i.to_string()))
                });
                Value::Tuple(items.collect::<Result<_, _>>()?)
            }
            Ty::List(of) | Ty::Set(of) => {
                let Cbor::Array(items) = item else {
                    return Err(mismatch("an array", item));
                };
                let items = items.iter().enumerate().map(|(i, item)| {
                    self.decode_with(of, item, port)
                        .map_err(|e| e.within(&i.to_string()))
                });
                Value::List(items.collect::<Result<_, _>>()?)
            }
            Ty::Map(key, of) => self.decode_map(key, of, item, port)?,
            Ty::Struct(def, args) => {
                let Some(sig) = self.w.signatures.structs.get(def) else {
                    return Err(mismatch("a struct without an error", item));
                };
                let names: Vec<&str> = sig
                    .fields
                    .iter()
                    .map(|f| f.name.as_deref().unwrap_or(""))
                    .collect();
                let items = record_fields(item, &names)?;
                let mut fields = Vec::with_capacity(names.len());
                for (field, item) in sig.fields.iter().zip(items) {
                    let name = field.name.as_deref().unwrap_or("");
                    let ty = typed(&field.ty, &sig.generics, args);
                    let value = self.decode_with(&ty, item, port).map_err(|e| e.within(name))?;
                    fields.push((Arc::from(name), value));
                }
                Value::Struct(Arc::new(Struct {
                    def: *def,
                    fields,
                    site: None,
                    call: None,
                }))
            }
            Ty::Enum(def, args) => self.decode_variant(*def, args, item, port)?,
            Ty::Conn | Ty::Net(_) | Ty::Pin | Ty::Subject => {
                let name = String::decode(item)?;
                port(&name).ok_or_else(|| mismatch("the name of a port", item))?
            }
            _ => return Err(mismatch("a type that a module can return", item)),
        })
    }

    fn decode_map(
        &self,
        key: &TyKey,
        of: &Ty,
        item: &Cbor,
        port: &mut dyn FnMut(&str) -> Option<Value>,
    ) -> Result<Value, AbiError> {
        let mut entries: BTreeMap<Key, Value> = BTreeMap::new();
        for (i, pair) in Vec::<(Cbor, Cbor)>::decode(item)?.iter().enumerate() {
            let at = i.to_string();
            let found = self.decode_key(key, &pair.0).map_err(|e| e.within(&at))?;
            if entries.last_key_value().is_some_and(|(last, _)| *last >= found) {
                return Err(mismatch("keys in ascending order", &pair.0).within(&at));
            }
            let value = self.decode_with(of, &pair.1, port).map_err(|e| e.within(&at))?;
            entries.insert(found, value);
        }
        Ok(Value::Map(entries.into_iter().collect()))
    }

    fn decode_key(&self, key: &TyKey, item: &Cbor) -> Result<Key, AbiError> {
        let of = match key {
            TyKey::Of(ty) => ty,
            TyKey::Names(names) => {
                let name = String::decode(item)?;
                return if names.contains(&name) {
                    Ok(Key::Name(name.into()))
                } else {
                    Err(mismatch("a key of the collection", item))
                };
            }
        };
        let value = self.decode(of, item)?;
        self.w.key(&value).ok_or_else(|| mismatch("a key", item))
    }

    fn decode_variant(
        &self,
        def: DefId,
        args: &[Ty],
        item: &Cbor,
        port: &mut dyn FnMut(&str) -> Option<Value>,
    ) -> Result<Value, AbiError> {
        let Variant { name, data } = Variant::decode(item)?;
        let found = self
            .w
            .signatures
            .enums
            .get(&def)
            .and_then(|(generics, variants)| {
                let index = variants.iter().position(|v| v.name == name)?;
                Some((generics, index, variants.get(index)?))
            });
        let Some((generics, index, sig)) = found else {
            return Err(mismatch("a variant of the enum", item));
        };
        let items: Vec<Cbor> = match (named(&sig.data), &data) {
            (_, VariantData::None) if sig.data.is_empty() => Vec::new(),
            (Some(names), VariantData::Named(fields)) => {
                record_fields(fields, &names)?.into_iter().cloned().collect()
            }
            (None, VariantData::Positional(items)) if items.len() == sig.data.len() => items.clone(),
            _ => return Err(mismatch("the data of the variant", item)),
        };
        let mut out = Vec::with_capacity(items.len());
        for (param, item) in sig.data.iter().zip(&items) {
            let ty = typed(&param.ty, generics, args);
            let value = self.decode_with(&ty, item, port).map_err(|e| e.within(&name))?;
            out.push((param.name.as_deref().map(Arc::from), value));
        }
        Ok(Value::Variant {
            def,
            index: u32::try_from(index).unwrap_or(u32::MAX),
            data: out.into(),
        })
    }
}

fn encode_point(items: &[Value]) -> Result<Cbor, Stop> {
    let known = items.iter().map(|v| match v.plain() {
        Value::Sym(s) => s.known().map(Value::from).ok_or(Stop::Later),
        Value::Later(_) | Value::Kernel(_) => Err(Stop::Later),
        Value::Error => Err(Stop::Broken),
        v => Ok(v.clone()),
    });
    let known = Value::Tuple(known.collect::<Result<_, _>>()?);
    point_of(&known).map(|p| p.encode()).ok_or_else(|| {
        let message = "the coordinates of a point must be single values";
        Stop::refused(codes::WASM_ERROR, message)
    })
}
fn quantity(q: &Quantity) -> Cbor {
    abi::Quantity::new(q.parts().iter().copied(), q.nominal).encode()
}

/// The names of the data of a variant, if it has names.
fn named(data: &[ParamSig]) -> Option<Vec<&str>> {
    data.iter()
        .map(|p| p.name.as_deref())
        .collect::<Option<Vec<_>>>()
        .filter(|names| !names.is_empty())
}
