//! A part in the words of another schema, with what did not get there. The way back uses only what the view holds, so
//! the difference to the start is the loss of the schema and not of our memory.

use crate::axes::{Basis, Numbers, Position};
use crate::mapping::{Combination, FeatureRule, Formula, Mapping, Relation, UnitDef, Units};
use crate::name::tokens;
use crate::part::{Content, Part, State, Statement, When};
use crate::propose::default_position;
use crate::schema::{Form, Schema, Slot};
use crate::traits::Library;
use serde::Serialize;
use std::collections::BTreeSet;
use zs_model::Unit;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Cell {
    Number(f64),
    Range(Option<f64>, Option<f64>),
    /// Id in the schema's list, or free text.
    Word {
        id: Option<String>,
        text: String,
    },
    Flag(bool),
}

#[derive(Clone, Debug, Serialize)]
pub struct Row {
    pub feature: String,
    pub name: String,
    pub unit: Option<String>,
    pub cell: Cell,
    pub relation: Relation,
    #[serde(skip)]
    from: Vec<usize>,
}

/// Why a statement of the part is not in the view, or only in part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Loss {
    pub statement: String,
    pub what: String,
    /// The value itself is gone, not only what stood beside it.
    pub whole: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct View {
    pub schema: String,
    pub class: String,
    pub rows: Vec<Row>,
    /// Features of the class the part says nothing for.
    pub empty: Vec<String>,
    /// Features nobody mapped.
    pub unmapped: Vec<String>,
    pub lost: Vec<Loss>,
}

pub fn view(
    lib: &Library,
    units: &Units,
    part: &Part,
    schema: &Schema,
    mapping: &Mapping,
    class: &str,
) -> Option<View> {
    let c = schema.classes.get(class)?;
    let mut v = View {
        schema: schema.id.clone(),
        class: class.to_owned(),
        rows: Vec::new(),
        empty: Vec::new(),
        unmapped: Vec::new(),
        lost: Vec::new(),
    };
    for slot in &c.slots {
        let name = schema.feature(&slot.feature).to_owned();
        let Some(rule) = mapping
            .slot(lib, units, class, slot)
            .filter(|r| r.relation != Relation::Unmapped)
        else {
            v.unmapped.push(name);
            continue;
        };
        match fill(lib, units, part, schema, slot, rule) {
            Some((cell, from)) => v.rows.push(Row {
                feature: slot.feature.clone(),
                name,
                unit: slot.unit.clone(),
                cell,
                relation: rule.relation,
                from,
            }),
            None => v.empty.push(name),
        }
    }
    v.lost = losses(lib, units, part, schema, mapping, &v);
    Some(v)
}

fn fill(
    lib: &Library,
    units: &Units,
    part: &Part,
    schema: &Schema,
    slot: &Slot,
    rule: &FeatureRule,
) -> Option<(Cell, Vec<usize>)> {
    if let Some(Formula::Count { of, bound, free }) = rule.formula() {
        let n = part
            .nodes
            .iter()
            .flat_map(|n| &n.traits)
            .filter(|(t, roles)| {
                let has = |r: &String| roles.get(r).is_some_and(|b| !b.is_empty());
                lib.is_a(t, &of) && bound.iter().all(has) && !free.iter().any(has)
            })
            .count();
        // No such node at all is no statement; `0 changeover contacts` of a relay with others is one.
        return part
            .with(lib, &of)
            .next()
            .is_some()
            .then_some((Cell::Number(n as f64), Vec::new()));
    }
    let to = rule.to.as_deref()?;
    let hits: Vec<(usize, &Statement)> = part
        .statements
        .iter()
        .enumerate()
        .filter(|(_, s)| s.param == to && s.state == State::Stated)
        .filter(|(_, s)| rule.basis.is_none_or(|b| s.basis == Some(b)))
        .filter(|(_, s)| agrees(rule, s))
        .filter(|(_, s)| about(part, rule.on.as_deref(), &s.on))
        .collect();
    let unit = slot.unit.as_ref().and_then(|u| units.get(u));
    let mut out: Option<(Cell, Vec<usize>)> = None;
    for (i, s) in hits {
        let Some(cell) = cell(schema, slot, rule, unit, s) else {
            continue;
        };
        match &mut out {
            None => out = Some((cell, vec![i])),
            // Two contacts with one rating fill one cell; the second of two different values is lost.
            Some((c, from)) if *c == cell => from.push(i),
            Some(_) => {}
        }
    }
    out
}

/// `Material inlay` is the material of the inlay; plain `Material` is not that of any piece.
fn about(part: &Part, piece: Option<&str>, node: &str) -> bool {
    let Some(n) = part.node(node) else {
        return false;
    };
    match piece {
        Some(p) => n.name.as_deref().is_some_and(|name| tokens(name) == tokens(p)),
        None => !n.traits.contains_key("component"),
    }
}
/// A feature for direct current takes no value stated for alternating current, nor one that does not say.
fn agrees(rule: &FeatureRule, s: &Statement) -> bool {
    rule.when
        .iter()
        .filter(|(k, _)| *k != "standard")
        .all(|(_, want)| {
            let want = tokens(want);
            s.when
                .values()
                .any(|w| matches!(w, When::Word(t) if tokens(t).iter().any(|t| want.contains(t))))
        })
}

fn out(x: f64, unit: Option<&UnitDef>) -> f64 {
    // Twelve digits hide the error of the factor and keep every digit a sheet prints.
    let v = unit.map_or(x, |u| x / u.times);
    format!("{v:.12e}").parse().unwrap_or(v)
}

fn cell(
    schema: &Schema,
    slot: &Slot,
    rule: &FeatureRule,
    unit: Option<&UnitDef>,
    s: &Statement,
) -> Option<Cell> {
    if slot.unit.is_some() && unit.is_none() {
        return None;
    }
    match (&s.content, slot.form) {
        (Content::Numbers(n), Form::Number) => {
            let x = match rule.position {
                Some(p) => n.get(p),
                None => default_position(rule.basis).iter().find_map(|p| n.get(*p)),
            }?;
            Some(Cell::Number(out(x, unit)))
        }
        (Content::Numbers(n), Form::Range) => {
            let one = default_position(rule.basis).iter().find_map(|p| n.get(*p));
            let end = |p| n.get(p).map(|x| out(x, unit));
            match (end(Position::Min), end(Position::Max), one) {
                (None, None, None) => None,
                (None, None, Some(x)) => Some(Cell::Range(Some(out(x, unit)), Some(out(x, unit)))),
                (a, b, _) => Some(Cell::Range(a, b)),
            }
        }
        (Content::Words(w), Form::Word) => {
            let text = w.join(", ");
            if slot.values.is_empty() {
                return Some(Cell::Word { id: None, text });
            }
            let id = w.iter().find_map(|w| {
                let mine = tokens(w);
                slot.values.iter().find(|v| {
                    rule.values.get(*v).is_some_and(|t| tokens(t) == mine)
                        || schema.values.get(*v).is_some_and(|t| tokens(t) == mine)
                })
            })?;
            Some(Cell::Word {
                text: schema.values.get(id)?.clone(),
                id: Some(id.clone()),
            })
        }
        // ETIM writes `M3` as the number 3.
        (Content::Words(w), Form::Number) if slot.unit.is_none() => {
            let digits: String = w
                .first()?
                .trim_start_matches(|c: char| !c.is_ascii_digit())
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            digits.parse().ok().map(Cell::Number)
        }
        (Content::Words(w), Form::Flag) => match rule.formula()? {
            Formula::Says(word) => {
                let word = tokens(&word);
                Some(Cell::Flag(
                    w.iter().any(|w| tokens(w).iter().any(|t| word.contains(t))),
                ))
            }
            Formula::Count { .. } => None,
        },
        (Content::Flag(f), Form::Flag) => Some(Cell::Flag(*f)),
        _ => None,
    }
}

/// What the view alone says about a parameter.
#[derive(Clone, Debug)]
struct Back {
    basis: Option<Basis>,
    content: Option<Content>,
    conditions: bool,
}

fn back(schema: &Schema, units: &Units, mapping: &Mapping, v: &View, row: &Row) -> Option<Back> {
    let rule = mapping.feature(&v.class, &row.feature)?;
    let unit: Option<&UnitDef> = row.unit.as_ref().and_then(|u| units.get(u));
    let times = |x: &f64| unit.map_or(*x, |u| x * u.times);
    let content = match &row.cell {
        Cell::Number(x) => {
            let p = rule.position.unwrap_or(Position::Nominal);
            Some(Content::Numbers(Numbers::one(p, times(x))))
        }
        Cell::Range(a, b) => Some(Content::Numbers(Numbers {
            at: [(Position::Min, a), (Position::Max, b)]
                .into_iter()
                .filter_map(|(p, x)| x.as_ref().map(|x| (p, times(x))))
                .collect(),
            ..Numbers::default()
        })),
        Cell::Word { id, text } => {
            let ours = id
                .as_ref()
                .and_then(|id| rule.values.get(id).or_else(|| schema.values.get(id)));
            Some(Content::Words(vec![ours.unwrap_or(text).clone()]))
        }
        Cell::Flag(f) => (rule.relation != Relation::Derived).then_some(Content::Flag(*f)),
    };
    Some(Back {
        // A drawing fixes a length; a name that says nothing about it loses nothing.
        basis: rule.basis.or_else(|| {
            let length = unit.is_none_or(|u| {
                matches!(
                    u.unit,
                    Unit::Metre | Unit::SquareMetre | Unit::Degree | Unit::Kilogram
                )
            });
            length.then_some(Basis::ByDesign)
        }),
        content,
        conditions: !rule.when.is_empty(),
    })
}

fn losses(
    lib: &Library,
    units: &Units,
    part: &Part,
    schema: &Schema,
    mapping: &Mapping,
    v: &View,
) -> Vec<Loss> {
    let mut out = Vec::new();
    for (i, s) in part.statements.iter().enumerate() {
        if s.state != State::Stated {
            continue;
        }
        let statement = describe(s);
        let mut whole = |what: &str| {
            out.push(Loss {
                statement: statement.clone(),
                what: what.to_owned(),
                whole: true,
            });
        };
        let backs: Vec<Back> = v
            .rows
            .iter()
            .filter(|r| r.from.contains(&i))
            .filter_map(|r| back(schema, units, mapping, v, r))
            .collect();
        if backs.is_empty() {
            let slots = &schema.classes[&v.class].slots;
            let place = slots.iter().any(|slot| {
                mapping
                    .feature(&v.class, &slot.feature)
                    .and_then(|r| r.to.as_ref())
                    == Some(&s.param)
            });
            whole(if place {
                "the feature is there, but not for this basis, position, word or node"
            } else {
                "no feature for it"
            });
            continue;
        }
        let mut lost: BTreeSet<String> = BTreeSet::new();
        if !backs.iter().any(|b| b.basis == s.basis) {
            lost.insert("basis".into());
        }
        if !s.when.is_empty() && !backs.iter().any(|b| b.conditions) {
            lost.insert("conditions".into());
        }
        let (owner, _) = s.param.split_once('.').unwrap_or_default();
        if part.with(lib, owner).count() > 1 {
            lost.insert("which node".into());
        }
        if let Content::Numbers(n) = &s.content {
            for (p, x) in &n.at {
                let kept = backs.iter().any(|b| {
                    matches!(&b.content, Some(Content::Numbers(m))
                        if m.at.iter().any(|(q, y)| q == p && (x - y).abs() <= x.abs() * 1e-9))
                });
                if !kept {
                    lost.insert(format!("{p:?}").to_lowercase());
                }
            }
            for (there, what) in [
                (n.tolerance.is_some(), "tolerance"),
                (n.span.is_some(), "span"),
                (!n.allowed.is_empty(), "allowed values"),
            ] {
                if there {
                    lost.insert(what.into());
                }
            }
        }
        if let Content::Words(w) = &s.content {
            let kept = backs.iter().any(|b| {
                matches!(&b.content, Some(Content::Words(m)) if tokens(&m.join(", ")) == tokens(&w.join(", ")))
            });
            if !kept {
                lost.insert("the word".into());
            }
        }
        if !lost.is_empty() {
            out.push(Loss {
                statement,
                what: lost.into_iter().collect::<Vec<_>>().join(", "),
                whole: false,
            });
        }
    }
    for o in &part.open {
        out.push(Loss {
            statement: format!("{}: {}", o.name, o.text),
            what: "already open in ours".into(),
            whole: true,
        });
    }
    out
}

/// `linear_regulator.dropout on reg, guaranteed: max 0.4`.
pub fn describe(s: &Statement) -> String {
    let value = match &s.content {
        Content::Numbers(n) => {
            let mut parts: Vec<String> =
                n.at.iter()
                    .map(|(p, x)| format!("{} {x}", format!("{p:?}").to_lowercase()))
                    .collect();
            if let Some(t) = &n.tolerance {
                parts.push(format!(
                    "+{} -{}{}",
                    t.plus,
                    t.minus,
                    if t.relative { " %" } else { "" }
                ));
            }
            if let Some(s) = &n.span {
                parts.push(format!("orderable {} to {}", s.min, s.max));
            }
            if !n.allowed.is_empty() {
                parts.push(format!("one of {:?}", n.allowed));
            }
            parts.join(", ")
        }
        Content::Words(w) => w.join(", "),
        Content::Flag(f) => f.to_string(),
    };
    let when: Vec<String> = s.when.iter().map(|(k, v)| format!("{k} {v:?}")).collect();
    let basis = s.basis.map_or("no basis", Basis::name);
    let at = if when.is_empty() {
        String::new()
    } else {
        format!(" at {}", when.join(", "))
    };
    format!("{} on {}, {basis}: {value}{at}", s.param, s.on)
}

/// Two classes of a part whose traits cannot stand together, on one node or by what each class needs.
pub fn classes_against(
    lib: &Library,
    part: &Part,
    mapping_of: &dyn Fn(&str, &str) -> Option<Combination>,
) -> Vec<String> {
    let mut out = Vec::new();
    let traits = part.traits(lib);
    let mut known: Vec<(String, Combination)> = Vec::new();
    for c in &part.classes {
        let name = format!("{} {} (by {})", c.schema, c.class, c.source);
        let Some(combination) = mapping_of(&c.schema, &c.class) else {
            out.push(format!("{name}: no mapping, nothing to compare"));
            continue;
        };
        if !combination.holds(&traits) {
            let missing: Vec<String> = combination
                .needs
                .iter()
                .filter(|any| !any.iter().any(|t| traits.contains(&t.as_str())))
                .map(|any| any.join("|"))
                .collect();
            out.push(format!("{name}: the part has no {}", missing.join(", ")));
        }
        known.push((name, combination));
    }
    for (i, (a, x)) in known.iter().enumerate() {
        for (b, y) in &known[..i] {
            // Only what a class cannot do without speaks against the other.
            let single = |c: &Combination| -> Vec<String> {
                c.needs
                    .iter()
                    .filter(|n| n.len() == 1)
                    .flatten()
                    .cloned()
                    .collect()
            };
            for t in single(x) {
                for u in single(y) {
                    if excludes(lib, &t, &u) || excludes(lib, &u, &t) {
                        out.push(format!("{b} needs {u}, {a} needs {t}: they exclude each other"));
                    }
                }
            }
        }
    }
    out
}

fn excludes(lib: &Library, a: &str, b: &str) -> bool {
    lib.line(a)
        .iter()
        .filter_map(|t| lib.get(t))
        .flat_map(|t| &t.excludes)
        .any(|x| lib.is_a(b, x))
}
