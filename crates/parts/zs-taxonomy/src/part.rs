//! A part as a tree of nodes. Traits sit on nodes, roles bind a trait to other nodes, statements belong to a
//! parameter of a trait on a node. A limit stated on the part or a group holds for the terminals below it until one
//! of them says otherwise, and the place it was stated at is kept.

use crate::Error;
use crate::axes::{Basis, Numbers, Position, Span, Tolerance};
use crate::traits::{Level, Library, Param};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use zs_schema::Kind;

/// Relative difference below which two sources say the same.
const SAME: f64 = 0.02;

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub level: Level,
    pub parent: Option<String>,
    pub name: Option<String>,
    /// Electrical type of a terminal, in KiCad's words (`power_input`, `not_connected`).
    pub kind: Option<String>,
    /// Trait to role to nodes.
    pub traits: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

/// Whether a source says something, by adjudicate's three ways of not knowing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Stated,
    NotStated,
    Unreadable,
    Ambiguous,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Numbers(Numbers),
    Words(Vec<String>),
    Flag(bool),
}

/// The value of a condition: `600 mA`, `3.0 to 3.6 V`, `AC`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum When {
    Number(f64),
    Range { min: Option<f64>, max: Option<f64> },
    Word(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Statement {
    pub on: String,
    /// By the trait that defines it, so a question for regulators finds the output voltage of a linear one.
    pub param: String,
    /// `None` when the source does not say who promises the value.
    pub basis: Option<Basis>,
    pub content: Content,
    pub when: BTreeMap<String, When>,
    pub state: State,
    /// Where the source says it.
    pub at: String,
}

/// A class a source puts the part in. Several can hold at once, also of one schema.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Classification {
    pub schema: String,
    pub class: String,
    pub source: String,
}

/// What the source states and no trait has a place for.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Open {
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: String,
    pub title: String,
    /// Hash of the document it was written down from.
    pub document: Option<String>,
    pub nodes: Vec<Node>,
    pub statements: Vec<Statement>,
    pub classes: Vec<Classification>,
    pub open: Vec<Open>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    id: String,
    title: String,
    document: Option<String>,
    #[serde(default)]
    class: Vec<Classification>,
    #[serde(default)]
    node: Vec<FileNode>,
    /// `[number, name, electrical type]`, each a terminal of the part.
    #[serde(default)]
    terminals: Vec<(String, String, String)>,
    #[serde(default)]
    statement: Vec<FileStatement>,
    #[serde(default)]
    open: Vec<Open>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileNode {
    id: String,
    level: Level,
    parent: Option<String>,
    name: Option<String>,
    #[serde(default)]
    traits: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileStatement {
    on: String,
    is: String,
    basis: Option<Basis>,
    min: Option<f64>,
    typ: Option<f64>,
    max: Option<f64>,
    nominal: Option<f64>,
    step: Option<f64>,
    unspecified: Option<f64>,
    tolerance: Option<Tolerance>,
    span: Option<Span>,
    #[serde(default)]
    allowed: Vec<f64>,
    #[serde(default)]
    words: Vec<String>,
    flag: Option<bool>,
    #[serde(default)]
    when: BTreeMap<String, When>,
    #[serde(default)]
    state: State,
    #[serde(default)]
    at: String,
}

impl FileStatement {
    fn content(self) -> Content {
        if let Some(f) = self.flag {
            return Content::Flag(f);
        }
        if !self.words.is_empty() {
            return Content::Words(self.words);
        }
        Content::Numbers(Numbers {
            at: [
                (Position::Min, self.min),
                (Position::Typ, self.typ),
                (Position::Max, self.max),
                (Position::Nominal, self.nominal),
                (Position::Step, self.step),
                (Position::Unspecified, self.unspecified),
            ]
            .into_iter()
            .filter_map(|(p, v)| v.map(|v| (p, v)))
            .collect(),
            tolerance: self.tolerance,
            span: self.span,
            allowed: self.allowed,
        })
    }
}

/// Id of the node every part has.
pub const ROOT: &str = "part";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// A part without it is described only in part: `linear_regulator` without a terminal for `output`.
    Incomplete(String),
    Conflict(String),
    /// Neither, but a source should be asked.
    Doubt(String),
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Finding::Incomplete(t) => write!(f, "incomplete: {t}"),
            Finding::Conflict(t) => write!(f, "conflict: {t}"),
            Finding::Doubt(t) => write!(f, "doubt: {t}"),
        }
    }
}

/// A limit that holds for a node, and the node it was stated on.
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub basis: Option<Basis>,
    pub position: Position,
    pub value: f64,
    pub stated_on: String,
}

impl Part {
    pub fn load(lib: &Library, path: &Path) -> Result<Part, Error> {
        Part::build(lib, crate::read_toml(path)?)
    }

    pub fn parse(lib: &Library, text: &str) -> Result<Part, Error> {
        let file = toml::from_str(text).map_err(|e| Error::Toml("text".into(), Box::new(e)))?;
        Part::build(lib, file)
    }

    fn build(lib: &Library, f: File) -> Result<Part, Error> {
        let mut nodes: Vec<Node> = Vec::new();
        if !f.node.iter().any(|n| n.id == ROOT) {
            nodes.push(Node {
                id: ROOT.into(),
                level: Level::Part,
                parent: None,
                name: None,
                kind: None,
                traits: BTreeMap::new(),
            });
        }
        nodes.extend(f.node.into_iter().map(|n| Node {
            parent: n.parent.or((n.id != ROOT).then(|| ROOT.to_owned())),
            id: n.id,
            level: n.level,
            name: n.name,
            kind: None,
            traits: n.traits,
        }));
        for (number, name, kind) in f.terminals {
            // A terminal that carries traits of its own is written as a node too.
            if let Some(n) = nodes.iter_mut().find(|n| n.id == number) {
                n.name = Some(name);
                n.kind = Some(kind);
                n.traits.entry("terminal".into()).or_default();
                continue;
            }
            nodes.push(Node {
                id: number,
                level: Level::Terminal,
                parent: Some(ROOT.into()),
                name: Some(name),
                kind: Some(kind),
                traits: BTreeMap::from([("terminal".to_owned(), BTreeMap::new())]),
            });
        }
        let mut statements = Vec::new();
        let mut wrong = Vec::new();
        for s in f.statement {
            let Some((param, _)) = lib.resolve(&s.is) else {
                wrong.push(format!("{}: no parameter {}", f.id, s.is));
                continue;
            };
            let mut when = BTreeMap::new();
            for (name, value) in &s.when {
                match lib.condition(&s.is, name) {
                    Some(c) => {
                        when.insert(c, value.clone());
                    }
                    None => wrong.push(format!("{}: {} has no condition {name}", f.id, s.is)),
                }
            }
            statements.push(Statement {
                on: s.on.clone(),
                param,
                basis: s.basis,
                when,
                state: s.state,
                at: s.at.clone(),
                content: s.content(),
            });
        }
        let part = Part {
            id: f.id,
            title: f.title,
            document: f.document,
            nodes,
            statements,
            classes: f.class,
            open: f.open,
        };
        wrong.extend(part.malformed(lib));
        if wrong.is_empty() {
            Ok(part)
        } else {
            Err(Error::Data(wrong.join("\n")))
        }
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Every trait of the part with those it specialises.
    pub fn traits<'a>(&'a self, lib: &'a Library) -> Vec<&'a str> {
        let mut out: Vec<&str> = self
            .nodes
            .iter()
            .flat_map(|n| n.traits.keys())
            .flat_map(|t| lib.line(t))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Nodes that carry a trait or a special kind of it.
    pub fn with<'a>(&'a self, lib: &'a Library, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.nodes
            .iter()
            .filter(move |n| n.traits.keys().any(|t| lib.is_a(t, name)))
    }

    /// What makes the description unreadable: names that lead nowhere, a value of another kind.
    fn malformed(&self, lib: &Library) -> Vec<String> {
        let mut out = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if self.nodes[..i].iter().any(|m| m.id == n.id) {
                out.push(format!("{}: node {} twice", self.id, n.id));
            }
            if n.parent.as_ref().is_some_and(|p| self.node(p).is_none()) {
                out.push(format!("{}: {} has no parent", self.id, n.id));
            }
            for (t, roles) in &n.traits {
                let Some(def) = lib.get(t) else {
                    out.push(format!("{}: no trait {t}", self.id));
                    continue;
                };
                if !def.level.contains(&n.level) {
                    out.push(format!("{}: {t} does not sit on a {:?}", self.id, n.level));
                }
                let known = lib.roles(t);
                for (r, bound) in roles {
                    if !known.contains_key(r.as_str()) {
                        out.push(format!("{}: {t} has no role {r}", self.id));
                    }
                    for b in bound.iter().filter(|b| self.node(b).is_none()) {
                        out.push(format!(
                            "{}: {t}.{r} is bound to {b}, which is not there",
                            self.id
                        ));
                    }
                }
            }
        }
        for s in &self.statements {
            let at = format!("{}: {} on {}", self.id, s.param, s.on);
            let Some(node) = self.node(&s.on) else {
                out.push(format!("{at}: no such node"));
                continue;
            };
            let (owner, _) = s.param.split_once('.').unwrap_or_default();
            let Some((_, p)) = lib.resolve(&s.param) else {
                continue;
            };
            if !p.inherits && !node.traits.keys().any(|t| lib.is_a(t, owner)) {
                out.push(format!("{at}: the node has no {owner}"));
            }
            let fits = match (&s.content, p.kind()) {
                _ if s.state != State::Stated => true,
                (Content::Numbers(n), Kind::Number(_) | Kind::Count | Kind::Any) => {
                    !n.at.is_empty() || n.span.is_some() || !n.allowed.is_empty()
                }
                (Content::Words(_), Kind::Word | Kind::Designation) => true,
                (Content::Flag(_), Kind::Flag) => true,
                _ => false,
            };
            if !fits {
                out.push(format!("{at}: {:?} is no {:?}", s.content, p.kind()));
            }
        }
        out
    }

    /// The nodes whose statements hold for `node`, the nearest first: itself, the groups it is a member of, what
    /// contains it.
    fn above<'a>(&'a self, node: &'a str) -> Vec<Vec<&'a str>> {
        let mut out = vec![vec![node]];
        let groups: Vec<&str> = self
            .nodes
            .iter()
            .filter(|g| g.level == Level::Group)
            .filter(|g| {
                g.traits
                    .values()
                    .flat_map(|r| r.values().flatten())
                    .any(|m| m == node)
            })
            .map(|g| g.id.as_str())
            .collect();
        if !groups.is_empty() {
            out.push(groups);
        }
        let mut at = self.node(node).and_then(|n| n.parent.as_deref());
        while let Some(p) = at {
            out.push(vec![p]);
            at = self.node(p).and_then(|n| n.parent.as_deref());
        }
        out
    }

    /// The limits of a parameter that hold for a node. A nearer statement replaces a farther one position by
    /// position; two groups that disagree are a conflict and both are returned as findings.
    pub fn limits(&self, node: &str, param: &str) -> (Vec<Limit>, Vec<Finding>) {
        let mut found: Vec<Limit> = Vec::new();
        let mut conflicts = Vec::new();
        for ring in self.above(node) {
            let mut here: Vec<Limit> = Vec::new();
            for s in &self.statements {
                let Content::Numbers(n) = &s.content else {
                    continue;
                };
                if s.param != param || !ring.contains(&s.on.as_str()) {
                    continue;
                }
                for (p, v) in &n.at {
                    let l = Limit {
                        basis: s.basis,
                        position: *p,
                        value: *v,
                        stated_on: s.on.clone(),
                    };
                    if found
                        .iter()
                        .any(|f| f.basis == l.basis && f.position == l.position)
                    {
                        continue;
                    }
                    if let Some(other) = here
                        .iter()
                        .find(|h| h.basis == l.basis && h.position == l.position && h.value != l.value)
                    {
                        conflicts.push(Finding::Conflict(format!(
                            "{param} of {node}: {} says {}, {} says {}",
                            other.stated_on, other.value, l.stated_on, l.value
                        )));
                    }
                    here.push(l);
                }
            }
            found.extend(here);
        }
        (found, conflicts)
    }

    /// Roles, exclusions, order of positions and statements that contradict each other.
    pub fn check(&self, lib: &Library) -> Vec<Finding> {
        let mut out = Vec::new();
        for n in &self.nodes {
            for (t, bound) in &n.traits {
                self.check_roles(lib, n, t, bound, &mut out);
                for other in n.traits.keys().filter(|o| *o != t) {
                    let excluded = lib
                        .line(t)
                        .iter()
                        .filter_map(|x| lib.get(x))
                        .flat_map(|x| &x.excludes)
                        .any(|x| lib.is_a(other, x));
                    if excluded {
                        out.push(Finding::Conflict(format!(
                            "{}: {t} and {other} exclude each other",
                            n.id
                        )));
                    }
                }
            }
        }
        for (i, s) in self.statements.iter().enumerate() {
            let Some((_, p)) = lib.resolve(&s.param) else {
                continue;
            };
            if let Content::Numbers(n) = &s.content
                && !n.ordered()
            {
                out.push(Finding::Conflict(format!(
                    "{} on {}: positions out of order",
                    s.param, s.on
                )));
            }
            for c in missing_conditions(lib, s, p) {
                out.push(Finding::Doubt(format!(
                    "{} on {} does not say at which {c}",
                    s.param, s.on
                )));
            }
            for other in &self.statements[..i] {
                if s.typical_outside(other) || other.typical_outside(s) {
                    out.push(Finding::Doubt(format!(
                        "{} on {}: the typical value lies outside the guaranteed limit",
                        s.param, s.on
                    )));
                }
                if s.contradicts(other) {
                    out.push(Finding::Conflict(format!(
                        "{} on {}: {:?} and {:?}",
                        s.param, s.on, other.content, s.content
                    )));
                }
            }
        }
        out
    }

    fn check_roles(
        &self,
        lib: &Library,
        node: &Node,
        name: &str,
        bound: &BTreeMap<String, Vec<String>>,
        out: &mut Vec<Finding>,
    ) {
        for (r, role) in lib.roles(name) {
            let nodes: Vec<&Node> = lib
                .role_names(name, r)
                .iter()
                .filter_map(|n| bound.get(*n))
                .flatten()
                .filter_map(|b| self.node(b))
                .collect();
            let count = nodes.len() as u32;
            let at = format!("{}: {name}.{r}", node.id);
            if count < role.min {
                out.push(Finding::Incomplete(format!(
                    "{at} is bound to {count} of at least {}",
                    role.min
                )));
            }
            if role.max.is_some_and(|m| count > m) {
                out.push(Finding::Conflict(format!("{at} is bound to {count} nodes")));
            }
            for b in nodes {
                if role.level.is_some_and(|l| l != b.level) {
                    out.push(Finding::Conflict(format!(
                        "{at} is bound to {}, a {:?}",
                        b.id, b.level
                    )));
                }
                if let Some(c) = &role.carries
                    && !b.traits.keys().any(|t| lib.is_a(t, c))
                {
                    out.push(Finding::Incomplete(format!("{at}: {} has no {c}", b.id)));
                }
                if let Some(k) = &b.kind {
                    if role.not.contains(k) || k == "not_connected" {
                        out.push(Finding::Conflict(format!(
                            "{at} is bound to {}, which is {k}",
                            b.id
                        )));
                    } else if !role.types.is_empty() && k != "passive" && !role.types.contains(k) {
                        out.push(Finding::Doubt(format!("{at} is bound to {}, which is {k}", b.id)));
                    }
                }
            }
        }
    }
}

fn missing_conditions(lib: &Library, s: &Statement, p: &Param) -> Vec<String> {
    if s.state != State::Stated {
        return Vec::new();
    }
    p.conditions
        .iter()
        .filter_map(|c| lib.condition(&s.param, c))
        .filter(|c| !s.when.contains_key(c))
        .collect()
}

impl Statement {
    /// Two statements can only contradict each other on one subject and basis, under conditions of which none has
    /// two values. One that leaves a condition out can confirm the other, not contradict it.
    pub fn contradicts(&self, other: &Statement) -> bool {
        if (&self.on, &self.param, self.basis, &self.when)
            != (&other.on, &other.param, other.basis, &other.when)
            || self.state != State::Stated
            || other.state != State::Stated
        {
            return false;
        }
        match (&self.content, &other.content) {
            (Content::Numbers(a), Content::Numbers(b)) => a.disagrees(b, SAME),
            (Content::Flag(a), Content::Flag(b)) => a != b,
            // Two sources word one thing differently.
            _ => false,
        }
    }

    /// Two bases on one subject may differ, but what is typical cannot lie outside what is guaranteed. A sheet whose
    /// text and table were not changed together does that, and only a person can say which of them holds.
    fn typical_outside(&self, limit: &Statement) -> bool {
        if self.basis != Some(Basis::Typical)
            || limit.basis != Some(Basis::Guaranteed)
            || (&self.on, &self.param, &self.when) != (&limit.on, &limit.param, &limit.when)
        {
            return false;
        }
        let (Content::Numbers(t), Content::Numbers(g)) = (&self.content, &limit.content) else {
            return false;
        };
        t.get(Position::Typ).is_some_and(|typ| {
            g.get(Position::Max).is_some_and(|m| typ > m) || g.get(Position::Min).is_some_and(|m| typ < m)
        })
    }
}
