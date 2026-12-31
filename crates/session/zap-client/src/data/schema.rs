//! The part of JSON Schema a form needs: `$ref` inside the document, `type`, `properties`, `additionalProperties`,
//! `required`, `items`, `enum`, `const`, `oneOf`/`anyOf`, `title`, `description` and `default`. Other keywords are
//! not checked: a form offers and hints, whoever reads the file decides.

use super::{Data, DataError, Format, read};

/// A chain of `$ref`s longer than this is a circle.
const MAX_REFS: usize = 32;

/// How deep a starting value goes into required parts, for schemas that contain themselves.
const MAX_START: usize = 8;

/// A JSON Schema document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schema {
    root: Data,
}

/// What a schema has against a value. A type and not a text: the editor says it in its language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// None of these values.
    NotOneOf(Vec<String>),
    NotText,
    NotWhole,
    NotNumber,
    NotBool,
    NotList,
    NotTable,
    UnknownKey,
    /// It has the shape of no alternative.
    NoVariant,
}

/// What a schema says of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Number { integer: bool },
    Bool,
    List,
    Table,
}

/// One schema inside a document, `$ref` followed.
#[derive(Clone, Copy, Debug)]
pub struct Part<'s> {
    root: &'s Data,
    /// What the schema itself says and, for a `$ref`, what stands beside it.
    here: &'s Data,
    node: &'s Data,
}

impl Schema {
    /// Reads JSON text; anything but an object is refused.
    pub fn parse(text: &str) -> Result<Schema, DataError> {
        let root = read(Format::Json, text)?;
        if matches!(root, Data::Table(_)) {
            Ok(Schema { root })
        } else {
            Err(DataError::syntax("a schema is a JSON object".to_owned()))
        }
    }

    pub fn root(&self) -> Part<'_> {
        Part::of(&self.root, &self.root)
    }
}

impl<'s> Part<'s> {
    fn of(root: &'s Data, here: &'s Data) -> Part<'s> {
        let mut node = here;
        for _ in 0..MAX_REFS {
            let Some(target) = node.get("$ref").and_then(Data::as_str) else {
                break;
            };
            match pointer(root, target) {
                Some(next) => node = next,
                None => break,
            }
        }
        Part { root, here, node }
    }

    fn word(&self, key: &str) -> Option<&'s str> {
        self.here
            .get(key)
            .or_else(|| self.node.get(key))
            .and_then(Data::as_str)
    }

    pub fn title(&self) -> Option<&'s str> {
        self.word("title")
    }

    pub fn description(&self) -> &'s str {
        self.word("description").unwrap_or("")
    }

    pub fn default(&self) -> Option<&'s Data> {
        self.here.get("default").or_else(|| self.node.get("default"))
    }

    /// The values it is restricted to.
    pub fn choices(&self) -> Option<Vec<&'s Data>> {
        if let Some(only) = self.node.get("const") {
            return Some(vec![only]);
        }
        self.node.get("enum").map(|e| e.items().iter().collect())
    }

    /// The alternatives of `oneOf` or `anyOf`.
    pub fn variants(&self) -> Vec<Part<'s>> {
        self.node
            .get("oneOf")
            .or_else(|| self.node.get("anyOf"))
            .map_or(&[][..], Data::items)
            .iter()
            .map(|v| Part::of(self.root, v))
            .collect()
    }

    pub fn properties(&self) -> Vec<(&'s str, Part<'s>)> {
        self.node
            .get("properties")
            .map_or(&[][..], Data::entries)
            .iter()
            .map(|(k, v)| (k.as_str(), Part::of(self.root, v)))
            .collect()
    }

    /// What keys besides [`Part::properties`] hold, when the schema says.
    pub fn others(&self) -> Option<Part<'s>> {
        self.node
            .get("additionalProperties")
            .filter(|v| matches!(v, Data::Table(_)))
            .map(|v| Part::of(self.root, v))
    }

    /// Whether no other keys are allowed.
    pub fn closed(&self) -> bool {
        self.node.get("additionalProperties") == Some(&Data::Bool(false))
    }

    pub fn items(&self) -> Option<Part<'s>> {
        self.node
            .get("items")
            .filter(|v| matches!(v, Data::Table(_)))
            .map(|v| Part::of(self.root, v))
    }

    pub fn requires(&self, key: &str) -> bool {
        self.node
            .get("required")
            .is_some_and(|r| r.items().iter().any(|k| k.as_str() == Some(key)))
    }

    /// The type stated, or the one the other keywords imply; `None` for several or none.
    pub fn kind(&self) -> Option<Kind> {
        match self.node.get("type") {
            Some(Data::Text(name)) => match name.as_str() {
                "string" => Some(Kind::Text),
                "number" => Some(Kind::Number { integer: false }),
                "integer" => Some(Kind::Number { integer: true }),
                "boolean" => Some(Kind::Bool),
                "array" => Some(Kind::List),
                "object" => Some(Kind::Table),
                _ => None,
            },
            Some(_) => None,
            None if self.node.get("properties").is_some()
                || self.node.get("additionalProperties").is_some() =>
            {
                Some(Kind::Table)
            }
            None if self.node.get("items").is_some() => Some(Kind::List),
            None => None,
        }
    }

    /// What is wrong with `data` by itself, not with the values inside it.
    pub fn problem(&self, data: &Data) -> Option<Problem> {
        if let Some(choices) = self.choices() {
            return (!choices.contains(&data))
                .then(|| Problem::NotOneOf(choices.iter().map(|c| c.shown()).collect()));
        }
        match (self.kind()?, data) {
            (Kind::Text, Data::Text(_) | Data::Date(_))
            | (Kind::Number { integer: false }, Data::Number(_))
            | (Kind::Bool, Data::Bool(_))
            | (Kind::List, Data::List(_))
            | (Kind::Table, Data::Table(_)) => None,
            (Kind::Number { integer: true }, Data::Number(n)) if is_integer(n) => None,
            (Kind::Text, _) => Some(Problem::NotText),
            (Kind::Number { integer: true }, _) => Some(Problem::NotWhole),
            (Kind::Number { .. }, _) => Some(Problem::NotNumber),
            (Kind::Bool, _) => Some(Problem::NotBool),
            (Kind::List, _) => Some(Problem::NotList),
            (Kind::Table, _) => Some(Problem::NotTable),
        }
    }

    /// Whether `data` has the shape of this alternative: its own type, no key it does not know, and every key it
    /// requires.
    pub fn takes(&self, data: &Data) -> bool {
        let variants = self.variants();
        if !variants.is_empty() {
            return variants.iter().any(|v| v.takes(data));
        }
        if self.problem(data).is_some() {
            return false;
        }
        let Data::Table(entries) = data else {
            return true;
        };
        let properties = self.properties();
        let required = self
            .node
            .get("required")
            .map_or(&[][..], Data::items)
            .iter()
            .filter_map(Data::as_str)
            .all(|k| data.get(k).is_some());
        let known = !self.closed()
            || entries
                .iter()
                .all(|(k, _)| properties.iter().any(|(p, _)| p == k));
        let constants = properties.iter().all(|(k, part)| {
            part.node
                .get("const")
                .is_none_or(|c| data.get(k).is_none_or(|d| d == c))
        });
        required && known && constants
    }

    /// The value a new entry begins with: the default, the first choice, or an empty one with what is required.
    pub fn start(&self) -> Data {
        self.start_within(MAX_START)
    }

    fn start_within(&self, depth: usize) -> Data {
        if let Some(default) = self.default() {
            return default.clone();
        }
        if let Some(first) = self.choices().and_then(|c| c.first().copied()) {
            return first.clone();
        }
        if let (Some(first), Some(deeper)) = (self.variants().first(), depth.checked_sub(1)) {
            return first.start_within(deeper);
        }
        match self.kind() {
            Some(Kind::Number { .. }) => Data::Number("0".to_owned()),
            Some(Kind::Bool) => Data::Bool(false),
            Some(Kind::List) => Data::List(Vec::new()),
            Some(Kind::Table) => Data::Table(match depth.checked_sub(1) {
                Some(deeper) => self
                    .properties()
                    .into_iter()
                    .filter(|(k, _)| self.requires(k))
                    .map(|(k, part)| (k.to_owned(), part.start_within(deeper)))
                    .collect(),
                None => Vec::new(),
            }),
            Some(Kind::Text) | None => Data::Text(String::new()),
        }
    }
}

pub(super) fn is_integer(text: &str) -> bool {
    text.replace('_', "").parse::<i64>().is_ok()
}

/// What a JSON pointer of this document (`#/$defs/part`) leads to.
fn pointer<'s>(root: &'s Data, target: &str) -> Option<&'s Data> {
    let path = target.strip_prefix('#')?;
    path.split('/').skip(1).try_fold(root, |data, segment| {
        let key = segment.replace("~1", "/").replace("~0", "~");
        match data {
            Data::List(items) => items.get(key.parse::<usize>().ok()?),
            other => other.get(&key),
        }
    })
}
