//! What the inspector shows for a selection: a tree of sections, objects and their values (docs/19-next.typ,
//! "Inspector as a localized tree"). What the design says comes from the editor server ([`Inspection`]); what the
//! editor knows itself (the declaration, the placement, constraints, findings) is around it. Some values are editable
//! quantities that map to an operation (a part's placement) or to a text change (a literal value in the source).

use std::collections::{BTreeMap, BTreeSet};

use gpui::SharedString;
use zap_base::num::Nm;
use zap_base::units::Dim;
use zap_client::Replica;
use zap_protocol::ViewKey;
use zap_protocol::query::{
    BoundInfo, FieldExplanation, InspectKind, InspectNode, Inspection, LayoutInfo, SectionKind,
};
use zap_protocol::scene::{PickKind, PlacedObject};

use super::source::find_declaration;
use super::{Selected, findings, within};
use crate::i18n::lookup;

/// The headlines of diagnostic codes in the UI's language (`Query::Headlines`).
pub type Headlines = BTreeMap<String, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspector {
    pub title: String,
    pub kind: Kind,
    pub groups: Vec<Group>,
}

/// What is inspected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Instance,
    Net,
    File,
    Track,
}

impl Kind {
    pub fn title(self) -> SharedString {
        match self {
            Kind::Instance => t!("kind-instance"),
            Kind::Net => t!("kind-net"),
            Kind::File => t!("kind-file"),
            Kind::Track => t!("kind-track"),
        }
    }
}

/// The groups of the inspector, in the order they are shown: what the selection is, then the sections of a module,
/// then what the board and the checks add.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    General(Kind),
    Parameters,
    Ports,
    Nets,
    Content,
    Results,
    Placement,
    Constraints,
    Routing,
    Findings,
}

impl Section {
    pub fn title(self) -> SharedString {
        match self {
            Section::General(kind) => kind.title(),
            Section::Parameters => t!("section-parameters"),
            Section::Ports => t!("section-ports"),
            Section::Nets => t!("section-nets"),
            Section::Content => t!("section-content"),
            Section::Results => t!("section-results"),
            Section::Placement => t!("section-placement"),
            Section::Constraints => t!("section-constraints"),
            Section::Routing => t!("section-routing"),
            Section::Findings => t!("section-findings"),
        }
    }

    /// In the ids of its rows, the same in every language.
    fn id(self) -> &'static str {
        match self {
            Section::General(_) => "general",
            Section::Parameters => "parameters",
            Section::Ports => "ports",
            Section::Nets => "nets",
            Section::Content => "content",
            Section::Results => "results",
            Section::Placement => "placement",
            Section::Constraints => "constraints",
            Section::Routing => "routing",
            Section::Findings => "findings",
        }
    }

    fn of(kind: SectionKind) -> Section {
        match kind {
            SectionKind::Parameters => Section::Parameters,
            SectionKind::Ports => Section::Ports,
            SectionKind::Nets => Section::Nets,
            SectionKind::Content => Section::Content,
            SectionKind::Results => Section::Results,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub section: Section,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Unique in the inspector, and the same in every language: which rows are open and which field has the
    /// keyboard goes by it.
    pub id: String,
    /// The name in the source (`a`, `voltage`); absent for what only the editor calls something.
    pub name: Option<String>,
    /// What it is called in the UI's language.
    pub label: Option<SharedString>,
    pub value: Value,
    /// An object with rows of its own, closed at first.
    pub children: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// An object: what there is to say is below it.
    Nothing,
    Text(String),
    /// An evaluated field of the design (`value` of `r1`): its readable set; `path` is the field's design path,
    /// which asks for its derivation. `empty`: contradictory.
    Field {
        text: String,
        path: String,
        empty: bool,
    },
    /// A readable quantity (`12.7mm`, `10kΩ ± 1%`), shown in a quantity field; `edit` says where a
    /// committed value goes, `path` which evaluated field of the design it states.
    Quantity {
        text: String,
        dim: Option<Dim>,
        unit: &'static str,
        edit: Edit,
        path: Option<String>,
    },
}

impl Value {
    /// The design path of the evaluated field, whose derivation can be asked for.
    pub fn field(&self) -> Option<&str> {
        match self {
            Value::Field { path, .. } => Some(path),
            Value::Quantity { path, .. } => path.as_deref(),
            Value::Nothing | Value::Text(_) => None,
        }
    }
}

/// Where a committed quantity goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Read only.
    None,
    /// The part's placement on the board (`place` operation).
    Place { object: PlacedObject, field: PlaceField },
    /// Set the argument `param` of the call that creates `instance` (an argument the source lacks so far).
    Argument { instance: String, param: String },
    /// Replace bytes `start..end` of `file`.
    Source { file: String, start: u32, end: u32 },
    /// Set the length a layout statement states (`zap_syntax::layout::with_length`); `statement` is its text.
    Statement { statement: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceField {
    X,
    Y,
    Rotation,
}

impl Row {
    /// A row of the editor: `id` is unique in its group.
    fn new(section: Section, id: &str, label: SharedString, value: Value) -> Row {
        Row {
            id: format!("{}/{id}", section.id()),
            name: None,
            label: Some(label),
            value,
            children: Vec::new(),
        }
    }

    /// A row named as in the source.
    fn named(section: Section, name: &str, value: Value) -> Row {
        Row {
            id: format!("{}/{name}", section.id()),
            name: Some(name.to_owned()),
            label: None,
            value,
            children: Vec::new(),
        }
    }

    /// Its name and label in one (`a, Terminal A`), as screen readers say it.
    pub fn said(&self) -> SharedString {
        match (&self.name, &self.label) {
            (Some(name), Some(label)) => format!("{name}, {label}").into(),
            (Some(name), None) => name.clone().into(),
            (None, label) => label.clone().unwrap_or_default(),
        }
    }
}

/// A row as it is drawn: the open part of the tree, line by line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line<'a> {
    pub row: &'a Row,
    pub depth: usize,
    /// Whether it is open; `None` for a row without children.
    pub open: Option<bool>,
}

impl Group {
    /// The rows down to the ones `open` closes.
    pub fn lines<'a>(&'a self, open: &BTreeSet<String>) -> Vec<Line<'a>> {
        fn add<'a>(rows: &'a [Row], depth: usize, open: &BTreeSet<String>, out: &mut Vec<Line<'a>>) {
            for row in rows {
                let is_open = (!row.children.is_empty()).then(|| open.contains(&row.id));
                out.push(Line {
                    row,
                    depth,
                    open: is_open,
                });
                if is_open == Some(true) {
                    add(&row.children, depth + 1, open, out);
                }
            }
        }
        let mut out = Vec::new();
        add(&self.rows, 0, open, &mut out);
        out
    }
}

impl Inspector {
    /// Puts `group` where its section belongs; an empty one is left out.
    fn put(&mut self, group: Group) {
        if group.rows.is_empty() {
            return;
        }
        let at = self.groups.partition_point(|g| g.section <= group.section);
        self.groups.insert(at, group);
    }

    /// The sections with their rows as drawn: down to the ones `open` closes, and `why` (its rows, made by
    /// [`derivation`]) under the field at the path it explains.
    pub fn lines<'a>(
        &'a self,
        open: &BTreeSet<String>,
        why: Option<(&str, &'a [Row])>,
    ) -> Vec<(Section, Vec<Line<'a>>)> {
        let mut left = why;
        self.groups
            .iter()
            .map(|group| {
                let mut lines = group.lines(open);
                let of = |path: &str| lines.iter().position(|l| l.row.value.field() == Some(path));
                if let Some((at, rows)) = left.and_then(|(path, rows)| Some((of(path)?, rows))) {
                    let depth = lines.get(at).map_or(0, |l| l.depth) + 1;
                    let below = rows.iter().map(|row| Line {
                        row,
                        depth,
                        open: None,
                    });
                    lines.splice(at + 1..at + 1, below);
                    left = None;
                }
                (group.section, lines)
            })
            .collect()
    }
    pub fn group(&self, section: Section) -> Option<&Group> {
        self.groups.iter().find(|g| g.section == section)
    }
}

/// `nm` in millimetres without trailing zeros (`12.7mm`, `-3mm`).
pub fn format_mm(nm: Nm) -> String {
    let sign = if nm.0 < 0 { "-" } else { "" };
    let abs = nm.0.unsigned_abs();
    let whole = abs / 1_000_000;
    let frac = abs % 1_000_000;
    if frac == 0 {
        return format!("{sign}{whole}mm");
    }
    let digits = format!("{frac:06}");
    format!("{sign}{whole}.{}mm", digits.trim_end_matches('0'))
}

/// Nanometers as millimetres (`format_mm`).
pub fn format_nm(nm: i64) -> String {
    format_mm(Nm(nm))
}

/// Microdegrees as degrees (`90deg`, `22.5deg`).
pub fn format_deg(udeg: i64) -> String {
    let sign = if udeg < 0 { "-" } else { "" };
    let abs = udeg.unsigned_abs();
    let (whole, frac) = (abs / 1_000_000, abs % 1_000_000);
    if frac == 0 {
        return format!("{sign}{whole}deg");
    }
    let digits = format!("{frac:06}");
    format!("{sign}{whole}.{}deg", digits.trim_end_matches('0'))
}

/// The board object of `path` (the placed part itself, or the part a pad or pin belongs to).
pub fn placed<'a>(replica: &'a Replica, path: &str) -> Option<&'a PlacedObject> {
    let board = replica.scenes.get(&ViewKey::Board)?;
    board
        .objects
        .iter()
        .filter(|o| within(path, &o.path))
        .max_by_key(|o| o.path.len())
}

/// The inspector of `selected` from what the editor has; `root` is the root file (searched first for declarations).
/// [`add_inspection`] adds what the design says.
pub fn inspect(
    replica: &Replica,
    root: &str,
    selected: &Selected,
    layout: Option<&LayoutInfo>,
    headlines: &Headlines,
) -> Inspector {
    let mut inspector = match selected {
        Selected::Instance(path) => instance(replica, root, path),
        Selected::Net(name) => net(replica, name),
        Selected::File(path) => file(replica, path),
        Selected::Track(name) => track(layout, name),
    };
    if let Some(layout) = layout {
        match selected {
            Selected::Instance(path) => inspector.put(constraints(layout, path)),
            Selected::Net(name) => inspector.put(routing(layout, name)),
            Selected::File(_) | Selected::Track(_) => {}
        }
    }
    let reports = match selected {
        Selected::Instance(path) | Selected::Net(path) => findings::about(&replica.findings, path),
        Selected::File(path) => findings::in_file(&replica.findings, path),
        Selected::Track(_) => Vec::new(),
    };
    inspector.put(findings_group(&reports, headlines));
    inspector
}

/// The placement constraints that name the part `path`: their lengths as fields, conflicts marked.
fn constraints(layout: &LayoutInfo, path: &str) -> Group {
    let section = Section::Constraints;
    let rows = layout
        .statements
        .iter()
        .filter(|s| matches!(s.kind.as_str(), "near" | "dist" | "align" | "pattern"))
        .filter(|s| s.names.iter().any(|n| n == path))
        .map(|s| {
            // The statement names the row: two of one kind stay apart.
            let label = if s.conflict {
                t!("row-conflict", name = s.text)
            } else {
                s.text.clone().into()
            };
            let value = match s.value_nm {
                Some(v) if s.kind != "align" => Value::Quantity {
                    text: format_nm(v),
                    dim: Some(Dim::LENGTH),
                    unit: "mm",
                    edit: Edit::Statement {
                        statement: s.text.clone(),
                    },
                    path: None,
                },
                _ => Value::Text(s.kind.clone()),
            };
            Row::new(section, &s.text, label, value)
        })
        .collect();
    Group { section, rows }
}

/// How the net `name` is routed: its stated tracks with their widths, whether the router joins it.
fn routing(layout: &LayoutInfo, name: &str) -> Group {
    let section = Section::Routing;
    let mut rows: Vec<Row> = layout
        .tracks
        .iter()
        .filter(|t| t.net.as_deref() == Some(name))
        .map(|track| {
            let vias = track.nodes.iter().filter(|n| n.via).count();
            let summary = t!("track-summary", width = width(track.width_nm), vias = vias);
            let id = format!("track/{}", track.name);
            Row::new(section, &id, t!("row-track", name = track.name), text(summary))
        })
        .collect();
    let auto = layout
        .statements
        .iter()
        .find(|s| s.kind == "route" && s.names.iter().any(|n| n == name || n == "all"));
    let router = auto.map_or_else(|| t!("not-routed"), |s| s.text.clone().into());
    rows.push(Row::new(section, "router", t!("row-router"), text(router)));
    Group { section, rows }
}

fn width(nm: Option<i64>) -> SharedString {
    nm.map_or_else(|| t!("width-from-net"), |nm| format_nm(nm).into())
}

fn text(value: impl Into<SharedString>) -> Value {
    Value::Text(value.into().to_string())
}

fn yes_no(yes: bool) -> Value {
    text(if yes { t!("yes") } else { t!("no") })
}

fn views_showing(replica: &Replica, name: &str, kinds: &[PickKind]) -> Vec<SharedString> {
    replica
        .scenes
        .iter()
        .filter(|(_, scene)| {
            scene
                .picks
                .iter()
                .any(|(_, p)| kinds.contains(&p.kind) && p.name == name)
        })
        .map(|(view, _)| match view {
            ViewKey::Schematic { sheet } if sheet.is_empty() => t!("view-schematic"),
            ViewKey::Schematic { sheet } => t!("view-schematic-sheet", sheet = sheet),
            ViewKey::Board => t!("view-board"),
            ViewKey::File { path } => path.clone().into(),
            ViewKey::Diff { .. } => t!("diff-title"),
        })
        .collect()
}

/// Each finding by its code; the message is the compiler's, under the headline of the code where the language has one.
fn findings_group(reports: &[&zap_base::diag::Report], headlines: &Headlines) -> Group {
    let section = Section::Findings;
    let rows = reports
        .iter()
        .enumerate()
        .map(|(i, r)| Row {
            id: format!("findings/{i}"),
            name: Some(r.code.clone()),
            label: None,
            // The headline comes first: the message is in English, and a narrow panel cuts its end off.
            value: Value::Text(match headlines.get(&r.code) {
                Some(headline) => t!("finding-text", headline = headline, message = r.message).to_string(),
                None => r.message.clone(),
            }),
            children: Vec::new(),
        })
        .collect();
    Group { section, rows }
}

fn instance(replica: &Replica, root: &str, path: &str) -> Inspector {
    let section = Section::General(Kind::Instance);
    let pins = replica
        .scenes
        .values()
        .flat_map(|s| s.picks.iter())
        .filter(|(_, p)| {
            matches!(p.kind, PickKind::Pin | PickKind::Pad) && within(&p.name, path) && p.name != path
        })
        .map(|(_, p)| p.name.as_str())
        .collect::<BTreeSet<_>>()
        .len();
    let shown = views_showing(replica, path, &[PickKind::Instance]);
    let mut general = vec![Row::new(section, "path", t!("row-path"), text(path.to_owned()))];
    // The board and the root sheet carry it; any scene that has the part says the same.
    let object = |has: fn(&PlacedObject) -> Option<&str>| {
        let mut objects = replica.scenes.values().flat_map(|s| s.objects.iter());
        objects.find(|o| o.path == path && has(o).is_some()).and_then(has)
    };
    // What another context calls it, where the views show that.
    if let Some(context) = &replica.contexts.designators.context
        && let Some(designator) = object(|o| o.designator.as_deref())
    {
        let label = t!("row-designator-of", context = context);
        general.insert(
            0,
            Row::new(section, "designator-of", label, text(designator.to_owned())),
        );
    }
    // Only where the context numbers the parts anew for its assembler.
    if let Some(designator) = object(|o| o.assembly_designator.as_deref()) {
        let value = text(designator.to_owned());
        let row = Row::new(
            section,
            "assembly-designator",
            t!("row-assembly-designator"),
            value,
        );
        general.insert(0, row);
    }
    if let Some(designator) = object(|o| o.print_designator.as_deref().or(o.designator.as_deref())) {
        let value = text(designator.to_owned());
        general.insert(0, Row::new(section, "designator", t!("row-designator"), value));
    }
    if !shown.is_empty() {
        let value = text(shown.join(", "));
        general.push(Row::new(section, "shown-in", t!("row-shown-in"), value));
    }
    if pins > 0 {
        general.push(Row::new(section, "pins", t!("row-pins"), text(pins.to_string())));
    }
    let mut parameters = Vec::new();
    if let Some(declaration) = find_declaration(&replica.files, &replica.contexts.modules, root, path) {
        let place = format!("{}:{}", declaration.file, declaration.line + 1);
        general.push(Row::new(section, "declared", t!("row-declared"), text(place)));
        let source = text(declaration.text.clone());
        general.push(Row::new(section, "source", t!("row-source"), source));
        let quantity = |text: String, edit| Value::Quantity {
            text,
            dim: None,
            unit: "",
            edit,
            path: None,
        };
        parameters.extend(declaration.values.iter().map(|v| {
            let edit = Edit::Source {
                file: declaration.file.clone(),
                start: v.start,
                end: v.end,
            };
            Row::named(Section::Parameters, &v.label, quantity(v.text.clone(), edit))
        }));
        let missing = super::build::called_component(&declaration.text)
            .and_then(super::build::catalog_part)
            .and_then(|part| part.value)
            .filter(|param| !declaration.values.iter().any(|v| v.label == *param));
        if let Some(param) = missing {
            let edit = Edit::Argument {
                instance: path.to_owned(),
                param: param.to_owned(),
            };
            parameters.push(Row::named(
                Section::Parameters,
                param,
                quantity(String::new(), edit),
            ));
        }
    }
    let mut inspector = Inspector {
        title: path.to_owned(),
        kind: Kind::Instance,
        groups: vec![Group {
            section,
            rows: general,
        }],
    };
    inspector.put(Group {
        section: Section::Parameters,
        rows: parameters,
    });
    if let Some(object) = placed(replica, path).filter(|o| o.path == path) {
        inspector.put(placement(object));
    }
    inspector
}

/// Where the part is on the board.
fn placement(object: &PlacedObject) -> Group {
    let section = Section::Placement;
    let quantity = |text: String, dim, unit, field| Value::Quantity {
        text,
        dim: Some(dim),
        unit,
        edit: if object.locked {
            Edit::None
        } else {
            Edit::Place {
                object: object.clone(),
                field,
            }
        },
        path: None,
    };
    let x = quantity(format_mm(object.at.x), Dim::LENGTH, "mm", PlaceField::X);
    let y = quantity(format_mm(object.at.y), Dim::LENGTH, "mm", PlaceField::Y);
    let rotation = quantity(
        format_deg(object.rotation.0),
        Dim::ANGLE,
        "deg",
        PlaceField::Rotation,
    );
    let side = if object.bottom {
        t!("side-bottom")
    } else {
        t!("side-top")
    };
    Group {
        section,
        rows: vec![
            Row::new(section, "x", "X".into(), x),
            Row::new(section, "y", "Y".into(), y),
            Row::new(section, "rotation", t!("row-rotation"), rotation),
            Row::new(section, "side", t!("row-side"), text(side)),
            Row::new(section, "locked", t!("row-locked"), yes_no(object.locked)),
        ],
    }
}

fn net(replica: &Replica, name: &str) -> Inspector {
    let section = Section::General(Kind::Net);
    let mut rows = vec![Row::new(section, "name", t!("row-name"), text(name.to_owned()))];
    let shown = views_showing(replica, name, &[PickKind::Net]);
    if !shown.is_empty() {
        let value = text(shown.join(", "));
        rows.push(Row::new(section, "shown-in", t!("row-shown-in"), value));
    }
    Inspector {
        title: name.to_owned(),
        kind: Kind::Net,
        groups: vec![Group { section, rows }],
    }
}

fn file(replica: &Replica, path: &str) -> Inspector {
    let section = Section::General(Kind::File);
    let mut rows = vec![Row::new(section, "path", t!("row-path"), text(path.to_owned()))];
    if let Some(state) = replica.files.get(path) {
        let lines = text(state.text.lines().count().to_string());
        rows.push(Row::new(section, "lines", t!("row-lines"), lines));
        let bytes = text(state.text.len().to_string());
        rows.push(Row::new(section, "bytes", t!("row-bytes"), bytes));
    }
    Inspector {
        title: path.to_owned(),
        kind: Kind::File,
        groups: vec![Group { section, rows }],
    }
}

/// The track `name` as laid (from the layout tools' query).
fn track(layout: Option<&LayoutInfo>, name: &str) -> Inspector {
    let section = Section::General(Kind::Track);
    let info = layout.and_then(|l| l.tracks.iter().find(|t| t.name == name));
    let mut rows = vec![Row::new(section, "name", t!("row-name"), text(name.to_owned()))];
    if let Some(track) = info {
        let net = track.net.clone().map_or_else(|| t!("none"), Into::into);
        rows.push(Row::new(section, "net", t!("row-net"), text(net)));
        rows.push(Row::new(
            section,
            "width",
            t!("row-width"),
            text(width(track.width_nm)),
        ));
        let nodes = track.nodes.len().to_string();
        rows.push(Row::new(section, "nodes", t!("row-nodes"), text(nodes)));
        let vias = track.nodes.iter().filter(|n| n.via).count().to_string();
        rows.push(Row::new(section, "vias", t!("row-vias"), text(vias)));
        let complete = if track.complete {
            t!("yes")
        } else {
            t!("track-incomplete")
        };
        rows.push(Row::new(section, "complete", t!("row-complete"), text(complete)));
    }
    Inspector {
        title: name.to_owned(),
        kind: Kind::Track,
        groups: vec![Group { section, rows }],
    }
}

/// Adds what the design says of the selection. An editable value of the source stays editable and gets the label and
/// the evaluated field of the parameter it states. With `technical` the words of the vocabulary are left out.
pub fn add_inspection(inspector: &mut Inspector, of: &Inspection, technical: bool) {
    let word = |source: &str, label: &Option<String>| match label {
        Some(label) if !technical => t!("value-named", value = source, label = label).to_string(),
        _ => source.to_owned(),
    };
    if let Some(general) = inspector.groups.first_mut() {
        let section = general.section;
        if let Some(component) = &of.component {
            let row = Row::new(
                section,
                "type",
                t!("row-type"),
                Value::Text(word(component, &of.label)),
            );
            // After the designator and the path.
            let at = general
                .rows
                .iter()
                .position(|r| r.id == "general/path")
                .map_or(0, |i| i + 1);
            general.rows.insert(at, row);
        }
        general.rows.extend(of.purposes.iter().enumerate().map(|(i, p)| {
            let value = word(p.value.as_deref().unwrap_or_default(), &p.label);
            Row::new(
                section,
                &format!("purpose/{i}"),
                t!("row-purpose"),
                Value::Text(value),
            )
        }));
        if let Some(limits) = &of.limits {
            let source = || limits.source.clone().unwrap_or_default();
            let known = match limits.known.as_str() {
                "datasheet" => t!("limits-datasheet", source = source()),
                "catalogue" => t!("limits-catalogue", source = source()),
                _ => t!("limits-unknown"),
            };
            let said = match limits.open.is_empty() || limits.known == "unknown" {
                true => known,
                false => t!(
                    "limits-open",
                    known = known.to_string(),
                    pins = limits.open.join(", ")
                ),
            };
            general.rows.push(Row::new(
                section,
                "limits",
                t!("row-limits"),
                Value::Text(said.to_string()),
            ));
        }
    }
    for section in &of.sections {
        // A net is itself what is selected: its fields belong to it, not to a net below it.
        if inspector.kind == Kind::Net
            && let ([node], Some(general)) = (section.nodes.as_slice(), inspector.groups.first_mut())
        {
            general
                .rows
                .extend(rows(&node.children, "general", &node.path, technical));
            continue;
        }
        let kind = Section::of(section.kind);
        let mut found = rows(&section.nodes, kind.id(), "", technical);
        let Some(group) = inspector.groups.iter_mut().find(|g| g.section == kind) else {
            inspector.put(Group {
                section: kind,
                rows: found,
            });
            continue;
        };
        for stated in &mut group.rows {
            let Some(at) = found.iter().position(|r| r.name == stated.name) else {
                continue;
            };
            let evaluated = found.remove(at);
            stated.label = evaluated.label;
            if let (Value::Quantity { path, .. }, Some(field)) = (&mut stated.value, evaluated.value.field())
            {
                *path = Some(field.to_owned());
            }
        }
        group.rows.extend(found);
    }
}

/// The rows of `nodes` below the row `above`; `of` is the design path of the object they belong to.
fn rows(nodes: &[InspectNode], above: &str, of: &str, technical: bool) -> Vec<Row> {
    let labelled = |label: &Option<String>| label.clone().filter(|_| !technical).map(SharedString::from);
    nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            let value = node.value.clone().unwrap_or_default();
            // The words after a value, as in `Supply — 电源`.
            let word = match labelled(&node.label) {
                Some(label) => t!("value-named", value = value, label = label).to_string(),
                None => value.clone(),
            };
            let id = |name: &str| format!("{above}/{name}");
            let own = |name: &str, label, value| Row {
                id: id(&format!("{name}/{i}")),
                name: technical.then(|| name.to_owned()),
                label: (!technical).then_some(label),
                value: Value::Text(value),
                children: Vec::new(),
            };
            match node.kind {
                InspectKind::Meaning => own("meaning", t!("row-meaning"), word),
                InspectKind::Purpose => own("purpose", t!("row-purpose"), word),
                InspectKind::Connection if node.path == of => own("pins", t!("row-connected"), value),
                InspectKind::Connection => own("net", t!("row-net"), value),
                InspectKind::Parameter
                | InspectKind::Port
                | InspectKind::Net
                | InspectKind::Member
                | InspectKind::Instance
                | InspectKind::Field => Row {
                    id: id(&node.name),
                    name: Some(node.name.clone()),
                    label: labelled(&node.label),
                    value: match (&node.value, node.kind) {
                        (Some(value), InspectKind::Parameter | InspectKind::Field)
                            if !node.path.is_empty() =>
                        {
                            Value::Field {
                                // What the server writes for a field nothing is said of.
                                text: match value.as_str() {
                                    "any" if !technical => t!("value-any").to_string(),
                                    _ => value.clone(),
                                },
                                path: node.path.clone(),
                                empty: node.empty,
                            }
                        }
                        (Some(value), _) => Value::Text(value.clone()),
                        (None, _) => Value::Nothing,
                    },
                    children: rows(&node.children, &id(&node.name), &node.path, technical),
                },
            }
        })
        .collect()
}

/// How a field got its value, one row per statement: what it states, where, and why.
pub fn derivation(e: &FieldExplanation) -> Vec<Row> {
    let mut out = Vec::new();
    let mut add = |label: SharedString, value: String| {
        out.push(Row {
            id: format!("why/{}/{}", e.path, out.len()),
            name: None,
            label: Some(label),
            value: Value::Text(value),
            children: Vec::new(),
        });
    };
    let statement = |b: &BoundInfo| {
        let mut text = b.set.clone();
        if let Some(source) = &b.source {
            text.push_str(&format!(" · {}", source.trim()));
        }
        if let Some(l) = &b.location {
            let line = l.start.map_or(0, |s| s.line + 1);
            text.push_str(&format!(" ({}:{line})", l.file));
        }
        if let Some(reason) = &b.reason {
            text.push_str(&format!(" · {reason}"));
        }
        text
    };
    for b in &e.bounds {
        add(origin(&b.origin), statement(b));
    }
    for b in &e.replacements {
        add(t!("why-replaced", origin = origin(&b.origin)), statement(b));
    }
    for b in &e.superseded {
        add(t!("why-superseded", origin = origin(&b.origin)), statement(b));
    }
    for p in &e.prefers {
        add(t!("why-prefers"), p.clone());
    }
    for l in &e.linked {
        add(t!("why-joined"), l.clone());
    }
    add(t!("why-could-be"), e.top.clone());
    out
}

/// The kind of a statement (`stated`, `derived`) in the UI's language.
fn origin(kind: &str) -> SharedString {
    lookup(&format!("origin-{kind}")).unwrap_or_else(|| kind.to_owned().into())
}
