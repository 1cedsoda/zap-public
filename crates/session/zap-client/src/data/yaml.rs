//! YAML, only read.

use saphyr::{LoadableYamlNode as _, Scalar, Yaml};

use super::{Data, DataError};

/// The document, or a list of them when the file has several.
pub(super) fn read(text: &str) -> Result<Data, DataError> {
    let documents = Yaml::load_from_str(text).map_err(|e| DataError::syntax(e.to_string()))?;
    let mut documents: Vec<Data> = documents.iter().map(from_yaml).collect();
    Ok(match documents.len() {
        0 => Data::Null,
        1 => documents.remove(0),
        _ => Data::List(documents),
    })
}

fn from_yaml(node: &Yaml<'_>) -> Data {
    match node {
        Yaml::Value(Scalar::Null) | Yaml::Alias(_) | Yaml::BadValue => Data::Null,
        Yaml::Value(Scalar::Boolean(b)) => Data::Bool(*b),
        Yaml::Value(Scalar::Integer(n)) => Data::Number(n.to_string()),
        Yaml::Value(Scalar::FloatingPoint(n)) => Data::Number(n.to_string()),
        Yaml::Value(Scalar::String(s)) => Data::Text(s.to_string()),
        Yaml::Representation(text, ..) => Data::Text(text.to_string()),
        Yaml::Sequence(items) => Data::List(items.iter().map(from_yaml).collect()),
        Yaml::Mapping(entries) => Data::Table(
            entries
                .iter()
                .map(|(k, v)| (from_yaml(k).shown(), from_yaml(v)))
                .collect(),
        ),
        Yaml::Tagged(_, inner) => from_yaml(inner),
    }
}
