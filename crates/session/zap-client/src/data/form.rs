//! A data file as the rows of a form: what the schema describes, with the values the file has. The rows say what
//! to show; what an edit writes is [`super::set`] and [`super::remove`] at a row's path.

use std::collections::BTreeMap;

use super::schema::{Kind, Part, Problem, Schema, is_integer};
use super::{Data, Step};

/// A table with more unset keys than this offers them in one picker instead of a row each.
pub const MANY: usize = 16;

/// Schemas may contain themselves; a form does not go deeper.
const MAX_DEPTH: usize = 12;

/// Which sections the user opened or closed, by path.
pub type Open = BTreeMap<Vec<Step>, bool>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub path: Vec<Step>,
    pub depth: usize,
    /// The key; empty for the rows that add something.
    pub label: String,
    pub description: String,
    pub control: Control,
    /// What the file says.
    pub value: Option<Data>,
    /// What holds without a value.
    pub default: Option<Data>,
    /// An entry of a list or of a table with free keys, or a value that can go back to its default.
    pub removable: bool,
    /// What the schema has against the value.
    pub problem: Option<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    /// A table or list; its rows follow when it is open.
    Section {
        open: bool,
    },
    /// One of these values.
    Choice(Vec<Data>),
    Toggle,
    Text,
    Number {
        integer: bool,
    },
    /// One of several shapes, with the value each begins with.
    Variants {
        titles: Vec<String>,
        starts: Vec<Data>,
        selected: Option<usize>,
    },
    /// Adds an entry under a name the user gives, below the row's path.
    AddNamed {
        start: Data,
    },
    /// Adds an item to the end of a list; the row's path is the item's.
    AddItem {
        start: Data,
    },
    /// Adds one of the keys that are not set, each with its description and first value.
    AddKnown(Vec<Known>),
    /// A value the schema does not describe; shown as it is.
    Raw,
}

/// A key a table may get.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub key: String,
    pub description: String,
    pub start: Data,
}

/// The rows of `data` for `schema`.
pub fn rows(schema: &Schema, data: &Data, open: &Open) -> Vec<Row> {
    let mut out = Rows {
        rows: Vec::new(),
        open,
    };
    out.table(schema.root(), Some(data), &[], 0);
    out.rows
}

/// The value the text of a field means for its control; the reason when it has none.
pub fn parse(control: &Control, text: &str) -> Result<Data, Problem> {
    match control {
        Control::Number { integer } => {
            let number = text.trim();
            let fits = if *integer {
                is_integer(number)
            } else {
                number.parse::<f64>().is_ok_and(f64::is_finite)
            };
            if fits {
                Ok(Data::Number(written(number)))
            } else if *integer {
                Err(Problem::NotWhole)
            } else {
                Err(Problem::NotNumber)
            }
        }
        _ => Ok(Data::Text(text.to_owned())),
    }
}

/// A number as both formats write it: digits on both sides of the point, no plus sign.
fn written(number: &str) -> String {
    let (sign, digits) = match number.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", number.trim_start_matches('+')),
    };
    let digits = if digits.starts_with('.') {
        format!("0{digits}")
    } else {
        digits.to_owned()
    };
    let digits = match digits.strip_suffix('.') {
        Some(whole) => format!("{whole}.0"),
        None => digits,
    };
    format!("{sign}{digits}")
}

struct Rows<'o> {
    rows: Vec<Row>,
    open: &'o Open,
}

/// Where a key's value is. TOML reads `a.b = 1` as a table `a` with the key `b`; a schema that names the key `a.b`
/// means that too.
fn locate<'d>(data: Option<&'d Data>, path: &[Step], key: &str) -> (Vec<Step>, Option<&'d Data>) {
    let whole = |found| {
        let mut to = path.to_vec();
        to.push(Step::Key(key.to_owned()));
        (to, found)
    };
    if let Some(found) = data.and_then(|d| d.get(key)) {
        return whole(Some(found));
    }
    if let Some((area, name)) = key.split_once('.')
        && let Some(found) = data.and_then(|d| d.get(area)?.get(name))
    {
        let mut to = path.to_vec();
        to.extend([Step::Key(area.to_owned()), Step::Key(name.to_owned())]);
        return (to, Some(found));
    }
    whole(None)
}

impl Rows<'_> {
    fn is_open(&self, path: &[Step], set: bool, depth: usize) -> bool {
        // Closed when there is nothing in it, except for the outermost ones, which say what there is.
        self.open.get(path).copied().unwrap_or(set || depth == 0)
    }

    fn table(&mut self, part: Part<'_>, data: Option<&Data>, path: &[Step], depth: usize) {
        let properties = part.properties();
        let unset = properties
            .iter()
            .filter(|(key, _)| locate(data, path, key).1.is_none())
            .count();
        let mut known = Vec::new();
        for (key, property) in &properties {
            let (at, value) = locate(data, path, key);
            if value.is_none() && unset > MANY {
                known.push(Known {
                    key: (*key).to_owned(),
                    description: property.description().to_owned(),
                    start: property.start(),
                });
                continue;
            }
            self.value(
                *property,
                key,
                value,
                at,
                depth,
                value.is_some() && !part.requires(key),
            );
        }
        let others = part.others();
        for (key, value) in data.map_or(&[][..], Data::entries) {
            let area = |p: &str| p.split_once('.').is_some_and(|(a, _)| a == key);
            if properties
                .iter()
                .any(|(p, _)| p == key || (area(p) && matches!(value, Data::Table(_))))
            {
                continue;
            }
            let at = [path, &[Step::Key(key.clone())]].concat();
            match others {
                Some(other) => self.value(other, key, Some(value), at, depth, true),
                None => self.rows.push(Row {
                    path: at,
                    depth,
                    label: key.clone(),
                    description: String::new(),
                    control: Control::Raw,
                    value: Some(value.clone()),
                    default: None,
                    removable: true,
                    problem: part.closed().then_some(Problem::UnknownKey),
                }),
            }
        }
        let mut add = |control| {
            self.rows.push(Row {
                path: path.to_vec(),
                depth,
                label: String::new(),
                description: String::new(),
                control,
                value: None,
                default: None,
                removable: false,
                problem: None,
            });
        };
        if !known.is_empty() {
            add(Control::AddKnown(known));
        }
        if let Some(other) = others {
            add(Control::AddNamed { start: other.start() });
        }
    }

    fn value(
        &mut self,
        part: Part<'_>,
        label: &str,
        value: Option<&Data>,
        path: Vec<Step>,
        depth: usize,
        removable: bool,
    ) {
        let row = |control, problem| Row {
            path: path.clone(),
            depth,
            label: label.to_owned(),
            description: part.description().to_owned(),
            control,
            value: value.cloned(),
            default: part.default().cloned(),
            removable,
            problem,
        };
        let variants = part.variants();
        if !variants.is_empty() {
            let selected = value.and_then(|v| variants.iter().position(|p| p.takes(v)));
            let titles = variants
                .iter()
                .enumerate()
                .map(|(i, v)| v.title().map_or_else(|| format!("#{}", i + 1), str::to_owned))
                .collect();
            let problem = (value.is_some() && selected.is_none()).then_some(Problem::NoVariant);
            let control = Control::Variants {
                titles,
                starts: variants.iter().map(Part::start).collect(),
                selected,
            };
            self.rows.push(row(control, problem));
            if let (Some(variant), Some(value)) = (selected.and_then(|i| variants.get(i)), value)
                && depth < MAX_DEPTH
            {
                if variant.kind() == Some(Kind::Table) {
                    self.table(*variant, Some(value), &path, depth + 1);
                } else {
                    let label = variant.title().unwrap_or("value").to_owned();
                    self.value(*variant, &label, Some(value), path.clone(), depth + 1, false);
                }
            }
            return;
        }
        let problem = value.and_then(|v| part.problem(v));
        if let Some(choices) = part.choices() {
            let choices = choices.into_iter().cloned().collect();
            self.rows.push(row(Control::Choice(choices), problem));
            return;
        }
        match part.kind() {
            Some(Kind::Text) => self.rows.push(row(Control::Text, problem)),
            Some(Kind::Number { integer }) => self.rows.push(row(Control::Number { integer }, problem)),
            Some(Kind::Bool) => self.rows.push(row(Control::Toggle, problem)),
            // A value of another type has no rows to show.
            Some(Kind::Table | Kind::List) if problem.is_some() || depth >= MAX_DEPTH => {
                self.rows.push(row(Control::Raw, problem));
            }
            Some(kind @ (Kind::Table | Kind::List)) => {
                let open = self.is_open(&path, value.is_some(), depth);
                self.rows.push(row(Control::Section { open }, None));
                if !open {
                    return;
                }
                if kind == Kind::Table {
                    self.table(part, value, &path, depth + 1);
                } else {
                    self.list(part, value, &path, depth + 1);
                }
            }
            None => self.rows.push(row(Control::Raw, None)),
        }
    }

    fn list(&mut self, part: Part<'_>, value: Option<&Data>, path: &[Step], depth: usize) {
        let items = value.map_or(&[][..], Data::items);
        let at = |i: usize| [path, &[Step::Index(i)]].concat();
        let Some(item) = part.items() else {
            for (i, value) in items.iter().enumerate() {
                self.rows.push(Row {
                    path: at(i),
                    depth,
                    label: (i + 1).to_string(),
                    description: String::new(),
                    control: Control::Raw,
                    value: Some(value.clone()),
                    default: None,
                    removable: true,
                    problem: None,
                });
            }
            return;
        };
        for (i, value) in items.iter().enumerate() {
            self.value(item, &(i + 1).to_string(), Some(value), at(i), depth, true);
        }
        self.rows.push(Row {
            path: at(items.len()),
            depth,
            label: String::new(),
            description: String::new(),
            control: Control::AddItem { start: item.start() },
            value: None,
            default: None,
            removable: false,
            problem: None,
        });
    }
}
