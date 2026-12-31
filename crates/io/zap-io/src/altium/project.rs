//! A project file (`.PrjPcb`): sections of `Name=Value` lines.

use std::collections::BTreeMap;

use crate::altium::record::{Record, decode};

#[cfg(test)]
mod tests;

/// How far names reach across sheets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// What the sheets need: see [`crate::altium::connect`].
    #[default]
    Automatic,
    Flat,
    Hierarchical,
    Global,
    /// As hierarchical, and power ports stay on their sheet, too.
    Strict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fitting {
    Fitted,
    NotFitted,
    /// Another part, by its name in the library.
    Alternate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub designator: String,
    pub fitting: Fitting,
    /// The library name of the alternate part, empty where there is none.
    pub part: String,
}

/// An assembly variant: what it changes about the design.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Variant {
    pub name: String,
    pub changes: Vec<Change>,
    /// (designator, parameter, value).
    pub parameters: Vec<(String, String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    /// The documents, relative to the project, with `/` between folders.
    pub documents: Vec<String>,
    pub scope: Scope,
    pub ports_name_nets: bool,
    pub power_first: bool,
    pub number_local_nets: bool,
    /// How the parts of a repeated sheet are called: `$Component_$RoomName`.
    pub channel_format: String,
    pub rooms_in_letters: bool,
    pub parameters: Vec<(String, String)>,
    pub variants: Vec<Variant>,
}

impl Default for Project {
    fn default() -> Project {
        Project {
            documents: Vec::new(),
            scope: Scope::Automatic,
            ports_name_nets: false,
            power_first: false,
            number_local_nets: false,
            channel_format: "$Component_$RoomName".to_owned(),
            rooms_in_letters: false,
            parameters: Vec::new(),
            variants: Vec::new(),
        }
    }
}

type Section = BTreeMap<String, String>;

/// `prefix` with a number behind it.
fn numbered(name: &str, prefix: &str) -> Option<u32> {
    name.strip_prefix(prefix)?.parse().ok()
}

fn sections(text: &str) -> Vec<(String, Section)> {
    let mut out: Vec<(String, Section)> = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim_end();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push((name.to_ascii_uppercase(), Section::new()));
        } else if let (Some((_, section)), Some((name, value))) = (out.last_mut(), line.split_once('=')) {
            section.insert(name.trim().to_ascii_uppercase(), value.to_owned());
        }
    }
    out
}

impl Project {
    pub fn parse(bytes: &[u8]) -> Project {
        let mut out = Project::default();
        for (name, section) in sections(&decode(bytes)) {
            let get = |key: &str| section.get(key).map_or("", |v| v.trim());
            if name == "DESIGN" {
                out.scope = match get("HIERARCHYMODE") {
                    "1" => Scope::Flat,
                    "2" => Scope::Hierarchical,
                    "3" => Scope::Global,
                    "4" => Scope::Strict,
                    _ => Scope::Automatic,
                };
                out.ports_name_nets = get("ALLOWPORTNETNAMES") == "1";
                out.power_first = get("POWERPORTNAMESTAKEPRIORITY") == "1";
                out.number_local_nets = get("APPENDSHEETNUMBERTOLOCALNETS") == "1";
                out.rooms_in_letters = get("CHANNELROOMNAMINGSTYLE") == "1";
                let format = get("CHANNELDESIGNATORFORMATSTRING");
                if !format.is_empty() {
                    out.channel_format = format.to_owned();
                }
            } else if numbered(&name, "DOCUMENT").is_some() {
                let path = get("DOCUMENTPATH").split('|').next().unwrap_or("");
                if !path.is_empty() {
                    out.documents.push(path.replace('\\', "/"));
                }
            } else if numbered(&name, "PARAMETER").is_some() {
                out.parameters
                    .push((get("NAME").to_owned(), get("VALUE").to_owned()));
            } else if numbered(&name, "PROJECTVARIANT").is_some() {
                out.variants.push(variant(&section));
            }
        }
        out
    }
}

fn variant(section: &Section) -> Variant {
    let mut out = Variant {
        name: section.get("DESCRIPTION").map_or("", |v| v.trim()).to_owned(),
        ..Variant::default()
    };
    // In the order of their numbers, not of their names.
    let rows = |prefix: &str| -> BTreeMap<u32, Record> {
        let row = |(k, v): (&String, &String)| Some((numbered(k, prefix)?, Record::parse(v.as_bytes())));
        section.iter().filter_map(row).collect()
    };
    for row in rows("VARIATION").values() {
        out.changes.push(Change {
            designator: row.text("DESIGNATOR").to_owned(),
            fitting: match row.int("KIND") {
                0 => Fitting::Fitted,
                1 => Fitting::NotFitted,
                _ => Fitting::Alternate,
            },
            part: row.text("ALTLIBLINK_DESIGNITEMID").to_owned(),
        });
    }
    for (n, row) in rows("PARAMVARIATION") {
        if let Some(designator) = section.get(&format!("PARAMDESIGNATOR{n}")) {
            out.parameters.push((
                designator.trim().to_owned(),
                row.text("PARAMETERNAME").to_owned(),
                row.text("VARIANTVALUE").to_owned(),
            ));
        }
    }
    out
}
