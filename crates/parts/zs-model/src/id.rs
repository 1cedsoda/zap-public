use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

/// A stable identity id such as `part_4x5tr0m9q2c8…`: the kind and 26 Crockford base32 characters. They are
/// the hash of the canonical key the identity was created with, so two installations that see the same part
/// mint the same id; an identity without a natural key gets a ULID. A later key change does not change the
/// id, a merge leaves the loser as a redirect, and ids of the first store (`part-000042`) stay as aliases.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(pub String);
impl Id {
    pub fn of_key(kind: EntityKind, key: &Key) -> Id {
        let text = format!("{}\0{}\0{}", kind.prefix(), key.namespace, key.value);
        let digest = Sha256::digest(text.as_bytes());
        let mut bits = [0; 16];
        bits.copy_from_slice(&digest[..16]);
        Id::of_bits(kind, u128::from_be_bytes(bits))
    }

    /// The id of an identity known by these keys: from the canonical one, a ULID when there is none.
    pub fn mint(kind: EntityKind, keys: &[Key]) -> Id {
        match Key::canonical(keys) {
            Some(key) => Id::of_key(kind, key),
            None => Id::unique(kind),
        }
    }

    pub fn unique(kind: EntityKind) -> Id {
        Id::of_bits(kind, ulid::Ulid::generate().0)
    }

    fn of_bits(kind: EntityKind, bits: u128) -> Id {
        let text = ulid::Ulid(bits).to_string().to_lowercase();
        Id(format!("{}_{text}", kind.prefix()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn kind(&self) -> Option<EntityKind> {
        let prefix = self.0.split(['_', '-']).next()?;
        EntityKind::ALL.into_iter().find(|k| k.prefix() == prefix)
    }

    /// Whether the text has the shape of an id, today's or the first store's.
    pub fn is_well_formed(&self) -> bool {
        self.kind().is_some()
            && match (self.0.split_once('_'), self.0.split_once('-')) {
                (Some((_, code)), _) => ulid::Ulid::from_string(code).is_ok(),
                (_, Some((_, n))) => !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()),
                _ => false,
            }
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What an identity is. Parts are manufacturer part numbers (or a member of a series grammar); orderables
/// are what a distributor sells under its own code; packages are physical outlines shared by many parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Manufacturer,
    Series,
    Part,
    Orderable,
    Package,
    Document,
    Symbol,
}

impl EntityKind {
    pub const ALL: [EntityKind; 7] = [
        EntityKind::Manufacturer,
        EntityKind::Series,
        EntityKind::Part,
        EntityKind::Orderable,
        EntityKind::Package,
        EntityKind::Document,
        EntityKind::Symbol,
    ];
    pub fn prefix(self) -> &'static str {
        match self {
            EntityKind::Manufacturer => "mfr",
            EntityKind::Series => "series",
            EntityKind::Part => "part",
            EntityKind::Orderable => "ord",
            EntityKind::Package => "pkg",
            EntityKind::Document => "doc",
            EntityKind::Symbol => "sym",
        }
    }
}

/// A key under which a source or a rule names an identity: `("lcsc", "C51118")`,
/// `("mpn", "DIODES/AP2112K-3.3TRG1")`, `("kicad.symbol", "Regulator_Linear:AP2112K-3.3")`. Keys are
/// normalized before they are stored (`zs-identity`), so lookups compare text.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Key {
    pub namespace: String,
    pub value: String,
}

impl Key {
    pub fn new(namespace: impl Into<String>, value: impl Into<String>) -> Key {
        Key {
            namespace: namespace.into(),
            value: value.into(),
        }
    }

    /// The key an id is minted from. Sources list keys in any order and add their own, so the choice goes by
    /// namespace: the keys several sources share first, then the smallest.
    pub fn canonical(keys: &[Key]) -> Option<&Key> {
        const SHARED: [&str; 4] = ["mpn", "outline", "package", "manufacturer"];
        keys.iter().min_by_key(|k| {
            let rank = SHARED
                .iter()
                .position(|n| *n == k.namespace)
                .unwrap_or(SHARED.len());
            (rank, *k)
        })
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.value)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum IdentityStatus {
    Active,
    /// Merged into another identity; reads follow the redirect.
    Redirect {
        to: Id,
    },
    /// Split into several; the old id stays readable as history.
    Split {
        into: Vec<Id>,
    },
}

/// An identity: extensional (a concrete part number, code or package) or intensional (a series whose
/// members are given by a grammar in its `grammar` claim).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    pub id: Id,
    pub kind: EntityKind,
    pub label: String,
    pub keys: Vec<Key>,
    pub status: IdentityStatus,
    /// Identities this one belongs to, such as the part of an orderable or the series of a part.
    pub parents: Vec<Id>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_follow_the_shared_key_and_not_the_order_of_keys() {
        let mpn = Key::new("mpn", "diodes/AP2112K-3.3TRG1");
        let kicad = Key::new("kicad.symbol", "Regulator_Linear:AP2112K-3.3");
        let a = Id::mint(EntityKind::Part, &[mpn.clone(), kicad.clone()]);
        let b = Id::mint(EntityKind::Part, &[kicad, mpn]);
        assert_eq!(a, b);
        assert_eq!(a.0.len(), "part_".len() + 26);
        assert_eq!(a.kind(), Some(EntityKind::Part));
        assert!(a.is_well_formed());
        assert_ne!(Id::mint(EntityKind::Part, &[]), Id::mint(EntityKind::Part, &[]));
    }

    #[test]
    fn ids_of_the_first_store_are_still_ids() {
        assert!(Id("part-000660".into()).is_well_formed());
        assert!(!Id("part-0006x0".into()).is_well_formed());
        assert!(!Id("AP2112K-3.3TRG1".into()).is_well_formed());
        assert!(!Id("part_short".into()).is_well_formed());
    }
}
