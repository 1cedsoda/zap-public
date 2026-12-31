//! Which renderers a file of the session has and which one it opens in (docs/19, "File renderers"): the kinds of
//! `zap_base::files` applied to what the replica knows, the ids of the tabs, and the data views' rows.

#[cfg(test)]
mod tests;
use zap_base::files::{FileKind, Preference, Preferences, Renderer};
use zap_client::Replica;
use zap_client::data::{Data, Format, Step, path_text, read, tables::Overview};

use crate::i18n::Text;
use crate::kit::{Cell, Column, IconName, TreeNode};

/// The tab of a file's code; every other renderer's tab is `as:<renderer>:<path>`.
pub const CODE_TAB: &str = "file:";
const RENDERED_TAB: &str = "as:";

/// The id of the tab that shows `path` in `renderer`.
pub fn tab_id(path: &str, renderer: Renderer) -> String {
    match renderer {
        Renderer::Code => format!("{CODE_TAB}{path}"),
        other => format!("{RENDERED_TAB}{}:{path}", other.name()),
    }
}

/// The file and renderer of a tab; `None` for the tabs of canvases and tables.
pub fn from_tab_id(id: &str) -> Option<(&str, Renderer)> {
    if let Some(path) = id.strip_prefix(CODE_TAB) {
        return Some((path, Renderer::Code));
    }
    let (name, path) = id.strip_prefix(RENDERED_TAB)?.split_once(':')?;
    Some((path, Renderer::parse(name)?))
}

/// The key of what a renderer is called.
pub fn title_key(renderer: Renderer) -> &'static str {
    match renderer {
        Renderer::Form => "renderer-form",
        Renderer::Schematic => "schematic",
        Renderer::Board => "board",
        Renderer::Board3d => "board-3d",
        Renderer::Lock => "table-parts",
        Renderer::Offers => "table-offers",
        Renderer::Tree => "renderer-tree",
        Renderer::Table => "renderer-table",
        Renderer::Gerber => "renderer-image",
        Renderer::Document => "renderer-pages",
        Renderer::Code => "code",
    }
}
pub fn icon(renderer: Renderer) -> IconName {
    match renderer {
        Renderer::Form => IconName::Settings,
        Renderer::Schematic => IconName::Zap,
        Renderer::Board | Renderer::Board3d | Renderer::Gerber => IconName::Layers,
        Renderer::Lock => IconName::Lock,
        Renderer::Offers | Renderer::Table => IconName::Table,
        Renderer::Tree => IconName::ListTree,
        Renderer::Document => IconName::FileText,
        Renderer::Code => IconName::File,
    }
}

/// The kind of the file at `path` in a project built from `root`.
pub fn kind(replica: &Replica, root: &str, path: &str) -> FileKind {
    FileKind::of(path, root, replica.text(path))
}

/// The renderers of a file, its default first. A `.sch.zap` or `.pcb.zap` file has a canvas when it belongs to
/// the root module: that is what the canvases show.
pub fn renderers(replica: &Replica, root: &str, path: &str) -> Vec<Renderer> {
    let kind = kind(replica, root, path);
    let module = |p: &str| {
        let p = p.strip_suffix(".zap").unwrap_or(p);
        p.strip_suffix(".sch")
            .or_else(|| p.strip_suffix(".pcb"))
            .unwrap_or(p)
            .to_owned()
    };
    if matches!(kind, FileKind::Schematic | FileKind::Layout) && module(path) != module(root) {
        return vec![Renderer::Code];
    }
    kind.renderers(schema_of(replica, root, path).is_some()).to_vec()
}

/// The renderer a click on the file opens.
pub fn preferred(replica: &Replica, root: &str, path: &str) -> Renderer {
    let all = renderers(replica, root, path);
    let schema = schema_of(replica, root, path).is_some();
    let wanted = preferences(replica).renderer(kind(replica, root, path), schema);
    if all.contains(&wanted) {
        wanted
    } else {
        all.first().copied().unwrap_or(Renderer::Code)
    }
}

/// `[editor] open` of the project's `zap.toml`. What does not fit is left out; the analysis warns of it.
pub fn preferences(replica: &Replica) -> Preferences {
    let open = replica
        .text(zap_base::world::MANIFEST)
        .and_then(|text| read(Format::Toml, text).ok())
        .and_then(|manifest| manifest.get("editor")?.get("open").cloned());
    let mut out = Preferences::default();
    match &open {
        Some(Data::Text(text)) => out.all = Preference::parse(text),
        Some(Data::Table(kinds)) => {
            for (kind, value) in kinds {
                let Some(preference) = value.as_str().and_then(Preference::parse) else {
                    continue;
                };
                if kind == "default" {
                    out.all = Some(preference);
                } else {
                    out.kinds.insert(kind.clone(), preference);
                }
            }
        }
        _ => {}
    }
    out
}

/// Where the schema of a data file comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchemaSource {
    /// The one of `zap.toml`, which the server knows.
    Manifest,
    /// A file of the project.
    File(String),
}

/// The schema of the file at `path`: `zap.toml`'s own, the one the file names (`$schema`, or the comment
/// `#:schema <path>` in TOML), or `x.schema.json` beside `x.json` or `x.toml`.
pub fn schema_of(replica: &Replica, root: &str, path: &str) -> Option<SchemaSource> {
    let kind = kind(replica, root, path);
    if kind == FileKind::Manifest {
        return Some(SchemaSource::Manifest);
    }
    if !matches!(kind, FileKind::Json | FileKind::Toml) || path.ends_with(".schema.json") {
        return None;
    }
    let exists = |p: &String| replica.files.contains_key(p) || replica.documents.contains_key(p);
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let named = replica
        .text(path)
        .and_then(|text| schema_name(kind, text))
        .and_then(|link| resolve(dir, &link))
        .filter(exists);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    named
        .or_else(|| resolve(dir, &format!("{stem}.schema.json")).filter(exists))
        .map(SchemaSource::File)
}

/// What the file says its schema is.
fn schema_name(kind: FileKind, text: &str) -> Option<String> {
    if kind == FileKind::Toml {
        let comment = text
            .lines()
            .take_while(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
            .find_map(|l| l.trim().strip_prefix("#:schema"));
        if let Some(link) = comment {
            return Some(link.trim().to_owned());
        }
    }
    // Reading the whole file only to find no key would double the work for large files.
    if !text.contains("$schema") {
        return None;
    }
    let data = read(Format::of(kind)?, text).ok()?;
    Some(data.get("$schema")?.as_str()?.to_owned())
}

/// `link` from the directory `dir` as a path of the project; `None` for a URL and a path that leaves it.
fn resolve(dir: &str, link: &str) -> Option<String> {
    if link.contains("://") || link.starts_with('/') || link.is_empty() {
        return None;
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in link.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Data as tree nodes; the ids are the paths.
pub fn data_tree(data: &Data) -> Vec<TreeNode> {
    fn node(path: &mut Vec<Step>, label: String, data: &Data) -> TreeNode {
        let node = TreeNode::new(path_text(path), label);
        match data {
            Data::Table(entries) => node
                .detail(t!("tree-keys", count = entries.len()))
                .children(nodes(path, data)),
            Data::List(items) => node
                .detail(t!("tree-items", count = items.len()))
                .children(nodes(path, data)),
            other => node.detail(other.shown()),
        }
    }
    fn nodes(path: &mut Vec<Step>, data: &Data) -> Vec<TreeNode> {
        let mut out = Vec::new();
        let mut add = |step: Step, label: String, data: &Data| {
            path.push(step);
            out.push(node(path, label, data));
            path.pop();
        };
        for (key, value) in data.entries() {
            add(Step::Key(key.clone()), key.clone(), value);
        }
        for (i, value) in data.items().iter().enumerate() {
            add(Step::Index(i), format!("[{i}]"), value);
        }
        out
    }
    match data {
        Data::Table(_) | Data::List(_) => nodes(&mut Vec::new(), data),
        scalar => vec![TreeNode::new("value", scalar.shown())],
    }
}

/// A table to show: a title when a file has several, its columns and cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// `None` for the only table of a file.
    pub title: Option<Text>,
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Cell>>,
}

impl Grid {
    pub fn width(&self) -> f32 {
        self.columns.iter().map(|c| c.width).sum()
    }
}

/// The width of a column of `chars` characters, with the cell's padding.
fn column_width(chars: usize) -> f32 {
    let chars = u16::try_from(chars.clamp(4, 60)).unwrap_or(60);
    f32::from(chars) * 7.0 + 24.0
}

fn cell(text: &str, number: bool) -> Cell {
    match text.trim().parse::<f64>() {
        Ok(value) if number && value.is_finite() => Cell::number(text.to_owned(), value),
        _ => Cell::text(text.to_owned()),
    }
}

/// The tables of a lock or a supply snapshot.
pub fn grids(overview: &Overview) -> Vec<Grid> {
    overview
        .sheets
        .iter()
        .map(|sheet| Grid {
            title: Some(Text::of(sheet.title)),
            columns: sheet
                .columns
                .iter()
                .map(|c| {
                    let column = Column::new(Text::of(c.title), column_width(usize::from(c.width)));
                    if c.number { column.align_end() } else { column }
                })
                .collect(),
            rows: sheet
                .rows
                .iter()
                .map(|row| {
                    row.iter()
                        .zip(&sheet.columns)
                        .map(|(text, c)| cell(text, c.number))
                        .collect()
                })
                .collect(),
        })
        .collect()
}

/// A CSV file as a table: as wide as its longest row, columns of numbers sorted as numbers.
pub fn csv_grid(text: &str) -> Grid {
    let csv = zap_client::data::csv::read(text);
    let count = csv
        .rows
        .iter()
        .map(Vec::len)
        .chain([csv.header.len()])
        .max()
        .unwrap_or(0);
    let at = |row: &[String], i: usize| row.get(i).cloned().unwrap_or_default();
    let mut numbers = Vec::new();
    let columns = (0..count)
        .map(|i| {
            let title = at(&csv.header, i);
            let cells = || csv.rows.iter().map(|r| at(r, i)).filter(|c| !c.trim().is_empty());
            let number = cells().next().is_some()
                && cells().all(|c| c.trim().parse::<f64>().is_ok_and(f64::is_finite));
            numbers.push(number);
            let longest = cells()
                .map(|c| c.chars().count())
                .chain([title.chars().count() + 2])
                .max();
            let column = Column::new(title, column_width(longest.unwrap_or(0)));
            if number { column.align_end() } else { column }
        })
        .collect();
    let rows = csv
        .rows
        .iter()
        .map(|row| {
            numbers
                .iter()
                .enumerate()
                .map(|(i, number)| cell(&at(row, i), *number))
                .collect()
        })
        .collect();
    Grid {
        title: None,
        columns,
        rows,
    }
}
