use std::collections::BTreeMap;

use super::value::{mismatch, record_fields};
use super::{AbiError, Cbor, Decode, Encode};

/// A fact a module emits (spec section 8.8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    /// The name of the fact's struct, `Copper`.
    pub fact: String,
    /// The name it would have as a `let`.
    pub name: Option<String>,
    /// By name. A `Conn` is the name of a port of the module.
    pub fields: BTreeMap<String, Cbor>,
}

impl Fact {
    pub fn new(fact: impl Into<String>) -> Fact {
        Fact {
            fact: fact.into(),
            name: None,
            fields: BTreeMap::new(),
        }
    }

    pub fn named(mut self, name: impl Into<String>) -> Fact {
        self.name = Some(name.into());
        self
    }

    pub fn field(mut self, name: impl Into<String>, value: &(impl Encode + ?Sized)) -> Fact {
        self.fields.insert(name.into(), value.encode());
        self
    }
}

/// What the function of an `extern module` returns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fragment {
    /// The values of the `out`s by name.
    pub outs: BTreeMap<String, Cbor>,
    pub facts: Vec<Fact>,
}

impl Fragment {
    pub fn out(mut self, name: impl Into<String>, value: &(impl Encode + ?Sized)) -> Fragment {
        self.outs.insert(name.into(), value.encode());
        self
    }

    pub fn fact(mut self, fact: Fact) -> Fragment {
        self.facts.push(fact);
        self
    }
}

fn encode_names(names: &BTreeMap<String, Cbor>) -> Cbor {
    Cbor::map(names.iter().map(|(name, value)| (name.as_str(), value.clone())))
}

fn decode_names(item: &Cbor) -> Result<BTreeMap<String, Cbor>, AbiError> {
    let Cbor::Map(entries) = item else {
        return Err(mismatch("a map by name", item));
    };
    entries
        .iter()
        .map(|(name, value)| Ok((String::decode(name)?, value.clone())))
        .collect()
}

impl Encode for Fact {
    fn encode(&self) -> Cbor {
        Cbor::map([
            ("fact", self.fact.encode()),
            ("name", self.name.encode()),
            ("fields", encode_names(&self.fields)),
        ])
    }
}
impl Decode for Fact {
    fn decode(item: &Cbor) -> Result<Fact, AbiError> {
        let fields = record_fields(item, &["fact", "name", "fields"])?;
        Ok(Fact {
            fact: String::decode(fields[0]).map_err(|e| e.within("fact"))?,
            name: Option::decode(fields[1]).map_err(|e| e.within("name"))?,
            fields: decode_names(fields[2]).map_err(|e| e.within("fields"))?,
        })
    }
}

impl Encode for Fragment {
    fn encode(&self) -> Cbor {
        Cbor::map([("outs", encode_names(&self.outs)), ("facts", self.facts.encode())])
    }
}
impl Decode for Fragment {
    fn decode(item: &Cbor) -> Result<Fragment, AbiError> {
        let fields = record_fields(item, &["outs", "facts"])?;
        Ok(Fragment {
            outs: decode_names(fields[0]).map_err(|e| e.within("outs"))?,
            facts: Vec::decode(fields[1]).map_err(|e| e.within("facts"))?,
        })
    }
}
