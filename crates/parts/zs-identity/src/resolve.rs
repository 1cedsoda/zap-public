use crate::normalize::{base_mpn, manufacturer_slug, mpn};
use zs_model::{Id, Key};
use zs_store::{Reads, Store};

/// The golden key of a part: manufacturer slug and normalized MPN.
pub fn mpn_key(manufacturer: &str, number: &str) -> Key {
    Key::new(
        "mpn",
        format!("{}/{}", manufacturer_slug(manufacturer), mpn(number)),
    )
}

#[derive(Clone, Debug, PartialEq)]
pub enum Resolution {
    /// One of the keys is known.
    Known(Id),
    /// Nothing known; create an identity. `candidates` are near misses to record for review.
    New {
        candidates: Vec<(Id, f32, String, String)>,
    },
}

fn split_key(k: &Key) -> Option<(&str, &str)> {
    if k.namespace != "mpn" {
        return None;
    }
    k.value.split_once('/')
}

/// Resolves keys against the store. Every step is a lookup by key, so it costs the same in a large store.
/// Packages and orderables resolve by exact key; only part numbers have near misses.
pub fn resolve(p: &Store, keys: &[Key]) -> zs_store::Result<Resolution> {
    for k in keys {
        if let Some(id) = p.lookup(k) {
            return Ok(Resolution::Known(id));
        }
    }
    let mut candidates: Vec<(Id, f32, String, String)> = Vec::new();
    for k in keys {
        let Some((maker, number)) = split_key(k) else {
            continue;
        };
        for (key, id) in p.facts().named("mpn", number)? {
            if let Some((other, n)) = split_key(&key)
                && n == number
                && other != maker
            {
                candidates.push((
                    id,
                    0.5,
                    format!("same number {number} from {other} and {maker}"),
                    "review".to_owned(),
                ));
            }
        }
        // Suffixes are cut from the end, so every number with this base starts with it.
        let base = base_mpn(number);
        for (key, id) in p.keys("mpn", &format!("{maker}/{base}")) {
            let same_base = split_key(&key).is_some_and(|(_, n)| base_mpn(n) == base);
            if same_base && !candidates.iter().any(|c| c.0 == id) {
                candidates.push((
                    id,
                    0.7,
                    format!("{number} differs from a known number of {maker} only by a packaging suffix"),
                    "review".to_owned(),
                ));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    candidates.dedup_by(|a, b| a.0 == b.0);
    Ok(Resolution::New { candidates })
}
