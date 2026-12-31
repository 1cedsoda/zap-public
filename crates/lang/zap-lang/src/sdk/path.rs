use core::fmt;

use zap_model::{Key, Path};

use crate::sdk::SdkError;

/// A path argument: a [`Path`], or text in the form paths print (`div.r_hi.value`, `led[3].a`,
/// `ch[A].d`, `tap["mid"]`). Text that does not parse is reported when the statement is elaborated, so
/// builders can stay fluent.
#[derive(Clone, Debug)]
pub struct PathArg(Result<Path, String>);

impl PathArg {
    pub fn path(&self) -> Result<Path, SdkError> {
        match &self.0 {
            Ok(path) => Ok(path.clone()),
            Err(text) => Err(SdkError::invalid_path(text.clone())),
        }
    }
}

impl From<&str> for PathArg {
    fn from(text: &str) -> PathArg {
        PathArg(Path::parse(text).ok_or_else(|| text.to_owned()))
    }
}
impl From<String> for PathArg {
    fn from(text: String) -> PathArg {
        PathArg::from(text.as_str())
    }
}
impl From<&String> for PathArg {
    fn from(text: &String) -> PathArg {
        PathArg::from(text.as_str())
    }
}
impl From<Path> for PathArg {
    fn from(path: Path) -> PathArg {
        PathArg(Ok(path))
    }
}
impl From<&Path> for PathArg {
    fn from(path: &Path) -> PathArg {
        PathArg(Ok(path.clone()))
    }
}

impl fmt::Display for PathArg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Ok(path) => write!(f, "{path}"),
            Err(text) => f.write_str(text),
        }
    }
}

/// Parses a path (`div.r_hi`); the empty text is the root (the top component).
pub fn path(text: &str) -> Result<Path, SdkError> {
    PathArg::from(text).path()
}

/// A named key of a keyed collection: `tap["mid"]`.
pub fn key(name: impl Into<String>) -> Key {
    Key::Name(Into::<String>::into(name).into())
}

/// An enum-variant key of a keyed collection: `ch[A]`.
pub fn atom(name: impl Into<String>) -> Key {
    Key::Atom(Into::<String>::into(name).into())
}
