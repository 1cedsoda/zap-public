//! What a component drafted from a datasheet says, fact by fact, each with the page and the words it was read from. The
//! form of a draft is a plain component (spec section 10.8):
//!
//! - it states `provenance(source: "datasheet", .., hash: "<SHA-256 of the PDF>")`;
//! - every fact names its page and words of one line there: `because: "ds page 3: Power Supply Voltage"`, several joined
//!   with `; `. Where a parameter or a port has no `because`, a `///` line above it says it;
//! - a pin the datasheet calls otherwise is named in a line above `pads`: `/// pwr.vcc is V+, pwr.gnd is GND`.
//!
//! Everything a component states is a fact, also what has no number in it: a wrong wiring of a model is as wrong as a wrong
//! limit.

use zap_base::diag::{FileId, Span};
use zap_syntax::ast::{
    Arg, BinaryOp, EntryKind, Expr, ExprKind, Module, Param, Stmt, StmtKind, StringPart, UnaryOp,
};

/// What `provenance` names as the source of a draft.
pub const SOURCE: &str = "datasheet";

/// Which end of a range a number is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Min,
    Max,
    Typical,
    /// A single value.
    Exact,
    /// What stands behind `±`.
    Tolerance,
}

/// A number with a unit in a fact.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    /// The argument it belongs to (`voltage`); empty outside of one.
    pub field: String,
    pub bound: Bound,
    pub value: f64,
    /// The unit as written.
    pub unit: String,
    /// As written.
    pub text: String,
}

/// A page, counted as the PDF counts them, and words that stand on one line of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub page: u32,
    pub words: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Manufacturer and number.
    Part,
    Package,
    Pads,
    /// Any other parameter.
    Param,
    /// `require(..)`; of the absolute maximum ratings or not.
    Require {
        is_absolute: bool,
    },
    Provide,
    Out,
    Port,
    /// Models, wiring and whatever else a component states.
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub kind: Kind,
    /// The parameter, pin or value it is about.
    pub subject: String,
    /// The statement and its reference on one line: what a person confirms. Any change of it is another fact.
    pub text: String,
    pub span: Span,
    pub references: Vec<Reference>,
    /// It says something that has to stand on a page. Wiring and what a pin is follow from the rest.
    pub needs_page: bool,
    pub claims: Vec<Claim>,
}

/// A pin with its pads and the name that the datasheet has for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// As the component has it (`pwr.vcc`).
    pub path: String,
    pub name: String,
    pub pads: Vec<String>,
}

/// What a pin is for, as its port says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Supply,
    Return,
    Output,
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub component: String,
    /// The SHA-256 of the PDF.
    pub hash: String,
    pub url: String,
    /// What `provenance` calls the part.
    pub id: String,
    pub mpn: String,
    pub pins: Vec<Pin>,
    pub facts: Vec<Fact>,
}

/// The components of `text` that were drafted from a datasheet.
pub fn drafts(file: FileId, text: &str) -> Vec<Draft> {
    let parsed = zap_syntax::parse(file, text).ast();
    let modules = parsed.stmts.iter().filter_map(|stmt| match &stmt.kind {
        StmtKind::Module(module) => Some(module),
        _ => None,
    });
    modules.filter_map(|module| draft(module, text)).collect()
}

/// The pads of the first component in `text`, a module that was taken over from a library, with the names of their pins.
pub fn pads(text: &str) -> Vec<(String, String)> {
    let parsed = zap_syntax::parse(FileId(0), text).ast();
    let params = parsed.stmts.iter().find_map(|stmt| match &stmt.kind {
        StmtKind::Module(module) if module.kind.name == "component" => module.params.as_ref(),
        _ => None,
    });
    let pads = params
        .into_iter()
        .flatten()
        .filter(|p| p.name.as_ref().is_some_and(|n| n.name == "pads"));
    let values = pads.filter_map(|p| p.default.as_ref());
    // A name in Zap has no sign: `V+` of the library is `v_p`.
    let signed = |name: String| match (name.strip_suffix("_p"), name.strip_suffix("_n")) {
        (Some(name), _) => format!("{name}+"),
        (_, Some(name)) => format!("{name}-"),
        _ => name,
    };
    values
        .flat_map(|value| pins(value, text, ""))
        .flat_map(|pin| {
            let name = signed(pin.path);
            // A name that is on several pads has the pad behind it.
            let own = move |pad: String| {
                let plain = name.strip_suffix(&format!("_{pad}")).unwrap_or(&name).to_owned();
                (pad, plain)
            };
            pin.pads.into_iter().map(own)
        })
        .collect()
}

/// `None` for a component that is no draft.
fn draft(module: &Module, source: &str) -> Option<Draft> {
    let stmts = module.body.stmts();
    let origin = stmts.iter().find_map(|stmt| {
        let args = call(stmt, "provenance")?;
        (string(argument(args, "source")?) == SOURCE).then_some(args)
    })?;
    let said = |name: &str| argument(origin, name).map(string).unwrap_or_default();
    let mut draft = Draft {
        component: module.name.name.clone(),
        hash: said("hash").trim_start_matches("sha256:").to_ascii_lowercase(),
        url: said("url"),
        id: said("id"),
        ..Draft::default()
    };
    for param in module.params.iter().flatten() {
        draft.param(param, source);
    }
    for stmt in stmts {
        draft.stmt(stmt, source);
    }
    Some(draft)
}

impl Draft {
    pub fn role(&self, pin: &Pin) -> Role {
        let (port, member) = pin.path.split_once('.').unwrap_or((&pin.path, ""));
        let mut ports = self
            .facts
            .iter()
            .filter(|f| f.kind == Kind::Port && f.subject == port);
        let text = ports.next().map_or("", |f| f.text.as_str());
        let mut words = text.split(|c: char| !c.is_alphanumeric());
        match member {
            "" if words.any(|w| w == "SupplyIn") => Role::Supply,
            "" if text.split_whitespace().any(|w| w == "Return") => Role::Return,
            "" if text.split_whitespace().any(|w| w == "Supply") => Role::Output,
            "vcc" => Role::Supply,
            "gnd" => Role::Return,
            _ => Role::Other,
        }
    }

    /// The kind of package in small letters, as a table has it in its head: `sot23`.
    pub fn package(&self) -> String {
        let fact = self.facts.iter().find(|f| f.kind == Kind::Package);
        let value = fact
            .and_then(|f| f.text.split_once('='))
            .map_or("", |(_, value)| value);
        let name = value.trim().chars().take_while(char::is_ascii_alphanumeric);
        name.map(|c| c.to_ascii_lowercase()).collect()
    }

    fn param(&mut self, param: &Param, source: &str) {
        let (Some(name), Some(value)) = (&param.name, &param.default) else {
            return;
        };
        let doc = param.doc.as_deref().unwrap_or_default();
        let kind = match name.name.as_str() {
            "part" => {
                self.mpn = entry(value, "mpn").map(string).unwrap_or_default();
                Kind::Part
            }
            "package" => Kind::Package,
            "pads" => {
                self.pins = pins(value, source, doc);
                Kind::Pads
            }
            _ => Kind::Param,
        };
        let mut claims = Vec::new();
        claim(value, "", Bound::Exact, source, &mut claims);
        self.facts.push(Fact {
            kind,
            subject: name.name.clone(),
            text: with_doc(slice(source, param.span), doc),
            span: param.span,
            needs_page: matches!(kind, Kind::Part | Kind::Package | Kind::Pads) || !claims.is_empty(),
            references: references(doc),
            claims,
        });
    }

    fn stmt(&mut self, stmt: &Stmt, source: &str) {
        let doc = stmt.doc.as_deref().unwrap_or_default();
        let mut claims = Vec::new();
        let mut reason = String::new();
        let mut has_functions = false;
        let (kind, subject) = match &stmt.kind {
            // What only says how far the draft is.
            _ if ["provenance", "limits", "maturity"]
                .iter()
                .any(|name| call(stmt, name).is_some()) =>
            {
                return;
            }
            StmtKind::Port(port) => {
                let is_plain = port.record.is_none() && port.attach.can.is_none();
                if is_plain && port.attach.is.is_empty() {
                    return;
                }
                has_functions = port.attach.can.is_some();
                for entry in port.record.iter().flat_map(|r| &r.entries) {
                    if let EntryKind::Named { name, value } = &entry.kind {
                        claim(value, &name.name, Bound::Exact, source, &mut claims);
                    }
                }
                (Kind::Port, port.name.name.clone())
            }
            StmtKind::Out(out) => {
                if let Some(value) = &out.value {
                    claim(value, &out.name.name, Bound::Exact, source, &mut claims);
                    if let ExprKind::Because { reason: said, .. } = &value.kind {
                        reason = string(said);
                    }
                }
                (Kind::Out, out.name.name.clone())
            }
            StmtKind::Expr(expr) => match &expr.kind {
                ExprKind::Call { callee, args } => {
                    for arg in args {
                        let name = arg.name.as_ref().map_or("", |n| n.name.as_str());
                        match name {
                            "because" => reason = string(&arg.value),
                            _ => claim(&arg.value, name, Bound::Exact, source, &mut claims),
                        }
                    }
                    let about = args.first().map(|a| slice(source, a.value.span).to_owned());
                    let level = argument(args, "level").map(|l| slice(source, l.span));
                    let kind = match slice(source, callee.span) {
                        "require" => Kind::Require {
                            is_absolute: level.is_some_and(|l| l.ends_with("abs_max")),
                        },
                        "provide" => Kind::Provide,
                        _ => Kind::Other,
                    };
                    (kind, about.unwrap_or_default())
                }
                _ => (Kind::Other, String::new()),
            },
            _ => (Kind::Other, String::new()),
        };
        // A model takes no `because`, so its page stands above it like that of a port.
        let doc = if reason.is_empty() { doc } else { "" };
        if reason.is_empty() {
            reason = doc.to_owned();
        }
        // The first line of a longer one does as its name.
        let text = with_doc(slice(source, stmt.span), doc);
        let subject = match subject.is_empty() {
            true => text.chars().take(40).collect(),
            false => subject,
        };
        self.facts.push(Fact {
            kind,
            subject,
            text,
            span: stmt.span,
            needs_page: has_functions || !claims.is_empty(),
            references: references(&reason),
            claims,
        });
    }
}

fn slice(source: &str, span: Span) -> &str {
    source
        .get(span.start as usize..span.end as usize)
        .unwrap_or_default()
}

/// `text` on one line, and the lines of `doc` that name a page or a pin.
fn with_doc(text: &str, doc: &str) -> String {
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = words(text);
    for line in doc.lines().filter(|l| l.contains(PAGE) || !aliases(l).is_empty()) {
        out.push_str(" /// ");
        out.push_str(&words(line));
    }
    out
}

/// The arguments of the statement `name(..)`.
fn call<'a>(stmt: &'a Stmt, name: &str) -> Option<&'a [Arg]> {
    let StmtKind::Expr(expr) = &stmt.kind else {
        return None;
    };
    let ExprKind::Call { callee, args } = &expr.kind else {
        return None;
    };
    let is_it = matches!(&callee.kind, ExprKind::Name(path) if path.last().is_some_and(|n| n.name == name));
    is_it.then_some(args)
}

fn argument<'a>(args: &'a [Arg], name: &str) -> Option<&'a Expr> {
    let mut named = args
        .iter()
        .filter(|a| a.name.as_ref().is_some_and(|n| n.name == name));
    named.next().map(|a| &a.value)
}

/// The value of a field of `S { name: value }`.
fn entry<'a>(value: &'a Expr, name: &str) -> Option<&'a Expr> {
    let ExprKind::With { record, .. } = &value.kind else {
        return None;
    };
    record.entries.iter().find_map(|entry| match &entry.kind {
        EntryKind::Named { name: n, value } if n.name == name => Some(value),
        _ => None,
    })
}

fn string(expr: &Expr) -> String {
    let ExprKind::String(parts) = &expr.kind else {
        return String::new();
    };
    let text = parts.iter().filter_map(|part| match part {
        StringPart::Text(text) => Some(text.as_str()),
        StringPart::Expr(_) => None,
    });
    text.collect()
}

const PAGE: &str = "ds page ";

/// `ds page 3: Supply Voltage; ds page 4: Output Voltage`, in one line or in several.
fn references(text: &str) -> Vec<Reference> {
    let mut out = Vec::new();
    for line in text.lines() {
        for part in line.split(PAGE).skip(1) {
            let digits = part.bytes().take_while(u8::is_ascii_digit).count();
            let (page, rest) = part.split_at(digits);
            let Ok(page) = page.parse() else { continue };
            let words = rest.strip_prefix(':').unwrap_or_default();
            out.push(Reference {
                page,
                words: words.trim().trim_end_matches(';').trim_end().to_owned(),
            });
        }
    }
    out
}

/// `pwr.vcc is V+, pwr.gnd is GND`; empty for any other line.
fn aliases(line: &str) -> Vec<(&str, &str)> {
    let pairs = line.trim().split(',').map(|part| {
        let (path, name) = part.trim().split_once(" is ")?;
        let is_word = |text: &str| !text.is_empty() && !text.contains(' ');
        (is_word(path) && is_word(name)).then_some((path, name))
    });
    pairs.collect::<Option<_>>().unwrap_or_default()
}

fn pins(value: &Expr, source: &str, doc: &str) -> Vec<Pin> {
    let names: Vec<(&str, &str)> = doc.lines().flat_map(aliases).collect();
    let ExprKind::Record(record) = &value.kind else {
        return Vec::new();
    };
    let pads = |value: &Expr| match &value.kind {
        ExprKind::List(items) => items
            .iter()
            .map(|i| slice(source, i.span).trim_matches('"').to_owned())
            .collect(),
        _ => vec![slice(source, value.span).trim_matches('"').to_owned()],
    };
    let pin = |path: String, value: &Expr| {
        let named = names.iter().find(|(p, _)| *p == path);
        let name = named.map_or_else(|| path.rsplit('.').next().unwrap_or(&path), |(_, name)| name);
        Pin {
            name: name.to_owned(),
            pads: pads(value),
            path,
        }
    };
    let entries = record.entries.iter().filter_map(|entry| match &entry.kind {
        EntryKind::Named { name, value } => Some(pin(name.name.clone(), value)),
        EntryKind::Keyed { key, value } => Some(pin(slice(source, key.span).to_owned(), value)),
        _ => None,
    });
    entries.collect()
}

/// The numbers with a unit in `expr`. What is computed counts by its parts: a draft writes `1.1mm + 1.6mm` with the numbers
/// of the drawing.
fn claim(expr: &Expr, field: &str, bound: Bound, source: &str, out: &mut Vec<Claim>) {
    let mut go = |expr: &Expr, bound: Bound| claim(expr, field, bound, source, out);
    match &expr.kind {
        ExprKind::Quantity { number, suffix } => {
            if let Ok(value) = number.replace('_', "").parse() {
                out.push(Claim {
                    field: field.to_owned(),
                    bound,
                    value,
                    unit: suffix.name.clone(),
                    text: slice(source, expr.span).to_owned(),
                });
            }
        }
        ExprKind::Unary { op, operand } => {
            let from = match op {
                UnaryOp::AtLeast => Bound::Min,
                UnaryOp::AtMost => Bound::Max,
                UnaryOp::Neg | UnaryOp::Not => bound,
            };
            go(operand, from);
            if *op == UnaryOp::Neg
                && let Some(last) = out.last_mut()
            {
                last.value = -last.value;
                last.text = format!("-{}", last.text);
            }
        }
        ExprKind::Binary { op, left, right, .. } => {
            let (l, r) = match op {
                BinaryOp::Range => (Bound::Min, Bound::Max),
                BinaryOp::PlusMinus => (bound, Bound::Tolerance),
                _ => (bound, bound),
            };
            go(left, l);
            go(right, r);
        }
        ExprKind::Tolerance { nominal, plus, minus } => {
            go(nominal, bound);
            go(plus, Bound::Tolerance);
            go(minus, Bound::Tolerance);
        }
        ExprKind::Prefer { value, .. } | ExprKind::Because { value, .. } => go(value, bound),
        ExprKind::Tuple(items) | ExprKind::List(items) => items.iter().for_each(|item| go(item, bound)),
        ExprKind::Call { args, .. } => {
            for arg in args {
                let name = arg.name.as_ref().map_or(field, |n| n.name.as_str());
                claim(&arg.value, name, bound, source, out);
            }
        }
        ExprKind::With { record, .. } | ExprKind::Record(record) => {
            for entry in &record.entries {
                match &entry.kind {
                    EntryKind::Named { name, value } => {
                        let (field, bound) = match name.name.as_str() {
                            "min" => (field, Bound::Min),
                            "max" => (field, Bound::Max),
                            "nominal" => (field, Bound::Typical),
                            other => (other, bound),
                        };
                        claim(value, field, bound, source, out);
                    }
                    EntryKind::Keyed { value, .. } | EntryKind::Value(value) => {
                        claim(value, field, bound, source, out);
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}
