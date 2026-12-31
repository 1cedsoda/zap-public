//! Tokens: 256 random bits, compared by their SHA-256 in constant time.

use std::path::Path;

use zap_base::world::ContentHash;

use crate::error::{ControlError, Result};

/// Fewer characters are no secret but a mistake.
const SHORTEST: usize = 32;

/// `N` random bytes.
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes)
        .map_err(|e| ControlError::backend(format!("the system gave no random bytes: {e}")))?;
    Ok(bytes)
}

/// A new token.
pub fn token() -> Result<String> {
    Ok(random::<32>()?.iter().map(|b| format!("{b:02x}")).collect())
}

/// A name nobody guesses, of `a-z` and `2-7`: fit for a path, a branch and a host name.
pub fn name() -> Result<String> {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let letter = |b: &u8| char::from(LETTERS.get(usize::from(b & 31)).copied().unwrap_or(b'a'));
    Ok(random::<20>()?.iter().map(letter).collect())
}

/// What is kept of a token.
#[derive(Clone, Copy, Debug)]
pub struct Hash(ContentHash);

impl Hash {
    pub fn of(token: &str) -> Hash {
        Hash(ContentHash::of(token.as_bytes()))
    }

    /// Reads what `Display` wrote.
    pub fn parse(text: &str) -> Option<Hash> {
        ContentHash::parse_hex(text).ok().map(Hash)
    }
}

impl std::fmt::Display for Hash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Every byte is compared whatever the first ones are.
impl PartialEq for Hash {
    fn eq(&self, other: &Hash) -> bool {
        let pairs = self.0.as_bytes().iter().zip(other.0.as_bytes());
        pairs.fold(0u8, |acc, (a, b)| std::hint::black_box(acc | (a ^ b))) == 0
    }
}

impl Eq for Hash {}

/// Makes a directory only this user can look into; one that is there already gets the same mode.
pub(crate) fn private_dir(path: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    let mut builder = std::fs::DirBuilder::new();
    let made = builder.recursive(true).mode(0o700).create(path);
    made.and_then(|()| std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| ControlError::at(path, e))
}
/// The one line of a secret file.
pub fn read(path: &Path) -> Result<String> {
    let text = std::fs::read_to_string(path).map_err(|e| ControlError::at(path, e))?;
    let secret = text.trim();
    if secret.len() < SHORTEST || !secret.chars().all(|c| c.is_ascii_graphic()) {
        return Err(ControlError::config(format!(
            "{} is not one line of at least {SHORTEST} printable characters",
            path.display()
        )));
    }
    Ok(secret.to_owned())
}
