//! Data files (TOML, JSON, YAML, CSV) as the editor shows them: read into one [`Data`] model for trees, tables and
//! forms, and changed in place ([`set`], [`remove`]) so that a change is a small text edit ([`change`]) that keeps
//! the comments and the layout of the rest.
//!
//! - [`schema`]: the part of JSON Schema a form needs; [`form`]: the rows of a form for a schema and a file.
//! - [`tables`]: the lock file and supply snapshots as tables; [`csv`].
//!
//! The formats of the lock and the snapshots are read by their keys, not through the types that write them:
//! those are compiler crates, which the browser's bundle leaves out.

pub mod csv;
pub mod form;
mod json;
pub mod schema;
pub mod tables;
mod toml;
mod yaml;

#[cfg(test)]
mod tests;

use zap_base::files::FileKind;
use zap_protocol::TextRange;

/// A format of a data file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Toml,
    Json,
    /// Read, never written.
    Yaml,
}

impl Format {
    /// The format files of `kind` are written in, if they are data.
    pub fn of(kind: FileKind) -> Option<Format> {
        match kind {
            FileKind::Manifest | FileKind::Lock | FileKind::Toml => Some(Format::Toml),
            FileKind::Supply | FileKind::Json => Some(Format::Json),
            FileKind::Yaml => Some(Format::Yaml),
            _ => None,
        }
    }
}

/// A value of a data file. Tables keep the order of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    Null,
    Bool(bool),
    /// As written.
    Number(String),
    Text(String),
    /// A date or time of TOML, as written.
    Date(String),
    List(Vec<Data>),
    Table(Vec<(String, Data)>),
}

impl Data {
    /// The value of `key` in a table.
    pub fn get(&self, key: &str) -> Option<&Data> {
        match self {
            Data::Table(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn at(&self, step: &Step) -> Option<&Data> {
        match (self, step) {
            (_, Step::Key(key)) => self.get(key),
            (Data::List(items), Step::Index(i)) => items.get(*i),
            _ => None,
        }
    }

    pub fn find(&self, path: &[Step]) -> Option<&Data> {
        path.iter().try_fold(self, |data, step| data.at(step))
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Data::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn entries(&self) -> &[(String, Data)] {
        match self {
            Data::Table(entries) => entries,
            _ => &[],
        }
    }

    pub fn items(&self) -> &[Data] {
        match self {
            Data::List(items) => items,
            _ => &[],
        }
    }

    /// A value without quotes as people read it; tables and lists as JSON.
    pub fn shown(&self) -> String {
        match self {
            Data::Text(text) | Data::Number(text) | Data::Date(text) => text.clone(),
            other => other.to_json(),
        }
    }

    /// The value as compact JSON.
    pub fn to_json(&self) -> String {
        match self {
            Data::Null => "null".to_owned(),
            Data::Bool(b) => b.to_string(),
            Data::Number(n) => n.clone(),
            Data::Text(t) | Data::Date(t) => serde_json::Value::from(t.as_str()).to_string(),
            Data::List(items) => {
                let items: Vec<String> = items.iter().map(Data::to_json).collect();
                format!("[{}]", items.join(", "))
            }
            Data::Table(entries) => {
                let entries: Vec<String> = entries
                    .iter()
                    .map(|(k, v)| format!("{}: {}", serde_json::Value::from(k.as_str()), v.to_json()))
                    .collect();
                format!("{{{}}}", entries.join(", "))
            }
        }
    }
}

/// A step from a value to one inside it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    Key(String),
    Index(usize),
}

/// `selection.fees` or `parts[2].mpn`, for people and as an id.
pub fn path_text(path: &[Step]) -> String {
    let mut out = String::new();
    for step in path {
        match step {
            Step::Key(key) => {
                if !out.is_empty() {
                    out.push('.');
                }
                if key.contains(['.', '[', '"']) || key.is_empty() {
                    out.push_str(&serde_json::Value::from(key.as_str()).to_string());
                } else {
                    out.push_str(key);
                }
            }
            Step::Index(i) => out.push_str(&format!("[{i}]")),
        }
    }
    out
}

/// Why a data file could not be read or changed.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum DataError {
    #[code("data.syntax")]
    #[description("The file does not follow its format.")]
    Syntax { reason: String },
    #[code("data.path")]
    #[description("The file has no place for this value.")]
    Path { path: String },
    #[code("data.value")]
    #[description("The format cannot hold this value.")]
    Value { value: String },
    #[code("data.read_only")]
    #[description("Files of this format are only shown.")]
    ReadOnly,
}

impl DataError {
    /// The error with its context, for people.
    pub fn shown(&self) -> String {
        let context: Vec<String> = self.entries().iter().map(|e| e.value().to_owned()).collect();
        if context.is_empty() {
            self.description().to_owned()
        } else {
            format!("{} {}", self.description(), context.join(", "))
        }
    }
}
/// Reads a data file.
pub fn read(format: Format, text: &str) -> Result<Data, DataError> {
    match format {
        Format::Toml => toml::read(text),
        Format::Json => json::read(text),
        Format::Yaml => yaml::read(text),
    }
}

/// `text` with `value` at `path`; what is missing on the way there is added.
pub fn set(format: Format, text: &str, path: &[Step], value: &Data) -> Result<String, DataError> {
    match format {
        Format::Toml => toml::set(text, path, value),
        Format::Json => json::set(text, path, value),
        Format::Yaml => Err(DataError::read_only()),
    }
}

/// `text` without the value at `path` (and without the TOML tables that leaves empty).
pub fn remove(format: Format, text: &str, path: &[Step]) -> Result<String, DataError> {
    match format {
        Format::Toml => toml::remove(text, path),
        Format::Json => json::remove(text, path),
        Format::Yaml => Err(DataError::read_only()),
    }
}

/// The one edit that makes `new` of `old`, without what they share before and after it; `None` when they are equal
/// or too large for the protocol.
pub fn change(old: &str, new: &str) -> Option<TextRange> {
    if old == new {
        return None;
    }
    let mut start = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let mut tail = old[start..]
        .bytes()
        .rev()
        .zip(new[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - tail) || !new.is_char_boundary(new.len() - tail) {
        tail -= 1;
    }
    Some(TextRange {
        start: u32::try_from(start).ok()?,
        end: u32::try_from(old.len() - tail).ok()?,
        insert: new[start..new.len() - tail].to_owned(),
    })
}
