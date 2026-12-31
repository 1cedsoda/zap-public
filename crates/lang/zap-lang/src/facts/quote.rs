//! `quote` modules (spec section 10.4): the price list of a provider, evaluated for one request.

use zap_base::diag::Span;
use zap_base::num::Nm;

use super::super::program::{DefId, DefKind};
use super::super::query::design::Design;
use super::super::query::eval::record;
use super::super::query::fragment::Finding;
use super::super::query::quantity::Quantity;
use super::super::query::value::Value;
use super::super::query::world::World;
use super::production::{Money, StageKind};
use super::read::Read;

/// The kind of the modules read here.
const KIND: &str = "quote";

/// What is asked of a provider: the fields of `std::production::QuoteRequest`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub quantity: u64,
    /// The sides with parts on them.
    pub sides: u64,
    /// Copper layers.
    pub layers: u64,
    /// Of one board, like the joints.
    pub parts: u64,
    pub unique_parts: u64,
    pub joints: u64,
    pub width: Nm,
    pub height: Nm,
}

/// What a price list says to one request, as `std::production::QuoteRules`, in USD.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub name: String,
    pub span: Span,
    pub setup: Money,
    pub per_board: Money,
    pub per_part: Money,
    pub per_unique_part: Money,
    pub per_joint: Money,
    pub stencil: Money,
    pub minimum: Money,
}

/// The price list called `name` for a stage: one of the project before one of its dependencies.
fn list(w: &World<'_>, name: &str, stage: StageKind) -> Option<DefId> {
    let p = w.program;
    let own = p.files.first().map(|f| &f.path.root);
    let fits = |def: &DefId| {
        let of = p.def(*def);
        of.kind == DefKind::Module
            && of.name == name
            && w.module(*def).is_some_and(|m| {
                let subject = m.subject.as_ref().and_then(|s| s.as_name());
                m.kind.name == KIND && subject.is_none_or(|s| s.name == stage.name())
            })
    };
    let mut all: Vec<DefId> = p.def_ids().filter(fits).collect();
    all.sort_by_key(|d| Some(&p.file(p.def(*d).file).path.root) != own);
    all.first().copied()
}

/// The rules of the price list `name` for `request`, with what is wrong with them; `None` without such a list.
pub(super) fn evaluated(
    read: &Read<'_, '_>,
    name: &str,
    stage: StageKind,
    request: &Request,
) -> Option<(Rules, Vec<Finding>)> {
    let def = list(read.w, name, stage)?;
    let count = |n: u64| Value::Int(i64::try_from(n).unwrap_or(i64::MAX));
    let names = [
        ("quantity", count(request.quantity)),
        ("sides", count(request.sides)),
        ("layers", count(request.layers)),
        ("parts", count(request.parts)),
        ("unique_parts", count(request.unique_parts)),
        ("joints", count(request.joints)),
        ("width", Quantity::nanometres(request.width).into()),
        ("height", Quantity::nanometres(request.height).into()),
    ];
    let (fields, findings) = record(read.w, def, &names);
    let money = |name: &str| {
        let field = fields.iter().find(|f| &*f.name == name);
        read.money(field.map(|f| &f.value))
    };
    let rules = Rules {
        name: name.to_owned(),
        span: read.w.program.def(def).span,
        setup: money("setup"),
        per_board: money("per_board"),
        per_part: money("per_part"),
        per_unique_part: money("per_unique_part"),
        per_joint: money("per_joint"),
        stencil: money("stencil"),
        minimum: money("minimum"),
    };
    Some((rules, findings))
}

/// What the price list `name` says to `request`, in the rates of the context of `design`. `None` without such a list,
/// and where one of its entries has no value: its finding stands with the design.
pub fn rules(
    w: &World<'_>,
    design: &Design,
    name: &str,
    stage: StageKind,
    request: &Request,
) -> Option<Rules> {
    w.set_rates(design.context.value("rates"));
    let (rules, findings) = evaluated(&Read::new(w, design), name, stage, request)?;
    findings.is_empty().then_some(rules)
}

/// Whether the program has a price list `name` for `stage`.
pub fn exists(w: &World<'_>, name: &str, stage: StageKind) -> bool {
    list(w, name, stage).is_some()
}
