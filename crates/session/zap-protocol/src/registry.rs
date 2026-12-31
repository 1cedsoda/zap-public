//! What the registries of queries ([`crate::query::QUERIES`]) and commands ([`crate::command::CommandId`]) say about an
//! entry's arguments, and how every interface reads them (docs 20, "The query registry"): MCP and HTTP bodies as JSON,
//! the command line and URLs as text.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// The arguments of a call by name.
pub type Args = BTreeMap<String, Value>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    Text,
    /// A design path, or a file for the arguments that say so.
    Path,
    /// Several design paths; as text with commas between them.
    Paths,
    /// Several texts; as text with commas between them.
    Texts,
    /// A length or a count.
    Int,
    /// Yes or no.
    Flag,
    /// One of these words.
    OneOf(&'static [&'static str]),
    /// A length with its unit (`0.5mm`, `50mil`), more than nothing.
    Length,
    /// A pin or a point of the board ([`crate::query::RouteEnd`]); as text `r1.a` or `x,y` in nanometers.
    End,
    /// Several of these; as text with `;` between them.
    Ends,
    /// The corners of a line that were put down ([`crate::routing::RouteLeg`]); as text `x,y` or `x,y>bottom` with `;`
    /// between them, `>` before the layer a via there leads to.
    Legs,
}

/// One argument of a query or command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArgSpec {
    pub name: &'static str,
    pub kind: ArgKind,
    pub required: bool,
    pub doc: &'static str,
}

pub const fn required(name: &'static str, kind: ArgKind, doc: &'static str) -> ArgSpec {
    ArgSpec {
        name,
        kind,
        required: true,
        doc,
    }
}

pub const fn optional(name: &'static str, kind: ArgKind, doc: &'static str) -> ArgSpec {
    ArgSpec {
        name,
        kind,
        required: false,
        doc,
    }
}

/// Why a call to a registry cannot be made.
#[inception::error]
pub enum RegistryError {
    #[code("registry.unknown")]
    #[description("The registry has no such entry.")]
    Unknown { what: String },
    #[code("registry.argument")]
    #[description("An argument is missing, unknown or not what it should be.")]
    Argument { problem: String },
}

impl RegistryError {
    /// The problem with its names, for people.
    pub fn message(&self) -> &str {
        match self.kind() {
            RegistryErrorKind::Unknown { what } => what,
            RegistryErrorKind::Argument { problem } => problem,
        }
    }
}

impl ArgSpec {
    /// `value` in the form the argument has in JSON.
    fn read(&self, value: &Value) -> Result<Value, RegistryError> {
        let wrong = |what: &str| RegistryError::argument(format!("`{}` is {what}", self.name));
        match (self.kind, value) {
            (ArgKind::Text | ArgKind::Path, Value::String(_)) => Ok(value.clone()),
            (ArgKind::Text | ArgKind::Path, _) => Err(wrong("a text")),
            (ArgKind::Paths | ArgKind::Texts, Value::String(text)) => Ok(text
                .split(',')
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(Value::from)
                .collect()),
            (ArgKind::Paths | ArgKind::Texts, Value::Array(items)) if items.iter().all(Value::is_string) => {
                Ok(value.clone())
            }
            (ArgKind::Paths, _) => Err(wrong("a list of design paths")),
            (ArgKind::Texts, _) => Err(wrong("a list of texts")),
            (ArgKind::Int, Value::Number(n)) if n.is_i64() => Ok(value.clone()),
            (ArgKind::Int, Value::String(text)) => text
                .trim()
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| wrong("a whole number")),
            (ArgKind::Int, _) => Err(wrong("a whole number")),
            (ArgKind::Flag, Value::Bool(_)) => Ok(value.clone()),
            (ArgKind::Flag, Value::String(text)) => text
                .trim()
                .parse::<bool>()
                .map(Value::from)
                .map_err(|_| wrong("true or false")),
            (ArgKind::Flag, _) => Err(wrong("true or false")),
            (ArgKind::OneOf(words), Value::String(text)) if words.contains(&text.as_str()) => {
                Ok(value.clone())
            }
            (ArgKind::OneOf(words), _) => Err(wrong(&format!("one of {}", words.join(", ")))),
            (ArgKind::Length, Value::String(text)) if zap_base::grid::parse_step(text).is_some() => {
                Ok(value.clone())
            }
            (ArgKind::Length, _) => Err(wrong("a length with its unit, as `0.5mm`")),
            (ArgKind::End, Value::Object(_)) => Ok(value.clone()),
            (ArgKind::End, Value::String(text)) => {
                let point = text
                    .split_once(',')
                    .and_then(|(x, y)| Some((x.trim().parse::<i64>().ok()?, y.trim().parse::<i64>().ok()?)));
                Ok(match point {
                    Some((x, y)) => json!({ "kind": "point", "x_nm": x, "y_nm": y }),
                    None => json!({ "kind": "pin", "path": text }),
                })
            }
            (ArgKind::End, _) => Err(wrong("a pin or a point")),
            (ArgKind::Ends, given) => {
                let one = ArgSpec {
                    kind: ArgKind::End,
                    ..*self
                };
                let ends: Vec<Value> = match given {
                    Value::Array(items) => items.iter().map(|v| one.read(v)).collect::<Result<_, _>>()?,
                    Value::String(text) => text
                        .split(';')
                        .map(|t| one.read(&Value::from(t.trim())))
                        .collect::<Result<_, _>>()?,
                    _ => vec![one.read(given)?],
                };
                Ok(ends.into())
            }
            (ArgKind::Legs, Value::Array(items)) if items.iter().all(Value::is_object) => Ok(value.clone()),
            (ArgKind::Legs, Value::String(text)) => {
                let leg = |text: &str| {
                    let (at, layer) = text
                        .split_once('>')
                        .map_or((text, None), |(a, l)| (a, Some(l.trim())));
                    let (x, y) = at.split_once(',')?;
                    let (x, y) = (x.trim().parse::<i64>().ok()?, y.trim().parse::<i64>().ok()?);
                    Some(json!({ "x_nm": x, "y_nm": y, "via_to": layer }))
                };
                let legs = text.split(';').filter(|t| !t.trim().is_empty()).map(leg);
                let legs: Option<Vec<Value>> = legs.collect();
                legs.map(Value::from)
                    .ok_or_else(|| wrong("corners `x,y` with `;` between them"))
            }
            (ArgKind::Legs, _) => Err(wrong("a list of corners")),
        }
    }

    fn schema(&self) -> Value {
        let mut schema = match self.kind {
            ArgKind::Text | ArgKind::Path | ArgKind::Length => json!({ "type": "string" }),
            ArgKind::OneOf(words) => json!({ "enum": words }),
            ArgKind::Paths | ArgKind::Texts => json!({ "type": "array", "items": { "type": "string" } }),
            ArgKind::Int => json!({ "type": "integer" }),
            ArgKind::Flag => json!({ "type": "boolean" }),
            ArgKind::End => end_schema(),
            ArgKind::Ends => json!({ "type": "array", "items": end_schema() }),
            ArgKind::Legs => json!({ "type": "array", "items": {
                "type": "object",
                "properties": {
                    "x_nm": { "type": "integer" },
                    "y_nm": { "type": "integer" },
                    "via_to": { "type": "string" },
                    "via_kind": { "enum": ["through", "blind", "buried", "micro"] },
                },
                "required": ["x_nm", "y_nm"],
            } }),
        };
        if let Value::Object(fields) = &mut schema {
            fields.insert("description".to_owned(), self.doc.into());
        }
        schema
    }
}

fn end_schema() -> Value {
    json!({ "oneOf": [
        { "type": "string" },
        {
            "type": "object",
            "properties": { "kind": { "const": "pin" }, "path": { "type": "string" } },
            "required": ["kind", "path"],
        },
        {
            "type": "object",
            "properties": {
                "kind": { "const": "point" },
                "x_nm": { "type": "integer" },
                "y_nm": { "type": "integer" },
            },
            "required": ["kind", "x_nm", "y_nm"],
        },
    ] })
}
/// `given` as `specs` want it: known names only, none missing, texts turned into what they stand for. A `null` is an
/// argument left out.
pub fn read_args(specs: &[ArgSpec], given: &Args) -> Result<Args, RegistryError> {
    let mut args = Args::new();
    for (name, value) in given.iter().filter(|(_, value)| !value.is_null()) {
        let spec = specs.iter().find(|s| s.name == name).ok_or_else(|| {
            let known: Vec<&str> = specs.iter().map(|s| s.name).collect();
            RegistryError::argument(match known.is_empty() {
                true => format!("`{name}` is not an argument: there are none"),
                false => format!("`{name}` is not an argument; there are {}", known.join(", ")),
            })
        })?;
        args.insert(name.clone(), spec.read(value)?);
    }
    match specs.iter().find(|s| s.required && !args.contains_key(s.name)) {
        Some(missing) => Err(RegistryError::argument(format!(
            "`{}` is missing: {}",
            missing.name, missing.doc
        ))),
        None => Ok(args),
    }
}

/// The JSON Schema of an object with the arguments of `specs`.
pub fn input_schema<'a>(specs: impl IntoIterator<Item = &'a ArgSpec>) -> Map<String, Value> {
    let mut properties = Map::new();
    let mut needed = Vec::new();
    for spec in specs {
        properties.insert(spec.name.to_owned(), spec.schema());
        if spec.required {
            needed.push(Value::from(spec.name));
        }
    }
    let mut schema = Map::new();
    schema.insert("type".to_owned(), "object".into());
    schema.insert("properties".to_owned(), properties.into());
    schema.insert("required".to_owned(), needed.into());
    schema.insert("additionalProperties".to_owned(), false.into());
    schema
}
