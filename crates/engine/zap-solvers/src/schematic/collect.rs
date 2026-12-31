//! The sheet as the design gives it, before anything is placed: its instances and ports with their pins,
//! its nets (rails and label styles included) and the symbol generated for each instance.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Code, Diagnostic, Span};
use zap_model::{Design, NodeKind, Path, refdes};

use super::{buses, rail_of_role, relative, value_label, value_names};
use crate::schematic::infer;
use crate::schematic::rules::LOOK;
use zap_geom::schematic::Metrics;
use zap_geom::schematic::symbol;
use zap_geom::schematic::symbol::{Drawn, Field, PinIn, Sym};
use zap_geom::schematic::{DesignNets, PinPlan, Raw, Recipe, Sheet, label_for};
use zap_geom::schematic::{Evidence, NetInfo, Term};
use zap_model::schematic::LabelKind;
use zap_model::schematic::Options;
use zap_model::schematic::classify;
use zap_model::schematic::classify::last_name;
use zap_model::schematic::codes;
use zap_model::schematic::{PassiveKind, PinRole, RailKind, Side, SymbolSpec};

/// Collects sheet `sheet` of `r`'s design.
/// The interface ports in `loose` are not joined by buses.
pub(super) fn collect<'a>(
    r: &'a DesignNets<'_>,
    sheet: &'a Path,
    options: &'a Options,
    loose: &BTreeSet<Path>,
    m: Metrics,
) -> Sheet<'a> {
    let design = r.design;

    // The instances of the sheet and their pins (ports of parts, ports of blocks), in path order, then the
    // ports of the sheet's own component.
    let subtree = || {
        design
            .nodes()
            .range(sheet.clone()..)
            .take_while(|(p, _)| p.starts_with(sheet))
    };
    let mut diagnostics: Vec<(Path, Diagnostic)> = Vec::new();
    let mut raws: Vec<Raw<'_>> = Vec::new();
    // The sheet's instances lie in its subtree, one range of the path-ordered map.
    for (path, instance) in design
        .instances()
        .range(sheet.clone()..)
        .take_while(|(path, _)| path.starts_with(sheet))
        .filter(|(path, _)| path.scope().as_ref() == Some(sheet))
    {
        let part = design.component(&instance.def).is_some_and(|c| c.part);
        let pins: Vec<&Path> = design
            .nodes()
            .range(path.clone()..)
            .take_while(|(p, _)| p.starts_with(path))
            .filter(|(_, node)| &node.scope == path && node.kind != NodeKind::Net)
            .map(|(p, _)| p)
            .collect();
        let own = r.symbol(path);
        let stated = instance.params.get("symbol");
        let spec = match (stated.map(|value| options.library.generate(value)), own) {
            // Drawings the arrangement knows how to turn.
            (Some(Ok(spec @ (SymbolSpec::Passive(_) | SymbolSpec::Glyph { .. }))), _) => Some(spec),
            (_, Some(_)) => None,
            (None, None) => Some(SymbolSpec::Auto),
            (Some(Ok(spec)), None) => Some(spec),
            (Some(Err(d)), None) => {
                diagnostics.push((path.clone(), d));
                Some(SymbolSpec::Auto)
            }
        };
        let raw = |drawn: Drawn, plan: PinPlan, sym_path: Path, pins: Vec<&'a Path>| Raw {
            path,
            sym_path,
            port: false,
            part,
            component: instance.type_name(),
            params: Some(&instance.params),
            pins,
            drawn,
            own,
            plan,
        };
        let Some(spec) = spec else {
            raws.push(raw(Drawn::Own, PinPlan::Auto, path.clone(), pins));
            continue;
        };
        match spec {
            SymbolSpec::Auto => {
                let drawn = match classify::passive_kind(instance.type_name()) {
                    Some(kind) if part && pins.len() == 2 => Drawn::Passive(kind),
                    _ => Drawn::Box { part },
                };
                raws.push(raw(drawn, PinPlan::Auto, path.clone(), pins));
            }
            SymbolSpec::Passive(kind) => {
                raws.push(raw(Drawn::Passive(kind), PinPlan::Auto, path.clone(), pins))
            }
            SymbolSpec::Connector => {
                raws.push(raw(Drawn::Box { part }, PinPlan::Connector, path.clone(), pins))
            }
            SymbolSpec::Box(layout) => raws.push(raw(
                Drawn::Box { part },
                PinPlan::Stated(layout),
                path.clone(),
                pins,
            )),
            SymbolSpec::Glyph { glyph, units } => {
                // Several units: the pins split by the unit their names give; pins of no unit (the
                // supplies) go with the first.
                let mut by_unit: BTreeMap<Path, Vec<&Path>> = BTreeMap::new();
                let mut shared: Vec<&Path> = Vec::new();
                for &pin in &pins {
                    let name = relative(pin, path).to_string();
                    // A dotted name's unit is the port it is a member of (`ch[1]` of `ch[1].in_p`).
                    let unit = symbol::unit_of(glyph, &name).filter(|_| units > 1).map(|unit| {
                        if name.contains('.') {
                            pin.parent().unwrap_or_else(|| path.clone())
                        } else {
                            path.child(unit)
                        }
                    });
                    match unit {
                        Some(unit) => by_unit.entry(unit).or_default().push(pin),
                        None => shared.push(pin),
                    }
                }
                if by_unit.len() < 2 {
                    raws.push(raw(Drawn::Glyph(glyph), PinPlan::Auto, path.clone(), pins));
                    continue;
                }
                for (k, (unit, mut unit_pins)) in by_unit.into_iter().enumerate() {
                    if k == 0 {
                        unit_pins.append(&mut shared);
                        unit_pins.sort();
                    }
                    raws.push(raw(Drawn::Glyph(glyph), PinPlan::Auto, unit, unit_pins));
                }
            }
        }
    }
    let ports: Vec<&Path> = subtree()
        .filter(|(_, node)| &node.scope == sheet && node.kind == NodeKind::Port)
        // Unconnected net ports too (a person building the sheet by hand connects them on it); an
        // interface port has members instead of a net of its own.
        .filter(|&(p, _)| {
            r.net_of(p).is_some()
                || design
                    .nodes()
                    .range(p.clone()..)
                    .skip(1)
                    .take_while(|(q, _)| q.starts_with(p))
                    .next()
                    .is_none()
        })
        .map(|(p, _)| p)
        .collect();
    if !ports.is_empty() {
        raws.push(Raw {
            path: sheet,
            sym_path: sheet.clone(),
            port: true,
            part: false,
            component: "",
            params: None,
            pins: ports,
            drawn: Drawn::Box { part: false },
            own: None,
            plan: PinPlan::Auto,
        });
    }

    // Label styles stated per pin of this sheet, and per net.
    // A port of the sheet names a net, so a style stated for it is the net's.
    let sheet_pins: BTreeSet<&Path> = raws
        .iter()
        .filter(|raw| !raw.port)
        .flat_map(|raw| raw.pins.iter().copied())
        .collect();
    let mut pin_style: BTreeMap<&Path, LabelKind> = BTreeMap::new();
    let mut net_style: BTreeMap<String, LabelKind> = BTreeMap::new();
    for (path, kind) in &options.labels {
        if let Some(&pin) = sheet_pins.get(path) {
            pin_style.insert(pin, *kind);
        } else if let Some(net) = r.net_of(path) {
            net_style.insert(net.name.clone(), *kind);
        }
    }

    // The pins of a part are numbered in path order until footprints map them to pads, as the placeholder
    // footprints number their pads; and a net is called as the port it reaches the sheet through.
    let numbers: BTreeMap<&Path, u32> = raws
        .iter()
        .filter(|raw| raw.part)
        .flat_map(|raw| (1..).zip(&raw.pins).map(|(n, pin)| (*pin, n)))
        .collect();
    let mut ports: BTreeMap<String, &Path> = BTreeMap::new();
    for &pin in raws.iter().filter(|raw| raw.port).flat_map(|raw| &raw.pins) {
        if let Some(net) = r.net_of(pin) {
            let port = ports.entry(net.name.clone()).or_insert(pin);
            *port = (*port).min(pin);
        }
    }
    let buses = buses::find(r, sheet, &mut raws, options, loose);
    // Nets of the sheet, by name; rails from a stated style, the net's name, else the first pin whose role
    // says so.
    let name_role = |pin: &Path| -> Option<PinRole> {
        options
            .roles
            .get(pin)
            .copied()
            .or_else(|| last_name(pin).and_then(classify::role_from_name))
    };
    let mut by_name: BTreeMap<String, NetInfo> = BTreeMap::new();
    let mut net_of_pin: BTreeMap<&Path, String> = BTreeMap::new();
    let info_of = |net: &zap_model::Net| NetInfo {
        name: net.name.clone(),
        text: String::new(),
        named: net.named_by.is_some(),
        rail: net
            .named_by
            .as_ref()
            .and_then(|p| last_name(p))
            .and_then(classify::rail_from_name),
        bus: None,
        roomy: false,
        terms: Vec::new(),
    };
    for (s, raw) in raws.iter().enumerate() {
        for (k, &pin) in raw.pins.iter().enumerate() {
            let info = if let Some(bus) = buses.on.get(pin) {
                net_of_pin.insert(pin, bus.clone());
                by_name.entry(bus.clone()).or_insert_with(|| NetInfo {
                    name: bus.clone(),
                    text: String::new(),
                    named: true,
                    rail: None,
                    bus: buses.cables.get(bus).cloned(),
                    roomy: false,
                    terms: Vec::new(),
                })
            } else {
                let Some(net) = r.net_of(pin) else { continue };
                net_of_pin.insert(pin, net.name.clone());
                by_name.entry(net.name.clone()).or_insert_with(|| info_of(net))
            };
            info.terms.push(Term { sym: s, pin: k });
        }
    }
    // The nets that stay inside buses are on the sheet too.
    for net in buses.bundled.keys().filter_map(|pin| r.net_of(pin)) {
        by_name.entry(net.name.clone()).or_insert_with(|| info_of(net));
    }
    let mut by_meaning: BTreeSet<String> = BTreeSet::new();
    for info in by_name.values_mut().filter(|n| n.rail.is_none() && n.named) {
        let role = Path::parse(&info.name).and_then(|net| options.roles.get(&net).copied());
        info.rail = rail_of_role(role);
        if info.rail.is_some() && !net_style.contains_key(&info.name) {
            by_meaning.insert(info.name.clone());
        }
    }
    name_labels(&mut by_name, &ports, sheet, options, &mut diagnostics);
    for info in by_name.values_mut() {
        match net_style.get(&info.name) {
            Some(LabelKind::Supply) => info.rail = Some(RailKind::Supply),
            Some(LabelKind::Ground) => info.rail = Some(RailKind::Ground),
            Some(_) => info.rail = None,
            None if info.rail.is_none() && !info.named => {
                info.rail = info
                    .terms
                    .iter()
                    .find_map(|t| rail_of_role(name_role(raws[t.sym].pins[t.pin])));
            }
            None => {}
        }
    }
    for name in inner_supplies(&raws, &by_name, options) {
        if let Some(info) = by_name.get_mut(&name).filter(|_| !net_style.contains_key(&name)) {
            info.rail = Some(RailKind::Supply);
            by_meaning.insert(name);
        }
    }
    let nets: Vec<NetInfo> = by_name.into_values().collect();
    // A path that names each net, for stated fields by net path.
    let net_paths: BTreeMap<&str, &Path> = options
        .fields
        .keys()
        .filter_map(|p| r.net_of(p).map(|n| (n.name.as_str(), p)))
        .collect();
    let net_index: BTreeMap<String, usize> = nets
        .iter()
        .enumerate()
        .map(|(i, n)| (n.name.clone(), i))
        .collect();
    let rails_by_meaning = by_meaning
        .iter()
        .filter_map(|name| net_index.get(name).copied())
        .collect();
    let rail_of_pin: BTreeMap<&Path, RailKind> = nets
        .iter()
        .filter_map(|net| net.rail.map(|r| (net, r)))
        .flat_map(|(net, rail)| net.terms.iter().map(move |t| (t, rail)))
        .map(|(t, rail)| (raws[t.sym].pins[t.pin], rail))
        .collect();
    let text_of = |pin: &Path| -> Option<String> {
        let i = net_index.get(net_of_pin.get(pin)?.as_str())?;
        nets.get(*i).map(|net| net.text.clone())
    };
    // A bus is wired, or it is none: no room is kept for a label of it.
    let label_of = |pin: &Path| {
        label_for(pin, (&pin_style, &net_style), &net_of_pin, &rail_of_pin)
            .filter(|_| !buses.on.contains_key(pin))
    };
    let member_of = |pin: &Path| {
        let port = *buses.split.get(pin)?;
        let owner = port.scope()?;
        Some((port.clone(), relative(port, &owner).to_string()))
    };

    // Roles from options, names and rails; the rest from what the pins connect to.
    let mut roles: Vec<Vec<Option<PinRole>>> = raws
        .iter()
        .map(|raw| {
            raw.pins
                .iter()
                .map(|&pin| {
                    name_role(pin).or(match rail_of_pin.get(pin) {
                        Some(RailKind::Supply) => Some(PinRole::Supply),
                        Some(RailKind::Ground) => Some(PinRole::Return),
                        None => None,
                    })
                })
                .collect()
        })
        .collect();
    let shapes: Vec<infer::SymIn> = raws
        .iter()
        .map(|raw| infer::SymIn {
            // Ports neither vote nor are decided: their side comes from their name.
            passive: raw.port || raw.passive() || matches!(raw.drawn, Drawn::Glyph(_) | Drawn::Own),
            names: raw.pins.iter().map(|&pin| relative(pin, raw.path)).collect(),
        })
        .collect();
    infer::fill(&mut roles, &shapes, &nets);

    let evidence = evidence(design, &raws, &nets, &roles, &rail_of_pin);
    // What each symbol is built from, to build it again.
    let mut rebuild: Vec<Option<Recipe>> = Vec::new();
    let local: Vec<Sym> = raws
        .iter()
        .zip(roles)
        .map(|(raw, roles)| {
            if raw.port {
                let pins: Vec<PinIn> = raw
                    .pins
                    .iter()
                    .zip(roles)
                    .map(|(&pin, role)| PinIn {
                        path: pin.clone(),
                        name: options.label_case.apply(&relative(pin, sheet).to_string()),
                        role,
                        rail: rail_of_pin.get(pin).copied(),
                        net: text_of(pin),
                        label: label_of(pin),
                        number: None,
                        group: None,
                        slot: options.pins.get(pin).map(|s| (s.side, s.order)),
                        bus: buses.gathered.get(pin).map(|_| Vec::new()),
                        member_of: member_of(pin),
                    })
                    .collect();
                rebuild.push(None);
                return symbol::tab(raw.sym_path.clone(), pins, m);
            }
            let stated = |name: &str| -> Option<(Side, u32, String)> {
                let PinPlan::Stated(layout) = &raw.plan else {
                    return None;
                };
                let sides = [
                    (Side::Left, &layout.left),
                    (Side::Right, &layout.right),
                    (Side::Top, &layout.top),
                    (Side::Bottom, &layout.bottom),
                ];
                sides.into_iter().find_map(|(side, groups)| {
                    let mut order = 0u32;
                    groups.iter().enumerate().find_map(|(g, group)| {
                        group.iter().find_map(|n| {
                            order += 1;
                            (n == name).then(|| (side, order, format!("{side:?}{g}")))
                        })
                    })
                })
            };
            // A connector numbers its pins along each row: one row on the right, two rows (two ports) the
            // first on the left; dual rows alternate their numbers as the pads do.
            let rows: Vec<String> = raw
                .pins
                .iter()
                .filter_map(|&pin| last_name(&relative(pin, raw.path)).map(str::to_owned))
                .fold(Vec::new(), |mut rows, name| {
                    if !rows.contains(&name) {
                        rows.push(name);
                    }
                    rows
                });
            let mut in_row: BTreeMap<String, u32> = BTreeMap::new();
            let pins: Vec<PinIn> = raw
                .pins
                .iter()
                .zip(roles)
                .map(|(&pin, role)| {
                    let name = relative(pin, raw.path).to_string();
                    let mut bus: Option<Vec<symbol::Member>> = buses.gathered.get(pin).map(|members| {
                        let member = |&path: &&Path| symbol::Member {
                            path: path.clone(),
                            name: relative(path, pin).to_string(),
                            shown: relative(path, raw.path).to_string(),
                            number: numbers.get(path).copied(),
                        };
                        members.iter().map(member).collect()
                    });
                    let mut pin_in = PinIn {
                        path: pin.clone(),
                        name: name.clone(),
                        role,
                        rail: rail_of_pin.get(pin).copied(),
                        net: text_of(pin),
                        label: label_of(pin),
                        number: numbers.get(pin).copied(),
                        group: (raw.part && matches!(raw.plan, PinPlan::Auto)).then(|| auto_group(&name)),
                        slot: options.pins.get(pin).map(|s| (s.side, s.order)),
                        bus: None,
                        member_of: member_of(pin),
                    };
                    match &raw.plan {
                        PinPlan::Auto => {}
                        PinPlan::Stated(_) => {
                            // A bus stands where its members do, in their order.
                            if let Some(members) = &mut bus {
                                members.sort_by_key(|x| stated(&x.shown).map(|s| s.1));
                            }
                            let first = bus.as_ref().and_then(|members| members.first());
                            if let Some((side, order, group)) = stated(first.map_or(&name, |x| &x.shown)) {
                                pin_in.slot = pin_in.slot.or(Some((side, Some(order))));
                                pin_in.group = Some(group);
                            }
                        }
                        PinPlan::Connector => {
                            let row_name = last_name(&relative(pin, raw.path)).unwrap_or("").to_owned();
                            let row = rows.iter().position(|r| *r == row_name).unwrap_or(0);
                            let n = in_row.entry(row_name).or_insert(0);
                            *n += 1;
                            let side = if rows.len() == 2 && row == 0 {
                                Side::Left
                            } else {
                                Side::Right
                            };
                            let number = if rows.len() == 2 {
                                2 * *n - 1 + u32::try_from(row).unwrap_or(0)
                            } else {
                                *n
                            };
                            pin_in.name = number.to_string();
                            pin_in.number = None;
                            pin_in.slot = Some((side, Some(*n)));
                        }
                    }
                    pin_in.bus = bus;
                    pin_in
                })
                .collect();
            let kind = match raw.drawn {
                Drawn::Passive(kind) if raw.pins.len() == 2 => Some(kind),
                _ => None,
            };
            // The name, the component (not for drawn passives, whose drawing says it), the value, then
            // what is stated.
            let name = relative(&raw.sym_path, sheet).to_string();
            let plain = |text: String| Field {
                text,
                name: false,
                italic: false,
            };
            let mut fields = vec![Field {
                text: name.clone(),
                name: true,
                italic: false,
            }];
            if !raw.passive() {
                fields.push(plain(raw.component.to_owned()));
            }
            let value = value_names(kind)
                .iter()
                .find_map(|name| options.params.get(&raw.path.child(*name)).cloned())
                .or_else(|| raw.params.and_then(|params| value_label(params, kind)));
            fields.extend(value.map(plain));
            if let Some(designator) = options.designators.get(raw.path) {
                fields.push(Field {
                    italic: options.designators.is_provisional(),
                    ..plain(designator.to_owned())
                });
            }
            fields.extend(
                options
                    .fields
                    .get(raw.path)
                    .into_iter()
                    .flatten()
                    .cloned()
                    .map(plain),
            );
            if !design.is_fitted(raw.path) {
                fields.push(plain("DNP".to_owned()));
            }
            rebuild.push(Some(Recipe {
                passive: kind.filter(|_| raw.passive()),
                name: name.clone(),
                fields: fields.clone(),
                pins: pins.clone(),
            }));
            let own = raw.own.filter(|_| raw.drawn == Drawn::Own);
            let drawn = own.and_then(|part| {
                symbol::own(
                    raw.sym_path.clone(),
                    name.clone(),
                    fields.clone(),
                    part,
                    pins.clone(),
                    m,
                )
            });
            if let Some(sym) = drawn {
                return sym;
            }
            if own.is_some() {
                let message = "a pin of the drawing has no place of its own on the grid of 2.54 mm";
                let found = Diagnostic::error(codes::INVALID, Span::DETACHED, message.to_owned());
                diagnostics.push((raw.path.clone(), found.with_hint("a box stands in for it")));
            }
            let two = kind.filter(|_| raw.passive() && options.is_turned(&raw.sym_path));
            let mut sym = match two {
                // A stated turn counts from the drawing itself, not from how it would stand by its nets.
                Some(kind) => {
                    let lying = Some(symbol::Orient::drawn(&pins));
                    symbol::two_terminal(raw.sym_path.clone(), name, fields, kind, pins, lying, m)
                }
                None => symbol::make(raw.sym_path.clone(), name, fields, raw.drawn, pins, m),
            };
            if let Some(part) = raw.own {
                symbol::dress(&mut sym, part, m);
            }
            sym
        })
        .collect();
    Sheet {
        raws,
        pin_style,
        net_style,
        nets,
        net_index,
        net_of_pin,
        rail_of_pin,
        net_paths,
        ports,
        bundled_net: buses
            .bundled
            .keys()
            .filter_map(|pin| Some((*pin, r.net_of(pin)?.name.clone())))
            .collect(),
        bundled: buses.bundled,
        bus_ports: buses.open,
        local,
        rebuild,
        diagnostics,
        evidence,
        rails_by_meaning,
    }
}

/// What the design says of each symbol of `raws` besides its pins and nets.
fn evidence(
    design: &Design,
    raws: &[Raw<'_>],
    nets: &[NetInfo],
    roles: &[Vec<Option<PinRole>>],
    rail_of_pin: &BTreeMap<&Path, RailKind>,
) -> Vec<Evidence> {
    let stated = |s: usize| {
        let span = design.instance(raws[s].path).map_or(Span::DETACHED, |i| i.span);
        (raws[s].port, span.file, span.start, s)
    };
    let mut by_order: Vec<usize> = (0..raws.len()).collect();
    by_order.sort_by_cached_key(|&s| stated(s));
    let mut out = vec![Evidence::default(); raws.len()];
    for (order, s) in by_order.into_iter().enumerate() {
        let raw = &raws[s];
        let connector = || refdes::prefix(design, raw.path).is_some_and(|prefix| prefix == "J");
        let gives = |k: usize| {
            // `vo: Net is Supply` has the role of any supply pin; its name says that it provides.
            let by_name = || last_name(raw.pins[k]).and_then(classify::role_from_name);
            let out = roles[s][k] == Some(PinRole::Output) || by_name() == Some(PinRole::Output);
            out && rail_of_pin.get(raw.pins[k]) == Some(&RailKind::Supply)
        };
        out[s] = Evidence {
            order,
            plug: !raw.port && (matches!(raw.plan, PinPlan::Connector) || connector()),
            gives: (0..raw.pins.len()).filter(|&k| gives(k)).collect(),
        };
    }
    // A switching regulator gives its supply through the inductor at its switching node, or through the diode there.
    for net in nets.iter().filter(|net| net.rail.is_none()) {
        let terms = || net.terms.iter().take(LOOK);
        let drawn = |s: usize| match raws[s].drawn {
            Drawn::Passive(kind) => Some(kind),
            _ => None,
        };
        let part = |s: usize| matches!(raws[s].drawn, Drawn::Box { .. } | Drawn::Glyph(_) | Drawn::Own);
        let switched = terms().any(|t| drawn(t.sym) == Some(PassiveKind::Inductor))
            && terms().any(|t| !raws[t.sym].port && part(t.sym) && !out[t.sym].plug);
        if !switched {
            continue;
        }
        for t in terms() {
            let through = matches!(
                drawn(t.sym),
                Some(PassiveKind::Inductor | PassiveKind::Diode | PassiveKind::Schottky)
            );
            let pins = raws[t.sym].pins.iter().enumerate();
            let far = pins
                .filter(|(k, pin)| *k != t.pin && rail_of_pin.get(*pin) == Some(&RailKind::Supply))
                .map(|(k, _)| k);
            if through {
                out[t.sym].gives.extend(far);
            }
        }
    }
    out
}

/// The nets that are the inner supply of one part, though nothing calls them one: only pins of the part and capacitors to
/// ground are on them, one of the pins takes a supply (`dvdd`), and there are more than one of either. One pin with one
/// capacitor stays a wire, and so does a bias.
fn inner_supplies(raws: &[Raw<'_>], nets: &BTreeMap<String, NetInfo>, options: &Options) -> Vec<String> {
    let mut grounded = vec![false; raws.len()];
    for net in nets.values().filter(|net| net.rail == Some(RailKind::Ground)) {
        for t in &net.terms {
            grounded[t.sym] = true;
        }
    }
    let capacitor = |s: usize| {
        let kind = matches!(
            raws[s].drawn,
            Drawn::Passive(PassiveKind::Capacitor | PassiveKind::PolarizedCapacitor)
        );
        kind && grounded[s]
    };
    let is_inner = |net: &&NetInfo| {
        if net.rail.is_some() || net.bus.is_some() || !(3..=LOOK).contains(&net.terms.len()) {
            return false;
        }
        let mut parts = net.terms.iter().map(|t| t.sym).filter(|&s| !capacitor(s));
        let Some(part) = parts.next() else { return false };
        let is_part = !raws[part].port && matches!(raws[part].drawn, Drawn::Box { part: true } | Drawn::Own);
        let pins = net.terms.iter().map(|t| raws[t.sym].pins[t.pin]);
        let wired = pins
            .clone()
            .any(|pin| options.wires.iter().any(|w| w.from == *pin || w.to == *pin));
        let fed = pins.clone().any(|pin| {
            let stated = options.roles.get(pin).copied();
            let role = stated.or_else(|| last_name(pin).and_then(classify::role_from_name));
            role == Some(PinRole::Supply)
        });
        is_part && fed && !wired && parts.all(|s| s == part) && net.terms.iter().any(|t| t.sym != part)
    };
    nets.values()
        .filter(is_inner)
        .map(|net| net.name.clone())
        .collect()
}
/// Gives every net the text its labels say: its name in the module of the sheet. A net that reaches the module
/// through a port is called as the port, so that no name from outside stands on the sheet, where it could read like
/// one of the module's own. Names of one module differ; where writing them in capitals makes two alike, they stay as
/// written, and `sch.label_ambiguous` says so.
fn name_labels(
    nets: &mut BTreeMap<String, NetInfo>,
    ports: &BTreeMap<String, &Path>,
    sheet: &Path,
    options: &Options,
    diagnostics: &mut Vec<(Path, Diagnostic)>,
) {
    let within = |path: &Path| relative(path, sheet).to_string();
    let own = format!("{sheet}.");
    let mut plain: BTreeMap<String, String> = BTreeMap::new();
    for (name, net) in nets.iter() {
        let port = ports.get(name).copied().filter(|_| !sheet.is_root());
        let port = port.or(net.bus.as_ref().map(|bus| &bus.port));
        let text = match port {
            Some(port) => within(port),
            None if sheet.is_root() => name.clone(),
            None => name.strip_prefix(&own).unwrap_or(name).to_owned(),
        };
        plain.insert(name.clone(), text);
    }
    let mut uses: BTreeMap<String, usize> = BTreeMap::new();
    for text in plain.values() {
        *uses.entry(options.label_case.apply(text)).or_default() += 1;
    }
    for (name, net) in nets.iter_mut() {
        let text = plain.remove(name).unwrap_or_default();
        let shown = options.label_case.apply(&text);
        if uses.get(&shown).is_some_and(|n| *n > 1) {
            let message = format!("the label `{shown}` would read like another net's; it stays `{text}`");
            diagnostics.push((
                sheet.clone(),
                Diagnostic::warning(LABEL_AMBIGUOUS, Span::DETACHED, message),
            ));
            net.text = text;
        } else {
            net.text = shown;
        }
    }
}

/// Two nets of a sheet have labels that read alike.
const LABEL_AMBIGUOUS: Code = Code("sch.label_ambiguous");

/// The group a pin of a part belongs to when the part states none: the interface it is a member of
/// (`usb` for `usb.p`), else its name without a trailing number or after the first underscore (`gpio`
/// for `gpio12`, `qspi` for `qspi_sd0`).
fn auto_group(name: &str) -> String {
    if let Some((first, _)) = name.split_once('.') {
        return first.to_owned();
    }
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '[' || c == ']');
    let stem = stem.split_once('_').map_or(stem, |(a, _)| a);
    if stem.is_empty() {
        name.to_owned()
    } else {
        stem.to_owned()
    }
}
