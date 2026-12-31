//! The `jlcparts` data (github.com/yaqwsx/jlcparts): a community mirror of JLCPCB's library. It is here
//! to prove lineage: everything it states has JLCPCB as upstream, so agreeing with JLCPCB is not an
//! independent confirmation.
//!
//! Two formats, both read from the project's sources on 2026-12-25:
//! - current (`yaqwsx.github.io/jlcparts/data/manifest.json`): shards `components-*.jsonl`, whose first
//!   line maps column names to indices (`{"lcsc":0,"mfr":1,...,"attributes":8,...}`) and whose rows hold
//!   attribute ids into `attributes-lut.json` (`[name, {format, primary, values: {key: [value, kind]}}]`,
//!   values in SI base units);
//! - older datatables (`jlcparts/datatables.py` `buildDatatable`): `{"schema": [...], "components": [...]}`
//!   with attributes inline.
//!
//! `mfr` is the manufacturer part number; the manufacturer's name is the `Manufacturer` attribute.

use crate::record::{Fact, ListScope, Parent, Record, Target};
use crate::{Capability, ConnectError, Descriptor, Latency, Provider, Result, units};
use serde_json::Value as Json;
use std::path::PathBuf;
use zs_identity::mpn_key;
use zs_model::{Condition, EntityKind, Key, Unit, Value};
use zs_schema::JLCPARTS;

pub const ID: &str = "jlcparts";

pub struct Jlcparts {
    /// Shards (`.jsonl`) or datatables (`.json`), uncompressed.
    pub files: Vec<PathBuf>,
    /// `attributes-lut.json`, needed for shards.
    pub lut: Option<PathBuf>,
}

impl Jlcparts {
    /// Every shard and datatable in a directory, with the attribute table if present.
    pub fn dir(dir: &std::path::Path) -> Jlcparts {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                n.starts_with("components") && (n.ends_with(".jsonl") || n.ends_with(".json"))
            })
            .collect();
        files.sort();
        let lut = Some(dir.join("attributes-lut.json")).filter(|p| p.exists());
        Jlcparts { files, lut }
    }
}

fn fail(d: impl Into<String>) -> ConnectError {
    ConnectError::Source {
        connection: ID.into(),
        detail: d.into(),
    }
}

fn unit(kind: &str) -> Option<Unit> {
    Some(match kind {
        "voltage" => Unit::Volt,
        "current" => Unit::Ampere,
        "resistance" => Unit::Ohm,
        "capacitance" => Unit::Farad,
        "inductance" => Unit::Henry,
        "power" => Unit::Watt,
        "frequency" => Unit::Hertz,
        "temperature" => Unit::Celsius,
        "decibel" => Unit::Decibel,
        "percentage" => Unit::Percent,
        "time" => Unit::Second,
        "count" => Unit::One,
        _ => return None,
    })
}

/// One attribute of the lookup table as a value with conditions.
fn lut_value(entry: &Json) -> Option<(String, Value, Vec<Condition>)> {
    let name = entry.get(0)?.as_str()?.to_owned();
    let spec = entry.get(1)?;
    let values = spec.get("values")?.as_object()?;
    let get = |k: &str| {
        values
            .get(k)
            .and_then(|v| Some((v.get(0)?.clone(), v.get(1)?.as_str()?.to_owned())))
    };
    let primary = spec
        .get("primary")
        .and_then(Json::as_str)
        .or_else(|| spec.get("default").and_then(Json::as_str));
    let min = values.keys().find(|k| k.ends_with(" min")).cloned();
    let max = values.keys().find(|k| k.ends_with(" max")).cloned();
    if let (Some(lo), Some(hi)) = (min, max) {
        let (a, ka) = get(&lo)?;
        let (b, _) = get(&hi)?;
        if let (Some(u), Some(a), Some(b)) = (unit(&ka), a.as_f64(), b.as_f64()) {
            return Some((
                name,
                Value::Range {
                    min: Some(a),
                    max: Some(b),
                    unit: u,
                },
                vec![],
            ));
        }
    }
    let (v, kind) = get(primary?)?;
    let value = match (unit(&kind), v.as_f64()) {
        (Some(Unit::One), Some(n)) => Value::Int { value: n as i64 },
        (Some(u), Some(n)) => Value::qty(n, u),
        _ => {
            let format = spec.get("format").and_then(Json::as_str).unwrap_or("");
            let mut text = format.to_owned();
            for (k, val) in values {
                let shown = val
                    .get(0)
                    .map(|x| x.as_str().map(str::to_owned).unwrap_or_else(|| x.to_string()))
                    .unwrap_or_default();
                text = text.replace(&format!("${{{k}}}"), &shown);
            }
            Value::text(text)
        }
    };
    let mut conditions = Vec::new();
    for (k, val) in values {
        if Some(k.as_str()) == primary {
            continue;
        }
        let (Some(n), Some(kind)) = (
            val.get(0).and_then(Json::as_f64),
            val.get(1).and_then(Json::as_str),
        ) else {
            continue;
        };
        if let Some(u) = unit(kind) {
            let cname = match u {
                Unit::Ampere => "current",
                Unit::Volt => "voltage",
                Unit::Hertz => "frequency",
                Unit::Celsius => "temperature",
                _ => "at",
            };
            conditions.push(Condition {
                name: cname.into(),
                value: Value::qty(n, u),
            });
        }
    }
    Some((name, value, conditions))
}

fn record(code: &str, number: &str, maker: &str, mut facts: Vec<Fact>) -> Record {
    let code = if code.starts_with('C') {
        code.to_owned()
    } else {
        format!("C{code}")
    };
    facts.insert(0, Fact::parent("manufacturer", Value::text(maker)));
    facts.insert(0, Fact::parent("mpn", Value::text(number)));
    let facts = facts.into_iter().map(|f| f.with_upstream("jlcpcb")).collect();
    Record {
        key: code.clone(),
        entity: EntityKind::Orderable,
        label: code.clone(),
        keys: vec![Key::new("lcsc", &code)],
        parent: Some(Parent {
            entity: EntityKind::Part,
            keys: vec![mpn_key(maker, number)],
            label: number.into(),
        }),
        facts,
        files: vec![],
        links: vec![],
    }
}

/// Records from a shard: the header line, then one row per component.
pub fn shard_records(text: &str, lut: &[Json]) -> Result<Vec<Record>> {
    let mut lines = text.lines();
    let header: Json = serde_json::from_str(lines.next().ok_or_else(|| fail("empty shard"))?)
        .map_err(|e| fail(e.to_string()))?;
    let col = |n: &str| header.get(n).and_then(Json::as_u64).map(|i| i as usize);
    let (lcsc, mfr, desc, ds, attrs) = (
        col("lcsc"),
        col("mfr"),
        col("description"),
        col("datasheet"),
        col("attributes"),
    );
    let mut out = Vec::new();
    for line in lines.filter(|l| !l.trim().is_empty()) {
        let row: Json = serde_json::from_str(line).map_err(|e| fail(e.to_string()))?;
        let get = |c: Option<usize>| c.and_then(|i| row.get(i));
        let (Some(code), Some(number)) = (get(lcsc).and_then(Json::as_str), get(mfr).and_then(Json::as_str))
        else {
            continue;
        };
        let mut maker = String::new();
        let mut facts = Vec::new();
        if let Some(d) = get(desc).and_then(Json::as_str) {
            facts.push(Fact::parent(
                "description",
                Value::text(d.trim_end_matches(" ROHS")),
            ));
        }
        if let Some(d) = get(ds).and_then(Json::as_str).filter(|d| d.starts_with("http")) {
            facts.push(Fact::parent("datasheet_url", Value::text(d)));
        }
        for id in get(attrs)
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .filter_map(Json::as_u64)
        {
            let Some((name, value, conditions)) = lut.get(id as usize).and_then(lut_value) else {
                continue;
            };
            if name == "Manufacturer" {
                maker = value.as_text().unwrap_or_default().to_owned();
                continue;
            }
            facts.extend(
                JLCPARTS
                    .map(&name, value, conditions)
                    .map(|m| Fact::mapped(Target::Parent, m)),
            );
        }
        out.push(record(code, number, &maker, facts));
    }
    Ok(out)
}

fn attr_text(v: &Json) -> Option<String> {
    match v {
        Json::String(s) => Some(s.clone()),
        Json::Number(n) => Some(n.to_string()),
        Json::Object(o) => o.get("values").and_then(|vals| {
            vals.as_object()?
                .values()
                .next()
                .and_then(|first| first.as_array()?.first()?.as_str().map(str::to_owned))
        }),
        _ => None,
    }
}

/// Records from an older datatable.
pub fn records(table: &Json) -> Result<Vec<Record>> {
    let schema: Vec<&str> = table
        .get("schema")
        .and_then(Json::as_array)
        .ok_or_else(|| fail("no schema"))?
        .iter()
        .filter_map(Json::as_str)
        .collect();
    let col = |name: &str| schema.iter().position(|s| *s == name);
    let (lcsc, mfr, desc, ds, attrs) = (
        col("lcsc"),
        col("mfr"),
        col("description"),
        col("datasheet"),
        col("attributes"),
    );
    let mut out = Vec::new();
    for row in table
        .get("components")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
    {
        let get = |c: Option<usize>| c.and_then(|i| row.get(i));
        let (Some(code), Some(number)) = (get(lcsc).and_then(Json::as_str), get(mfr).and_then(Json::as_str))
        else {
            continue;
        };
        let attributes = get(attrs).and_then(Json::as_object);
        let maker = attributes
            .and_then(|a| a.get("Manufacturer"))
            .and_then(Json::as_str)
            .unwrap_or("");
        let mut facts = Vec::new();
        if let Some(d) = get(desc).and_then(Json::as_str) {
            facts.push(Fact::parent("description", Value::text(d)));
        }
        if let Some(d) = get(ds).and_then(Json::as_str).filter(|d| d.starts_with("http")) {
            facts.push(Fact::parent("datasheet_url", Value::text(d)));
        }
        for (k, v) in attributes.into_iter().flatten() {
            if k == "Manufacturer" {
                continue;
            }
            let Some(t) = attr_text(v) else { continue };
            let (value, conditions) = units::parse(&t).unwrap_or_else(|| (Value::text(&t), vec![]));
            facts.extend(
                JLCPARTS
                    .map(k, value, conditions)
                    .map(|m| Fact::mapped(Target::Parent, m)),
            );
        }
        out.push(record(code, number, maker, facts));
    }
    Ok(out)
}

impl Provider for Jlcparts {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: ID.into(),
            name: "jlcparts mirror".into(),
            capabilities: vec![Capability::List],
            trust: 0.6,
            latency: Latency::Offline,
            freshness_secs: 24 * 3600,
            terms: super::terms(ID),
            upstream_of_all: Some("jlcpcb".into()),
        }
    }

    fn list(&mut self, scope: &ListScope) -> Result<Vec<Record>> {
        let lut: Vec<Json> = match &self.lut {
            Some(p) => serde_json::from_slice(&std::fs::read(p)?).map_err(|e| fail(e.to_string()))?,
            None => Vec::new(),
        };
        let mut out = Vec::new();
        for f in &self.files {
            let text = std::fs::read_to_string(f)?;
            if f.extension().is_some_and(|e| e == "jsonl") {
                out.extend(shard_records(&text, &lut)?);
            } else {
                out.extend(records(
                    &serde_json::from_str(&text).map_err(|e| fail(e.to_string()))?,
                )?);
            }
        }
        if !scope.mpns.is_empty() || !scope.mentions.is_empty() {
            let numbers = scope.mpns.iter().chain(&scope.mentions);
            let wanted: std::collections::HashSet<String> = numbers.map(|m| zs_identity::mpn(m)).collect();
            out.retain(|r| {
                r.parent
                    .as_ref()
                    .is_some_and(|p| wanted.contains(&zs_identity::mpn(&p.label)))
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shard_row_with_lookup_table() {
        let lut: Vec<Json> = serde_json::from_str(
            r#"[["Output Voltage",{"format":"${voltage}","primary":"voltage","values":{"voltage":[3.3,"voltage"]}}],
                ["Voltage Dropout",{"format":"${voltage} @ ${current}","primary":"voltage","values":{"current":[0.6,"current"],"voltage":[0.25,"voltage"]}}],
                ["Operating Temperature",{"format":"${temperature min} ~ ${temperature max}","primary":"temperature min","values":{"temperature max":[85.0,"temperature"],"temperature min":[-40.0,"temperature"]}}],
                ["Manufacturer",{"format":"${identifier}","primary":"identifier","values":{"identifier":["Diodes Incorporated","identifier"]}}]]"#,
        )
        .unwrap();
        let shard = "{\"lcsc\":0,\"mfr\":1,\"description\":3,\"datasheet\":4,\"attributes\":8}\n[\"C51118\",\"AP2112K-3.3TRG1\",5,\"LDO\",null,[],null,null,[0,1,2,3]]\n";
        let r = &shard_records(shard, &lut).unwrap()[0];
        assert_eq!(
            r.parent.as_ref().unwrap().keys[0],
            Key::new("mpn", "diodes/AP2112K-3.3TRG1")
        );
        let f = |p: &str| r.facts.iter().find(|f| f.property == p).unwrap();
        assert_eq!(f("output_voltage.nominal").value, Value::qty(3.3, Unit::Volt));
        assert_eq!(f("dropout_voltage.typical").conditions[0].name, "load_current");
        assert_eq!(
            f("ambient_temperature.recommended").value,
            Value::Range {
                min: Some(-40.0),
                max: Some(85.0),
                unit: Unit::Celsius
            }
        );
        assert!(r.facts.iter().all(|f| f.upstream.as_deref() == Some("jlcpcb")));
    }
}
