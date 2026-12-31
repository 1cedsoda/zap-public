use zap_base::diag::FileId;
use zap_lang::project::Manifest;

use super::footprints;

#[test]
fn footprints_follow_the_target() {
    let jlc = &zap_geom::layers::fab::JLCPCB_STANDARD_2L;
    let o = footprints(Some(jlc)).options;
    assert_eq!(o.mask, jlc.mask_expansion);
    assert!(o.silk_width >= jlc.min_silk_width);
    assert!(o.silk_clearance >= jlc.silk_clearance());
    let default = zap_geom::board::Footprints::default().options;
    let none = footprints(None).options;
    assert_eq!((none.mask, none.silk_width), (default.mask, default.silk_width));
}

/// Every value the schema of a key allows, as TOML; one example where any will do.
fn examples(schema: &serde_json::Value) -> Vec<String> {
    if let Some(variants) = schema["oneOf"].as_array() {
        return variants.iter().flat_map(examples).collect();
    }
    if let Some(values) = schema["enum"].as_array() {
        return values.iter().map(ToString::to_string).collect();
    }
    match schema["type"].as_str() {
        // The one pattern of the manifest is a SHA-256.
        Some("string") if schema.get("pattern").is_some() => vec![format!("\"{}\"", "0".repeat(64))],
        Some("string") => vec![
            schema
                .get("default")
                .or_else(|| schema["examples"].get(0))
                .map_or("\"x\"".to_owned(), ToString::to_string),
        ],
        Some("number") => vec!["1.5".to_owned()],
        Some("boolean") => vec!["true".to_owned()],
        Some("integer") => vec!["2".to_owned()],
        Some("array") => vec![format!("[{}]", examples(&schema["items"]).join(", "))],
        Some("object") => {
            let Some(properties) = schema["properties"].as_object() else {
                return examples(&schema["additionalProperties"])
                    .iter()
                    .map(|v| format!("{{ x = {v} }}"))
                    .collect();
            };
            // One table with every key (the last value of each), so a `reason` stands beside its level.
            let mut tables = vec![table(
                properties
                    .iter()
                    .filter_map(|(k, s)| Some((k.as_str(), examples(s).pop()?))),
            )];
            let required = |key: &str| {
                schema["required"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(|k| k == key))
            };
            for (key, sub) in properties {
                let several = schema["required"].as_array().is_some_and(|r| r.len() > 1);
                if several || schema["required"].is_array() && !required(key) {
                    continue;
                }
                tables.extend(examples(sub).into_iter().map(|v| table([(key.as_str(), v)])));
            }
            tables
        }
        other => panic!("no example for type {other:?}: {schema}"),
    }
}

fn table<'a>(entries: impl IntoIterator<Item = (&'a str, String)>) -> String {
    let entries: Vec<String> = entries.into_iter().map(|(k, v)| format!("{k:?} = {v}")).collect();
    format!("{{ {} }}", entries.join(", "))
}

#[test]
fn the_readers_take_everything_the_schema_offers() {
    let schema: serde_json::Value = serde_json::from_str(&super::manifest_schema()).unwrap();
    for (name, section) in schema["properties"].as_object().unwrap() {
        for value in examples(section) {
            // Allowing a finding of the design needs a reason, which the description says.
            if value.contains("{ \"level\" = \"allow\" }") {
                continue;
            }
            let text = format!("{name} = {value}\n");
            let (_, problems) = Manifest::parse(FileId(0), &text);
            assert!(problems.is_empty(), "{text}: {problems:?}");
        }
    }
}

#[test]
fn the_schema_offers_every_key_the_reader_knows() {
    let schema: serde_json::Value = serde_json::from_str(&super::manifest_schema()).unwrap();
    for name in ["std", "style", "lints", "limits", "editor"] {
        let (_, problems) = Manifest::parse(FileId(0), &format!("[{name}]\nno_such_key = \"warn\"\n"));
        let known = problems
            .iter()
            .flat_map(|p| &p.hints)
            .find_map(|h| h.strip_prefix("known: "))
            .unwrap_or_else(|| panic!("no known keys of {name}: {problems:?}"))
            .to_owned();
        for key in known.split(", ") {
            assert!(
                schema["properties"][name]["properties"].get(key).is_some(),
                "[{name}] {key} is not in the schema"
            );
        }
    }
}
