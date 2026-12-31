//! What can be placed and what can be bought ([`Query::Parts`]): the components of the project, its packages and std, the
//! libraries on this machine that the project has taken nothing from yet, and the real parts of the families that an
//! instance, or one that is only written down, can be.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::num::Decimal;
use zap_base::world::{MemoryWorld, Root, VPath, World as _};
use zap_build::{Build, BuildOptions};
use zap_io::kicad::library::type_name;
use zap_lang::project::{ProjectWorld, is_std, stdlib};
use zap_model::Path;
use zap_protocol::op::CatalogEntry;
use zap_protocol::parts::{PartAsked, PartHit, PartKind, PartOffer, PartPage, PartWay, PartsAnswer};
use zap_protocol::query::Query;
use zap_solvers::library::{Entry, Kind, fits};
use zap_solvers::parts::{Candidate as Real, Catalog, Kind as Family, PartId, Requirement, select};
use zap_solvers::supply::Offer;

use crate::editor::codes;
use crate::editor::query::{NoAnswer, sources_of};

mod page;
/// How many hits an answer has where nobody says how many.
const LIMIT: usize = 20;
/// How many offers a hit has.
const OFFERS: usize = 3;

/// Something to place, before it is known whether it is asked for.
#[derive(Clone)]
struct Candidate {
    /// Where the source stands among the others: what the project has goes first.
    rank: usize,
    entry: Entry,
    /// How many pins it has is chosen where it is placed, as with a pin header.
    any_pins: bool,
    /// The hit without what `entry` has and without offers.
    hit: PartHit,
}

fn hit(source: &str, name: &str, bought: Option<(String, String)>) -> PartHit {
    let (manufacturer, mpn) = bought.unzip();
    PartHit {
        source: source.to_owned(),
        kind: PartKind::Part,
        id: String::new(),
        name: name.to_owned(),
        available: true,
        import: None,
        arguments: BTreeMap::new(),
        params: Vec::new(),
        ports: Vec::new(),
        value: String::new(),
        package: String::new(),
        pins: 0,
        description: String::new(),
        keywords: String::new(),
        manufacturer,
        mpn,
        offers: Vec::new(),
    }
}

/// The text behind `field:` in the default of a parameter, as `PartId { manufacturer: "..", mpn: ".." }` has it.
fn quoted(text: &str, field: &str) -> Option<String> {
    let (_, rest) = text.split_once(&format!("{field}: \""))?;
    let (value, _) = rest.split_once('"')?;
    (!value.is_empty()).then(|| value.to_owned())
}

/// `root` is the file of the root module.
fn component(rank: usize, source: &str, root: &str, of: CatalogEntry) -> Candidate {
    let default = |name: &str| {
        let param = of.params.iter().find(|p| p.name == name);
        param.and_then(|p| p.default.clone()).unwrap_or_default()
    };
    let part = default("part");
    let bought = quoted(&part, "manufacturer").zip(quoted(&part, "mpn"));
    Candidate {
        rank,
        any_pins: of.params.iter().any(|p| p.ty == "Int"),
        entry: Entry {
            kind: Kind::Part,
            value: default("value").trim_matches('"').to_owned(),
            package: default("package"),
            pins: u32::try_from(of.ports.len()).unwrap_or(u32::MAX),
            keywords: String::new(),
            description: of.doc,
            id: of.path.clone(),
        },
        hit: PartHit {
            import: match rank {
                0 => beside(root, &of.path),
                _ => Some(of.path),
            },
            params: of.params,
            ports: of.ports,
            ..hit(source, &of.name, bought)
        },
    }
}

/// What `use` takes in the file `root` for the component `path` of the project (`src/cell.zap::Cell` is `./cell::Cell`).
fn beside(root: &str, path: &str) -> Option<String> {
    let (file, name) = path.split_once("::")?;
    let directory = root.rsplit_once('/').map_or("", |(directory, _)| directory);
    let inside = file.strip_prefix(directory)?.trim_start_matches('/');
    (file != root).then(|| format!("./{}::{name}", inside.strip_suffix(".zap").unwrap_or(inside)))
}

/// The components that the project can use as they are.
fn own(build: &Build) -> Vec<Candidate> {
    let links = &build.options().links;
    let packages: BTreeMap<&Root, &str> = links
        .dependencies
        .iter()
        .filter(|((from, _), _)| *from == Root::Project)
        .filter_map(|((_, name), to)| Some((to.as_ref().ok()?, name.as_str())))
        .collect();
    let mut modules: BTreeMap<(usize, String), Vec<(String, String)>> = BTreeMap::new();
    for file in sources_of(build) {
        let Some(at) = build.world().path(file) else {
            continue;
        };
        let path = at.path.as_str();
        let inside = path.strip_prefix("src/").unwrap_or(path);
        let inside = inside.strip_suffix(".zap").unwrap_or(inside);
        let (rank, source, module) = match (&at.root, packages.get(&at.root)) {
            (Root::Project, _) if is_std(&at.path) => {
                let Some(module) = at.path.components().last().and_then(crate::ops::std_module) else {
                    continue;
                };
                (2, "std".to_owned(), module)
            }
            (Root::Project, _) => (0, "project".to_owned(), path.to_owned()),
            (_, Some(name)) => {
                let module = format!("{name}::{}", inside.replace('/', "::"));
                (1, (*name).to_owned(), module)
            }
            // What a package of the project depends on is not the project's to use.
            (_, None) => continue,
        };
        let Ok(text) = build.world().source(file) else {
            continue;
        };
        let of = modules.entry((rank, source)).or_default();
        of.push((module, text.text().to_owned()));
    }
    let root = build.world().path(build.root()).map(|p| p.path.to_string());
    let root = root.unwrap_or_default();
    let mut out = Vec::new();
    for ((rank, source), mut texts) in modules {
        texts.sort();
        let texts: Vec<(&str, &str)> = texts.iter().map(|(m, t)| (m.as_str(), t.as_str())).collect();
        let all = crate::ops::catalog(&texts).into_iter();
        out.extend(all.map(|of| component(rank, &source, &root, of)));
    }
    out
}

/// The real part `of` for an instance of `component`.
fn real_of(rank: usize, component: &str, of: &Real) -> Candidate {
    let fields = of
        .fields
        .iter()
        .map(|(name, set)| (name.clone(), set.to_string()));
    let choices = of
        .choices
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()));
    let all: BTreeMap<String, String> = fields.chain(choices).collect();
    let mut arguments = BTreeMap::from([("package".to_owned(), of.package.clone())]);
    for name in ["value", "dielectric"] {
        arguments.extend(all.get(name).map(|value| (name.to_owned(), value.clone())));
    }
    if let Some(volts) = all.get("v_rated") {
        arguments.insert("v_rated".to_owned(), format!(">= {volts}"));
    }
    let described: Vec<String> = all
        .iter()
        .map(|(name, value)| format!("{name} {value}"))
        .collect();
    Candidate {
        rank,
        any_pins: false,
        entry: Entry {
            kind: Kind::Part,
            id: of.part.mpn.clone(),
            description: described.join(", "),
            keywords: component.to_owned(),
            package: of.package.clone(),
            value: all.get("value").cloned().unwrap_or_default(),
            pins: 2,
        },
        hit: PartHit {
            import: Some(format!("std::passive::{component}")),
            arguments,
            ..hit(
                &of.family,
                &of.part.mpn,
                Some((of.part.manufacturer.clone(), of.part.mpn.clone())),
            )
        },
    }
}

/// The parts of the families that satisfy `asked`, the cheapest kind first, and what it asks for.
fn families(catalog: &Catalog, asked: &Requirement) -> (Vec<Candidate>, PartAsked) {
    let found = select(catalog, asked);
    let component = match asked.kind {
        Family::Resistor => "Resistor",
        Family::Capacitor => "Capacitor",
    };
    let instead = match found.matches.is_empty() {
        true => asked.ways_out(catalog),
        false => Vec::new(),
    };
    let told = PartAsked {
        wants: asked.wants(),
        unchecked: found
            .unchecked
            .iter()
            .filter(|name| *name != "symbol")
            .cloned()
            .collect(),
        instead: instead
            .into_iter()
            .map(|way| PartWay {
                what: way.what,
                asked: way.asked,
                instead: way.instead,
                parts: u32::try_from(way.parts).unwrap_or(u32::MAX),
                package: way.also.map(|also| also.instead),
            })
            .collect(),
    };
    let real = found.matches.iter().enumerate();
    (
        real.map(|(rank, of)| real_of(rank, component, of)).collect(),
        told,
    )
}

/// What the instance at `path` can be: the parts of the families, or for a curated part itself and what may stand for it.
fn fitting(build: &Build, path: &str, any_package: bool) -> Result<(Vec<Candidate>, PartAsked), NoAnswer> {
    let written = build.as_written();
    let elaborated = written.elaborated();
    if !elaborated.elaborated {
        return Err(NoAnswer::new(codes::NO_DESIGN, "the text has no design yet"));
    }
    let design = &elaborated.design;
    let unknown = || {
        NoAnswer::new(
            codes::UNKNOWN_PATH,
            format!("the design has no instance `{path}`"),
        )
    };
    let at = Path::parse(path).ok_or_else(unknown)?;
    let instance = design.instance(&at).ok_or_else(unknown)?;
    let name = instance.type_name().rsplit("::").next().unwrap_or_default();
    let Some(part) = PartId::of(design, &at) else {
        let mut asked = Requirement::of(design, &at).ok_or_else(|| {
            let message =
                format!("`{path}` is a `{name}`: it states no `part`, and no family of parts covers it");
            NoAnswer::new(codes::BAD_QUERY, message)
        })?;
        if any_package {
            asked.package = None;
        }
        return Ok(families(build.catalog(), &asked));
    };
    let substitutes = build.substitutes(&at);
    let mut of: Vec<(&str, &PartId, String)> = vec![(name, &part, String::new())];
    of.extend(substitutes.iter().map(|s| {
        let lacks = match s.lacks.is_empty() {
            true => String::new(),
            false => format!("does not state {}", s.lacks.join(", ")),
        };
        (s.component.as_str(), &s.part, lacks)
    }));
    let all = own(build);
    let stands = of
        .into_iter()
        .enumerate()
        .filter_map(|(rank, (name, part, lacks))| {
            let mut found = all.iter().find(|c| c.hit.name == name)?.clone();
            found.rank = rank;
            if !lacks.is_empty() {
                found.entry.description = format!("{} ({lacks})", found.entry.description);
            }
            found.hit.manufacturer = Some(part.manufacturer.clone());
            found.hit.mpn = Some(part.mpn.clone());
            Some(found)
        });
    let told = PartAsked {
        wants: vec![format!("part {part}")],
        ..PartAsked::default()
    };
    Ok((stands.collect(), told))
}

/// What `part`, written as in a source, asks for. It is compiled in a module of its own, so it means here what it means
/// in a design.
fn written(part: &str) -> Result<Requirement, NoAnswer> {
    let bad = |why: &str| {
        let message =
            format!("`{part}` is no resistor or capacitor of `std::passive` as a source has it: {why}");
        NoAnswer::new(codes::BAD_QUERY, message)
    };
    let text = format!(
        "use std::units::*\nuse std::electrical::*\nuse std::passive::*\nuse std::package::*\n\nmodule Main() {{\n  let part = {part} {{ a: nc, b: nc }}\n}}\n"
    );
    let files = [
        ("zap.toml", "[package]\nname = \"part\"\n"),
        ("src/main.zap", text.as_str()),
    ];
    let world = MemoryWorld::from_files(files).map_err(|e| bad(&e.to_string()))?;
    let world = ProjectWorld::new(world, stdlib::embedded());
    let root = VPath::new("src/main.zap").map_err(|e| bad(&e.to_string()))?;
    let root = world
        .resolve(&Root::Project, &root)
        .map_err(|e| bad(&e.to_string()))?;
    let build = Build::new(Arc::new(world), root, BuildOptions::default());
    let elaborated = build.elaborated();
    if let Some(error) = elaborated.diagnostics.errors().next() {
        return Err(bad(&error.message));
    }
    let asked = Path::parse("part").and_then(|at| Requirement::of(&elaborated.design, &at));
    asked.ok_or_else(|| bad("no family of parts covers it"))
}

/// What one piece costs where `quantity` are bought, at least the least quantity.
fn price(of: &Offer, quantity: u64) -> Option<&Decimal> {
    let bought = quantity.max(of.moq);
    let step = of.price_breaks.iter().rfind(|b| b.quantity <= bought);
    step.or(of.price_breaks.first()).map(|b| &b.unit_price)
}

fn offer(of: &Offer, quantity: u64) -> PartOffer {
    PartOffer {
        distributor: of.distributor.clone(),
        sku: of.sku.clone(),
        manufacturer: of.manufacturer.clone(),
        mpn: of.mpn.clone(),
        stock: of.stock,
        moq: of.moq,
        price: price(of, quantity).map(ToString::to_string),
        currency: of.currency.clone(),
    }
}

/// `0.05 USD`.
fn limit_of(text: &str) -> Result<(Decimal, &str), NoAnswer> {
    let read = text.trim().split_once(char::is_whitespace);
    let read = read.and_then(|(number, currency)| Some((Decimal::parse(number).ok()?, currency.trim())));
    read.ok_or_else(|| {
        let message = format!("`{text}` is no price: give a number and the currency, as in `0.05 USD`");
        NoAnswer::new(codes::BAD_QUERY, message)
    })
}

/// The answer to [`Query::Parts`].
pub(super) fn search(build: &Build, query: &Query) -> Result<PartsAnswer, NoAnswer> {
    let Query::Parts {
        words,
        fits: instance,
        any_package,
        like,
        what,
        source,
        available,
        package,
        pins,
        in_stock,
        price: dearest,
        quantity,
        limit,
    } = query
    else {
        return Err(NoAnswer::new(codes::BAD_QUERY, "this is no question for parts"));
    };
    let dearest = dearest.as_deref().map(limit_of).transpose()?;
    let quantity = quantity.map_or(1, |n| u64::try_from(n).unwrap_or(1).max(1));
    let mut missing = Vec::new();
    let mut asked = None;
    let all = match (instance, like) {
        (Some(_), Some(_)) => {
            return Err(NoAnswer::new(codes::BAD_QUERY, "give `fits` or `like`, not both"));
        }
        (Some(path), None) => {
            let (all, told) = fitting(build, path, any_package.unwrap_or(false))?;
            asked = Some(told);
            all
        }
        (None, Some(part)) => {
            let (all, told) = families(build.catalog(), &written(part)?);
            asked = Some(told);
            all
        }
        (None, None) => {
            let mut all = own(build);
            if available != &Some(true) {
                missing = shelves(build, &mut all);
            }
            all
        }
    };

    let words = words.as_deref().unwrap_or("");
    let package = package.as_deref().map(str::to_lowercase);
    let kind = what.map(|what| match what {
        PartKind::Part => Kind::Part,
        PartKind::Package => Kind::Package,
    });
    let mut found: Vec<(u32, Candidate)> = Vec::new();
    for candidate in all {
        let entry = &candidate.entry;
        let is_asked = kind.is_none_or(|k| k == entry.kind)
            && source.as_ref().is_none_or(|s| *s == candidate.hit.source)
            && available.is_none_or(|a| a == candidate.hit.available)
            && pins.is_none_or(|n| candidate.any_pins || i64::from(entry.pins) == n)
            && package.as_ref().is_none_or(|p| {
                let of = if entry.kind == Kind::Package {
                    &entry.id
                } else {
                    &entry.package
                };
                of.to_lowercase().contains(p.as_str())
            });
        if !is_asked {
            continue;
        }
        if let Some(fit) = fits(entry, candidate.hit.mpn.as_deref().unwrap_or(""), words) {
            found.push((fit, candidate));
        }
    }
    let market = build.market();
    let offers_of = |c: &Candidate| -> Vec<&Offer> {
        if c.entry.kind == Kind::Package {
            return Vec::new();
        }
        // KiCad calls most of its parts by their number.
        let own = c.entry.id.rsplit(':').next().unwrap_or(&c.hit.name);
        let mut offers = market.offers_of(c.hit.mpn.as_deref().unwrap_or(own));
        offers.sort_by(|a, b| {
            let cost = match (price(a, quantity), price(b, quantity)) {
                (Some(a), Some(b)) => a.cmp_value(b),
                (a, b) => a.is_none().cmp(&b.is_none()),
            };
            (a.stock < quantity).cmp(&(b.stock < quantity)).then(cost)
        });
        offers
    };
    if in_stock == &Some(true) {
        found.retain(|(_, c)| offers_of(c).iter().any(|o| o.stock >= quantity));
    }
    if let Some((dearest, currency)) = &dearest {
        let is_cheap = |o: &&Offer| {
            o.currency.eq_ignore_ascii_case(currency)
                && price(o, quantity).is_some_and(|p| p.cmp_value(dearest).is_le())
        };
        found.retain(|(_, c)| offers_of(c).iter().any(is_cheap));
    }
    if asked.is_some() {
        // What can be bought today goes first, else in the order of the catalog.
        found.sort_by_cached_key(|(_, c)| (!offers_of(c).iter().any(|o| o.stock >= quantity), c.rank));
    } else {
        let key = |(fit, c): &(u32, Candidate)| {
            let id = c.entry.id.clone();
            (Reverse(*fit), c.rank, c.entry.kind, id.len(), id)
        };
        found.sort_by_cached_key(key);
    }
    let total = u32::try_from(found.len()).unwrap_or(u32::MAX);
    let limit = limit.map_or(LIMIT, |n| usize::try_from(n).unwrap_or(0));
    let hits = found.into_iter().take(limit).map(|(_, c)| {
        let offers = offers_of(&c).into_iter().take(OFFERS);
        let offers = offers.map(|of| offer(of, quantity)).collect();
        PartHit {
            kind: match c.entry.kind {
                Kind::Part => PartKind::Part,
                Kind::Package => PartKind::Package,
            },
            id: c.entry.id,
            value: c.entry.value,
            package: c.entry.package,
            pins: c.entry.pins,
            description: c.entry.description,
            keywords: c.entry.keywords,
            offers,
            ..c.hit
        }
    });
    Ok(PartsAnswer {
        hits: hits.collect(),
        total,
        missing,
        asked,
    })
}

/// The answer to [`Query::Part`]: the hit of a search with this `source` and `id`, and its page.
pub(super) fn page_of(
    build: &Build,
    (source, id): (&str, &str),
    like: Option<&str>,
    quantity: Option<i64>,
    is_drawn: bool,
) -> Result<PartPage, NoAnswer> {
    let query = Query::Parts {
        words: None,
        fits: None,
        any_package: None,
        like: like.map(str::to_owned),
        what: None,
        source: Some(source.to_owned()),
        available: None,
        package: None,
        pins: None,
        in_stock: None,
        price: None,
        quantity,
        limit: Some(i64::MAX),
    };
    let found = search(build, &query)?.hits.into_iter().find(|hit| hit.id == id);
    let hit = found.ok_or_else(|| {
        let message = format!("there is no part `{id}` in `{source}`: `query.parts` gives both");
        NoAnswer::new(codes::UNKNOWN_PATH, message)
    })?;
    if !hit.available {
        return page::of_library(build, hit, is_drawn);
    }
    let import = match source {
        // The root file cannot be imported into itself, but into the file of the page, which lies beside it.
        "project" => {
            let root = build.world().path(build.root());
            root.and_then(|root| beside(&format!("{}-", root.path), id))
        }
        _ => hit.import.clone(),
    };
    let import = import.ok_or_else(|| {
        NoAnswer::new(
            codes::BAD_QUERY,
            format!("`{id}` cannot be imported, so it has no page"),
        )
    })?;
    page::of_project(build, hit, &import, is_drawn)
}
/// Adds what the libraries on this machine have and the project does not, and says which of them are missing here.
fn shelves(build: &Build, all: &mut Vec<Candidate>) -> Vec<String> {
    let taken: BTreeSet<(String, String)> = all
        .iter()
        .map(|c| (c.hit.source.clone(), c.hit.name.clone()))
        .collect();
    let here = build.options().libraries.as_ref().map(|l| l.here());
    let here = here.unwrap_or_default();
    for (name, entries) in &here.shelves {
        let new = entries.iter().map(|entry| Candidate {
            rank: 3,
            any_pins: false,
            entry: entry.clone(),
            hit: PartHit {
                available: false,
                ..hit(name, &type_name(&entry.id), None)
            },
        });
        all.extend(new.filter(|c| !taken.contains(&(name.clone(), c.hit.name.clone()))));
    }
    here.missing.clone()
}
