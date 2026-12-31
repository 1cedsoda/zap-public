//! Operations as agents write them: snake_case tagged JSON with plain path strings and lengths in
//! millimeters (`{"op": "set_field", "instance": "r_top", "field": "value", "value": "22kΩ ± 1%"}`), turned
//! into [`zap_protocol::op::Operation`]s. Instance paths may leave out the root component: a path whose first
//! segment starts with a lower-case letter is taken as inside it (`r_top` is `Main.r_top`); a path starting
//! with a component name (`LedBar.r`) is kept.

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use zap_protocol::op::{ObjectPath, Operation, PathItem, Side};

use crate::api::Failure;

/// One operation. Values are Zap expression text (`22kΩ ± 1%`, `Chip(I0402)`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AgentOp {
    /// Sets an argument of the component call that creates the instance (`Resistor(value: ..)`).
    SetArgument {
        instance: String,
        param: String,
        value: String,
    },
    /// Sets an entry of the instance's port/field block (`R() { value: .. }`).
    SetField {
        instance: String,
        field: String,
        value: String,
    },
    /// Renames a declaration (`Main.fb`, `Divider`) and every reference to it.
    Rename { path: String, new_name: String },
    /// Adds `let name = component(args)` to a component (default: the root component's file top level).
    AddInstance {
        component: String,
        name: String,
        #[serde(default)]
        args: Vec<Argument>,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Sets the parameter `param` of many parts, each where its value is written; what comes from a `default` or a
    /// calculation stays and is in `notes` of the answer. `query.similar` finds the parts.
    SetArguments {
        /// Design paths from the root component (`c1`, `ldo.c_in`).
        instances: Vec<String>,
        param: String,
        value: String,
    },
    /// Adds `use <path>` (`std::passive::Resistor`, `std::units::*`) to the file that declares
    /// `in_component` (default: the root file).
    AddImport {
        path: String,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Adds `port name: type` (`net name: type` with `net: true`) to a component (default: the root
    /// component). `type` defaults to `Net`.
    AddPort {
        name: String,
        #[serde(default = "net_type", rename = "type")]
        type_text: String,
        #[serde(default)]
        net: bool,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Adds `assert <condition>` to a component (default: the root component).
    AddAssert {
        condition: String,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Removes an instance with its connections and placement.
    RemoveInstance { instance: String },
    /// Moves what the layout states about the inside of one instance (`ch[0]`) into the layout of its module, so that all
    /// copies follow. A copy that said something else keeps it as an `override`.
    MoveToModule { instance: String },
    /// Lets two members of a part trade their nets, pins (`pin[3]`) or ports (`ch[0]`) that a `swappable(..)` names
    /// together; the query `swaps` proposes them. It rewrites the port block of the instance.
    SwapPins { instance: String, a: String, b: String },
    /// Adds `a ~ b`.
    Connect {
        a: String,
        b: String,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Removes `a ~ b`.
    Disconnect {
        a: String,
        b: String,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Places an instance on the board: `x`, `y` in millimeters (`"12.5"`), `rotation` in degrees.
    Place {
        instance: String,
        x_mm: String,
        y_mm: String,
        #[serde(default)]
        rotation_deg: Option<String>,
        #[serde(default)]
        bottom: bool,
        #[serde(default)]
        locked: bool,
    },
    /// Places a symbol on the schematic sheet (written to the schematic file): `x`, `y` in millimeters, y
    /// up, `rotation` a multiple of 90 degrees. `instance` may name one unit of a part with several.
    PlaceSymbol {
        instance: String,
        x_mm: String,
        y_mm: String,
        #[serde(default)]
        rotation_deg: Option<String>,
        /// Mirrored left to right before it is turned (the `mirror` pose word).
        #[serde(default)]
        mirror: bool,
    },
    /// Writes `override <path> { field: value }`.
    AddOverride {
        path: String,
        field: String,
        value: String,
    },
    /// Writes a note anchored at a path.
    AddNote { anchor: String, text: String },
    /// Writes a task anchored at a path.
    AddTodo {
        anchor: String,
        assignee: String,
        #[serde(default)]
        due: Option<String>,
        text: String,
    },
    /// Accepts a finding (`waive <code> at <anchor> because "<reason>"`).
    AddWaiver {
        code: String,
        anchor: String,
        reason: String,
        #[serde(default)]
        until: Option<String>,
    },
    /// Draws the wire between pins `a` and `b` on the schematic through points (millimeters, y up), written
    /// as `wire a ~ b via ..` in the schematic file. The connection itself is `connect`.
    Wire {
        a: String,
        b: String,
        #[serde(default)]
        via_mm: Vec<[String; 2]>,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Removes the drawn wire between `a` and `b` (the connection stays, routed automatically).
    RemoveWire {
        a: String,
        b: String,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Chooses how the label of a net (or of one pin) is drawn: `name`, `input`, `output`, `bidir`,
    /// `power` or `ground`.
    Label {
        target: String,
        style: String,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Removes the label statement of `target`.
    RemoveLabel {
        target: String,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Writes a fact given as a call: `zone(gnd, on: top)`, `near(c1, u1.vdd, max: 2mm)`,
    /// `let vin = track([j1.a, u1.vin], width: 0.5mm)`, `designate(r1, "R7")`. It goes into the file of its facet; a
    /// relation goes into the layout unless `facet` says otherwise. A fact of the same identity is replaced.
    SetFact {
        statement: String,
        #[serde(default)]
        facet: Option<String>,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Sets one argument of a fact, or removes it without `value`. `fact` is its identity:
    /// `place@r1`, `near@c1(b: u1.vdd)`, or the name of its `let`.
    SetFactArgument {
        fact: String,
        param: String,
        #[serde(default)]
        value: Option<String>,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Removes a fact by its identity.
    RemoveFact {
        fact: String,
        #[serde(default)]
        in_component: Option<String>,
    },
    /// Replaces the items of a track strictly between two of its ids, or an end. An item with the id of one
    /// that stands there keeps what is not said; one without an id gets a new one.
    SetTrackPath {
        track: String,
        #[serde(default)]
        after: Option<String>,
        #[serde(default)]
        before: Option<String>,
        items: Vec<TrackItem>,
        #[serde(default)]
        in_component: Option<String>,
    },
}

/// An item of the path of a track. Positions in millimeters; layers as `top`, `bottom`, `inner(1)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "item", rename_all = "snake_case")]
pub enum TrackItem {
    Node {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        at_mm: Option<[String; 2]>,
        #[serde(default)]
        width_mm: Option<String>,
    },
    Via {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        at_mm: Option<[String; 2]>,
        /// The layers it joins; the default is top and bottom.
        #[serde(default)]
        span: Option<[String; 2]>,
        /// `through`, `blind`, `buried` or `micro`.
        #[serde(default)]
        kind: Option<String>,
        /// Diameter and drill; the target's by default.
        #[serde(default)]
        size_mm: Option<[String; 2]>,
    },
    /// The span is straight; said where the path has no other item.
    Manual,
    /// Where another track may end.
    Junction {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        at_mm: Option<[String; 2]>,
    },
    /// The span between its neighbours is routed.
    Auto {
        #[serde(default)]
        layer: Option<String>,
        #[serde(default)]
        width_mm: Option<String>,
    },
    /// The span is routed through these items.
    Guided { through: Vec<TrackItem> },
}

fn length(field: &str, text: &str) -> Result<i64, Failure> {
    fixed(text, 6).ok_or_else(|| number(field, text))
}

fn position(field: &str, [x, y]: &[String; 2]) -> Result<(i64, i64), Failure> {
    Ok((length(field, x)?, length(field, y)?))
}

impl TrackItem {
    fn to_item(&self) -> Result<PathItem, Failure> {
        let at = |at: &Option<[String; 2]>| at.as_ref().map(|p| position("at_mm", p)).transpose();
        let width = |w: &Option<String>| w.as_ref().map(|w| length("width_mm", w)).transpose();
        Ok(match self {
            TrackItem::Node { id, at_mm, width_mm } => PathItem::Node {
                id: id.clone(),
                at_nm: at(at_mm)?,
                width_nm: width(width_mm)?,
            },
            TrackItem::Via {
                id,
                at_mm,
                span,
                kind,
                size_mm,
            } => PathItem::Via {
                id: id.clone(),
                at_nm: at(at_mm)?,
                span: span.clone().map(|[from, to]| (from, to)),
                kind: kind.clone(),
                size_nm: size_mm.as_ref().map(|s| position("size_mm", s)).transpose()?,
            },
            TrackItem::Manual => PathItem::Manual,
            TrackItem::Junction { id, at_mm } => PathItem::Junction {
                id: id.clone(),
                at_nm: at(at_mm)?,
            },
            TrackItem::Auto { layer, width_mm } => PathItem::Auto {
                layer: layer.clone(),
                width_nm: width(width_mm)?,
            },
            TrackItem::Guided { through } => PathItem::Guided {
                through: through.iter().map(TrackItem::to_item).collect::<Result<_, _>>()?,
            },
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Argument {
    pub name: String,
    pub value: String,
}

impl AgentOp {
    /// The design paths the operation is about, for the agent's presence.
    pub fn subjects(&self) -> Vec<String> {
        match self {
            AgentOp::SetArgument { instance, .. }
            | AgentOp::SetField { instance, .. }
            | AgentOp::RemoveInstance { instance }
            | AgentOp::MoveToModule { instance }
            | AgentOp::SwapPins { instance, .. }
            | AgentOp::Place { instance, .. }
            | AgentOp::PlaceSymbol { instance, .. } => vec![instance.clone()],
            AgentOp::Rename { path, .. } | AgentOp::AddOverride { path, .. } => vec![path.clone()],
            AgentOp::SetArguments { instances, .. } => instances.clone(),
            AgentOp::AddInstance { name, .. } => vec![name.clone()],
            AgentOp::AddPort { name, .. } => vec![name.clone()],
            AgentOp::AddImport { .. } | AgentOp::AddAssert { .. } => Vec::new(),
            AgentOp::Connect { a, b, .. } | AgentOp::Disconnect { a, b, .. } => vec![a.clone(), b.clone()],
            AgentOp::AddNote { anchor, .. }
            | AgentOp::AddTodo { anchor, .. }
            | AgentOp::AddWaiver { anchor, .. } => vec![anchor.clone()],
            AgentOp::Wire { a, b, .. } | AgentOp::RemoveWire { a, b, .. } => vec![a.clone(), b.clone()],
            AgentOp::Label { target, .. } | AgentOp::RemoveLabel { target, .. } => vec![target.clone()],
            AgentOp::SetTrackPath { track, .. } => vec![track.clone()],
            // An identity is no path of the design.
            AgentOp::SetFact { .. } | AgentOp::SetFactArgument { .. } | AgentOp::RemoveFact { .. } => {
                Vec::new()
            }
        }
    }

    /// The operation of `zap_session::ops`, with instance paths completed by `root` (the root component).
    pub fn to_operation(&self, root: &str) -> Result<Operation, Failure> {
        let inst = |path: &str| instance_path(path, root);
        Ok(match self.clone() {
            AgentOp::SetArgument {
                instance,
                param,
                value,
            } => Operation::SetArgument {
                instance: inst(&instance),
                param,
                value_text: value,
            },
            AgentOp::SetArguments {
                instances,
                param,
                value,
            } => Operation::SetArguments {
                instances: instances.iter().map(|path| ObjectPath::parse(path)).collect(),
                param,
                value_text: value,
            },
            AgentOp::SetField {
                instance,
                field,
                value,
            } => Operation::SetField {
                instance: inst(&instance),
                field,
                value_text: value,
            },
            AgentOp::SwapPins { instance, a, b } => Operation::SwapPins {
                instance: inst(&instance),
                a,
                b,
            },
            AgentOp::MoveToModule { instance } => Operation::MoveToModule {
                instance: inst(&instance),
            },
            AgentOp::Rename { path, new_name } => Operation::RenameDeclaration {
                path: ObjectPath::parse(&path),
                new_name,
            },
            AgentOp::AddInstance {
                component,
                name,
                args,
                in_component,
            } => Operation::AddInstance {
                component,
                name,
                args: args.into_iter().map(|a| (a.name, a.value)).collect(),
                in_component,
            },
            AgentOp::AddImport { path, in_component } => Operation::AddImport { path, in_component },
            AgentOp::AddAssert {
                condition,
                in_component,
            } => Operation::AddAssert {
                condition,
                in_component: Some(in_component.unwrap_or_else(|| root.to_owned())),
            },
            AgentOp::AddPort {
                name,
                type_text,
                net,
                in_component,
            } => Operation::AddPort {
                name,
                type_text,
                net,
                in_component: Some(in_component.unwrap_or_else(|| root.to_owned())),
            },
            AgentOp::RemoveInstance { instance } => Operation::RemoveInstance {
                instance: inst(&instance),
            },
            AgentOp::Connect { a, b, in_component } => Operation::Connect { a, b, in_component },
            AgentOp::Disconnect { a, b, in_component } => Operation::Disconnect { a, b, in_component },
            AgentOp::Place {
                instance,
                x_mm,
                y_mm,
                rotation_deg,
                bottom,
                locked,
            } => Operation::SetPlacement {
                instance: inst(&instance),
                x_nm: fixed(&x_mm, 6).ok_or_else(|| number("x_mm", &x_mm))?,
                y_nm: fixed(&y_mm, 6).ok_or_else(|| number("y_mm", &y_mm))?,
                rot_udeg: match &rotation_deg {
                    Some(text) => fixed(text, 6).ok_or_else(|| number("rotation_deg", text))?,
                    None => 0,
                },
                side: if bottom { Side::Bottom } else { Side::Top },
                locked,
            },
            AgentOp::PlaceSymbol {
                instance,
                x_mm,
                y_mm,
                rotation_deg,
                mirror,
            } => Operation::SetSymbolPlacement {
                instance: inst(&instance),
                x_nm: fixed(&x_mm, 6).ok_or_else(|| number("x_mm", &x_mm))?,
                y_nm: fixed(&y_mm, 6).ok_or_else(|| number("y_mm", &y_mm))?,
                rot_udeg: match &rotation_deg {
                    Some(text) => Some(fixed(text, 6).ok_or_else(|| number("rotation_deg", text))?),
                    None => None,
                },
                mirror,
            },
            AgentOp::AddOverride { path, field, value } => Operation::AddOverride {
                path: inst(&path),
                field,
                value_text: value,
            },
            AgentOp::AddNote { anchor, text } => Operation::AddNote {
                anchor: inst(&anchor),
                text,
            },
            AgentOp::AddTodo {
                anchor,
                assignee,
                due,
                text,
            } => Operation::AddTodo {
                anchor: inst(&anchor),
                assignee,
                due,
                text,
            },
            AgentOp::AddWaiver {
                code,
                anchor,
                reason,
                until,
            } => Operation::AddWaiver {
                code,
                anchor: inst(&anchor),
                reason,
                until,
            },
            AgentOp::Wire {
                a,
                b,
                via_mm,
                in_component,
            } => Operation::SetWire {
                in_component,
                a,
                b,
                via_nm: via_mm
                    .iter()
                    .map(|[x, y]| {
                        Ok((
                            fixed(x, 6).ok_or_else(|| number("via_mm", x))?,
                            fixed(y, 6).ok_or_else(|| number("via_mm", y))?,
                        ))
                    })
                    .collect::<Result<_, Failure>>()?,
            },
            AgentOp::RemoveWire { a, b, in_component } => Operation::RemoveWire { in_component, a, b },
            AgentOp::Label {
                target,
                style,
                in_component,
            } => Operation::SetLabel {
                in_component,
                target,
                style,
            },
            AgentOp::RemoveLabel { target, in_component } => Operation::RemoveLabel { in_component, target },
            AgentOp::SetFact {
                statement,
                facet,
                in_component,
            } => Operation::SetFact {
                in_component,
                facet,
                statement,
            },
            AgentOp::SetFactArgument {
                fact,
                param,
                value,
                in_component,
            } => Operation::SetFactArgument {
                in_component,
                fact,
                param,
                value_text: value,
            },
            AgentOp::RemoveFact { fact, in_component } => Operation::RemoveFact { in_component, fact },
            AgentOp::SetTrackPath {
                track,
                after,
                before,
                items,
                in_component,
            } => Operation::SetTrackPath {
                in_component,
                track,
                after,
                before,
                items: items.iter().map(TrackItem::to_item).collect::<Result<_, _>>()?,
            },
        })
    }
}

fn net_type() -> String {
    "Net".to_owned()
}
fn number(field: &str, text: &str) -> Failure {
    Failure::bad_request(format!("`{field}` is `{text}`, not a decimal number"))
}

/// `path` as an object path, inside `root` unless it starts with a capitalized (component) name.
pub fn instance_path(path: &str, root: &str) -> ObjectPath {
    let parsed = ObjectPath::parse(path);
    let starts_lower = parsed
        .first()
        .and_then(|s| s.chars().next())
        .is_some_and(|c| c.is_lowercase() || c == '_');
    if starts_lower {
        let mut segments = vec![root.to_owned()];
        segments.extend(parsed.segments);
        ObjectPath::new(segments)
    } else {
        parsed
    }
}

/// A decimal text (`-12.5`, optionally with a trailing unit `mm` or `deg`) times `10^scale`, exactly; `None`
/// when it has more than `scale` decimals or is not a number. Lengths and angles stay integers this way.
pub fn fixed(text: &str, scale: u32) -> Option<i64> {
    let t = text
        .trim()
        .trim_end_matches("mm")
        .trim_end_matches("deg")
        .trim_end_matches('°')
        .trim();
    let (negative, digits) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if !int.chars().all(|c| c.is_ascii_digit()) || !frac.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if frac.len() > scale as usize {
        return None;
    }
    let mut value: i64 = if int.is_empty() { 0 } else { int.parse().ok()? };
    value = value.checked_mul(10i64.checked_pow(scale)?)?;
    if !frac.is_empty() {
        let f: i64 = frac.parse().ok()?;
        value = value.checked_add(f.checked_mul(10i64.checked_pow(scale - frac.len() as u32)?)?)?;
    }
    Some(if negative { -value } else { value })
}

#[cfg(test)]
mod tests;
