//! The sheets of a schematic as modules. A sheet that is placed several times with the same parts is one module; what
//! its copies have in common decides what is joined inside of it, and everything else is joined outside, through its
//! ports. So the nets are those of the flat netlist whatever the sheets call them, which [`Tree::is_faithful`] checks.

use std::collections::{BTreeMap, BTreeSet};

use super::{Inst, ZNet, entries, family};
use crate::kicad::Loss;
use crate::kicad::connect::Bundle;
use crate::kicad::names::{Scope, ident};

/// A sheet of the design as it is placed; each before those it places.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SheetOf {
    /// From the top, none for a top one.
    pub names: Vec<String>,
    pub parent: Option<usize>,
    pub file: String,
}

/// A point of a part, by its place among the parts of a sheet and of all below it.
type Element = (usize, String);

/// Points that are one net in every copy of a sheet.
#[derive(Clone, Debug)]
struct Class {
    elements: Vec<Element>,
    /// In each copy; none where the point is open.
    nets: Vec<Option<usize>>,
    is_port: bool,
}

/// Classes of a sheet that are one port, or one collection of nets.
#[derive(Clone, Debug)]
struct Group {
    name: String,
    /// The interface; none for a bus.
    kind: Option<String>,
    /// (the member's name, its class)
    members: Vec<(String, usize)>,
    is_port: bool,
}

#[derive(Clone, Debug)]
struct Child {
    name: String,
    module: usize,
    /// The sheets, more than one of an array.
    sheets: Vec<usize>,
}

/// What a module of a sheet consists of.
#[derive(Clone, Debug, Default)]
pub(super) struct Module {
    pub name: String,
    /// Of its files, without ending.
    pub file: String,
    pub doc: String,
    /// (index of the part in the first copy, its name)
    pub parts: Vec<(usize, String)>,
    /// The lines that declare its ports and nets.
    pub declared: Vec<String>,
    /// What each part is connected to: (its index in the first copy, its port, the net).
    pub joined: Vec<(usize, String, String)>,
    /// The lines that place other modules, and the modules they need.
    pub placed: Vec<String>,
    pub uses: BTreeSet<usize>,
    pub interfaces: BTreeSet<String>,
    /// (net, style)
    pub labels: Vec<(String, &'static str)>,
    classes: Vec<Class>,
    /// Of the classes it uses.
    names: Vec<Option<String>>,
    groups: Vec<Group>,
    children: Vec<Child>,
    /// The copies.
    sheets: Vec<usize>,
    scope: Scope,
}

pub(super) struct Tree {
    /// `Main` is the last.
    pub modules: Vec<Module>,
    /// Whether what the modules join are the nets they were made of.
    pub is_faithful: bool,
    /// The path of every part and of every net from `Main`.
    pub parts: Vec<String>,
    pub nets: Vec<String>,
    /// The names that `Main` has.
    pub scope: Scope,
    /// (name, members)
    pub interfaces: Vec<(String, Vec<String>)>,
    pub losses: Vec<Loss>,
}

/// What the tree is made of.
pub(super) struct Flat<'a> {
    pub sheets: &'a [SheetOf],
    pub insts: &'a [Inst],
    pub nets: &'a [ZNet],
    pub bundles: &'a [Bundle],
    /// Nets that `Main` has to name, by a list that takes no net of another module.
    pub in_main: BTreeSet<usize>,
    /// The meaning of a port of a part.
    pub meaning: &'a dyn Fn(usize, &str) -> Option<&'static str>,
}

/// `power_supply.kicad_sch` as `PowerSupply`.
fn type_name(file: &str) -> String {
    let words = stem(file).split(|c: char| !c.is_ascii_alphanumeric());
    words.fold(String::new(), |mut out, word| {
        let mut chars = word.chars();
        out.extend(chars.next().map(|c| c.to_ascii_uppercase()));
        out.extend(chars);
        out
    })
}

fn stem(file: &str) -> &str {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// `CH 12` as `CH` and 12.
fn numbered(name: &str) -> Option<(&str, u32)> {
    let digits = name.bytes().rev().take_while(u8::is_ascii_digit).count();
    let (stem, number) = name.split_at(name.len() - digits);
    Some((stem, number.parse().ok()?)).filter(|(stem, _)| !stem.is_empty())
}

/// The name of a sheet in the module that places it.
fn sheet_name(sheet: &SheetOf) -> &str {
    sheet
        .names
        .last()
        .map_or_else(|| stem(&sheet.file), String::as_str)
}

/// The copies of a sheet are alike if these are.
type Alike<'a> = (
    &'a str,
    Vec<(&'a str, &'a str, &'a str, Option<&'a str>, &'a [(String, String)])>,
    Vec<(&'a str, usize)>,
);

struct Builder<'a> {
    flat: Flat<'a>,
    /// By sheet, `Main` as the last one.
    own: Vec<Vec<usize>>,
    below: Vec<Vec<usize>>,
    /// All parts of a sheet and of those below: alike in all copies.
    all: Vec<Vec<usize>>,
    module: Vec<usize>,
    net_of: BTreeMap<Element, usize>,
    /// How many points each net has.
    size: Vec<usize>,
    /// By the type of a harness its interface and all members that any connector of it has.
    kinds: BTreeMap<&'a str, (String, Vec<String>)>,
    losses: Vec<Loss>,
}

/// The modules of a design with more than one sheet; `None` for one that has no hierarchy.
pub(super) fn build(flat: Flat<'_>, types: &mut Scope) -> Option<Tree> {
    let main = flat.sheets.len();
    let tops: Vec<usize> = (0..main).filter(|s| flat.sheets[*s].parent.is_none()).collect();
    // The only top sheet is `Main` itself.
    let home = |sheet: usize| if tops == [sheet] { main } else { sheet };
    let mut own = vec![Vec::new(); main + 1];
    for (k, inst) in flat.insts.iter().enumerate() {
        let sheet = inst.sheet.filter(|s| *s < main).map_or(main, home);
        own[sheet].push(k);
    }
    let mut has_parts: Vec<bool> = own.iter().map(|o| !o.is_empty()).collect();
    let mut below = vec![Vec::new(); main + 1];
    for sheet in (0..main).rev().filter(|s| home(*s) != main) {
        if has_parts[sheet] {
            let parent = flat.sheets[sheet].parent.map_or(main, home);
            has_parts[parent] = true;
            below[parent].push(sheet);
        }
    }
    if below[main].is_empty() {
        return None;
    }
    let mut size = vec![0; flat.nets.len()];
    let mut net_of = BTreeMap::new();
    for (k, net) in flat.nets.iter().enumerate() {
        for node in &net.nodes {
            net_of.insert(node.clone(), k);
        }
    }
    for net in net_of.values() {
        size[*net] += 1;
    }
    for net in &flat.in_main {
        size[*net] += 1;
    }
    let mut builder = Builder {
        kinds: kinds(flat.bundles, types),
        flat,
        own,
        below,
        all: vec![Vec::new(); main + 1],
        module: vec![usize::MAX; main + 1],
        net_of,
        size,
        losses: Vec::new(),
    };
    let copies = builder.copies();
    let mut modules: Vec<Module> = Vec::new();
    for sheets in &copies {
        let module = builder.module(sheets, &modules, types);
        modules.push(module);
    }
    Some(builder.finish(modules))
}

fn kinds<'a>(bundles: &'a [Bundle], types: &mut Scope) -> BTreeMap<&'a str, (String, Vec<String>)> {
    let mut out: BTreeMap<&str, BTreeSet<&String>> = BTreeMap::new();
    for bundle in bundles {
        if let Some(kind) = &bundle.kind {
            out.entry(kind)
                .or_default()
                .extend(bundle.members.iter().map(|(m, _)| m));
        }
    }
    let of = |(kind, members): (&'a str, BTreeSet<&String>)| {
        let name = types.fresh(&type_name(kind), "Harness");
        (kind, (name, members.into_iter().cloned().collect()))
    };
    out.into_iter().map(of).collect()
}

impl Builder<'_> {
    /// The sheets that are copies of each other, those that place none first, `Main` last.
    fn copies(&mut self) -> Vec<Vec<usize>> {
        let main = self.flat.sheets.len();
        let (insts, sheets) = (self.flat.insts, self.flat.sheets);
        let mut out: Vec<Vec<usize>> = Vec::new();
        let mut known: BTreeMap<Alike<'_>, usize> = BTreeMap::new();
        for sheet in (0..=main).rev().filter(|s| *s != main).chain([main]) {
            let children = &mut self.below[sheet];
            children.sort_by_key(|c| (sheet_name(&sheets[*c]), *c));
            self.own[sheet].sort_by_key(|k| (insts[*k].drawn.as_str(), *k));
            let mut all = self.own[sheet].clone();
            for child in &self.below[sheet] {
                all.extend(&self.all[*child]);
            }
            self.all[sheet] = all;
            if sheet != main && self.all[sheet].is_empty() {
                continue;
            }
            let part = |k: &usize| {
                let i = &insts[*k];
                let footprint = i.footprint.as_deref();
                (
                    i.drawn.as_str(),
                    i.comp.as_str(),
                    i.value.as_str(),
                    footprint,
                    i.fields.as_slice(),
                )
            };
            let alike = (
                sheets.get(sheet).map_or("", |s| s.file.as_str()),
                self.own[sheet].iter().map(part).collect(),
                self.below[sheet]
                    .iter()
                    .map(|c| (sheet_name(&sheets[*c]), self.module[*c]))
                    .collect(),
            );
            let module = *known.entry(alike).or_insert(out.len());
            if module == out.len() {
                out.push(Vec::new());
            }
            out[module].push(sheet);
            self.module[sheet] = module;
        }
        for copies in &mut out {
            copies.sort_unstable();
        }
        self.tell_different(&out);
        out
    }

    /// Says of the copies of a sheet that are no copies why.
    fn tell_different(&mut self, modules: &[Vec<usize>]) {
        let (insts, sheets) = (self.flat.insts, self.flat.sheets);
        let mut first: BTreeMap<&str, usize> = BTreeMap::new();
        for copies in modules {
            let Some(sheet) = copies.first().filter(|s| **s < sheets.len()) else {
                continue;
            };
            let file = sheets[*sheet].file.as_str();
            let Some(other) = first.get(file) else {
                first.insert(file, *sheet);
                continue;
            };
            let pairs = self.own[*other].iter().zip(&self.own[*sheet]);
            let differs = |(a, b): &(&usize, &usize)| {
                let (a, b) = (&insts[**a], &insts[**b]);
                (&a.drawn, &a.comp, &a.value, &a.footprint, &a.fields)
                    != (&b.drawn, &b.comp, &b.value, &b.footprint, &b.fields)
            };
            let why = match pairs.into_iter().find(differs) {
                Some((a, b)) => format!(
                    "`{}` and `{}` are not the same part",
                    insts[*a].reference, insts[*b].reference
                ),
                None => "they do not have the same parts and sheets".to_owned(),
            };
            let name = |s: usize| sheets[s].names.join(" / ");
            self.losses.push(Loss::new(
                "schematic.sheet_copies",
                format!(
                    "the sheets `{}` and `{}` of `{file}` are modules of their own: {why}",
                    name(*other),
                    name(*sheet)
                ),
            ));
        }
    }

    /// The nets of a sheet: see [`Class`].
    fn classes(&self, sheets: &[usize]) -> Vec<Class> {
        let first = sheets.first().map_or(&[][..], |s| self.all[*s].as_slice());
        let is_main = sheets.first() == Some(&self.flat.sheets.len());
        // An open point is in no class with another one.
        type Joined = (Vec<Option<usize>>, Option<Element>);
        let mut out: BTreeMap<Joined, Vec<Element>> = BTreeMap::new();
        for (n, k) in first.iter().enumerate() {
            for port in &self.flat.insts[*k].ports {
                let of = |s: &usize| self.net_of.get(&(self.all[*s][n], port.clone())).copied();
                let nets: Vec<Option<usize>> = sheets.iter().map(of).collect();
                let open = nets.contains(&None).then(|| (n, port.clone()));
                out.entry((nets, open)).or_default().push((n, port.clone()));
            }
        }
        let class = |((nets, _), elements): ((Vec<Option<usize>>, _), Vec<Element>)| Class {
            is_port: !is_main && nets.iter().flatten().any(|net| self.size[*net] > elements.len()),
            elements,
            nets,
        };
        out.into_iter().map(class).collect()
    }

    /// What a sheet calls a net, with the direction of its port.
    fn called(&self, class: &Class, sheets: &[usize]) -> Option<(String, Option<&'static str>)> {
        let of = |(net, sheet): (&Option<usize>, &usize)| {
            let called = &self.flat.nets[(*net)?].called;
            let found = called.iter().find(|c| c.sheet == *sheet)?;
            Some((ident(&found.name, true), found.meaning))
        };
        class
            .nets
            .iter()
            .zip(sheets)
            .find_map(of)
            .filter(|(name, _)| !name.is_empty())
    }

    /// The meaning a port of a module has: that of what is on it, or the direction its sheet gives it.
    fn port_meaning(&self, class: &Class, all: &[usize], way: Option<&'static str>) -> Option<&'static str> {
        // One copy can be on a signal where another one is on the ground.
        let family_of = |net: &usize| {
            let net = &self.flat.nets[*net];
            let of_pins = net
                .nodes
                .iter()
                .filter_map(|(k, port)| (self.flat.meaning)(*k, port));
            if net.ground {
                2
            } else {
                of_pins.map(family).max().unwrap_or(0)
            }
        };
        let families: BTreeSet<u8> = class.nets.iter().flatten().map(family_of).collect();
        let mut of_class = class
            .elements
            .iter()
            .filter_map(|(n, port)| (self.flat.meaning)(all[*n], port));
        match families.into_iter().collect::<Vec<_>>()[..] {
            [0] => way,
            [1] => of_class
                .find(|m| *m == "Supply")
                .or(self.is_fed(class, all).then_some("SupplyIn")),
            [2] => Some("Return"),
            _ => None,
        }
    }

    /// Whether a pin of a sheet takes its supply from the net.
    fn is_fed(&self, class: &Class, all: &[usize]) -> bool {
        let mut of = class
            .elements
            .iter()
            .filter_map(|(n, port)| (self.flat.meaning)(all[*n], port));
        of.any(|m| m == "SupplyIn")
    }

    /// The buses and harnesses of a sheet whose members are all there, and are nothing else besides.
    fn groups(&mut self, classes: &[Class], sheets: &[usize], scope: &mut Scope) -> Vec<Group> {
        let mut out: Vec<Group> = Vec::new();
        let mut grouped: BTreeSet<usize> = BTreeSet::new();
        for bundle in self
            .flat
            .bundles
            .iter()
            .filter(|b| sheets.first() == Some(&b.sheet))
        {
            let kind = bundle
                .kind
                .as_ref()
                .and_then(|kind| self.kinds.get(kind.as_str()));
            let wanted: Vec<String> = match kind {
                Some((_, members)) => members.clone(),
                None => bundle.members.iter().map(|(m, _)| m.clone()).collect(),
            };
            let of = |member: &String| -> Option<usize> {
                let mut found = classes.iter().enumerate().filter(|(_, c)| {
                    let copies = sheets.iter().zip(&c.nets);
                    c.is_port
                        && copies.into_iter().all(|(sheet, net)| {
                            let same = |b: &&Bundle| b.sheet == *sheet && b.name == bundle.name;
                            let bundle = self.flat.bundles.iter().find(same);
                            let members = bundle.into_iter().flat_map(|b| &b.members);
                            let name = net.map(|n| self.flat.nets[n].source.as_str());
                            name.is_some()
                                && members
                                    .into_iter()
                                    .any(|(m, n)| m == member && n.as_deref() == name)
                        })
                });
                found.next().map(|(c, _)| c).filter(|_| found.next().is_none())
            };
            let members: Vec<(String, Option<usize>)> = wanted.iter().map(|m| (m.clone(), of(m))).collect();
            let missing: Vec<&str> = (members.iter())
                .filter(|(_, c)| c.is_none())
                .map(|(m, _)| m.as_str())
                .collect();
            let whole: Vec<(String, usize)> = members
                .iter()
                .filter_map(|(m, c)| Some((m.clone(), (*c)?)))
                .collect();
            let distinct: BTreeSet<usize> = whole.iter().map(|(_, c)| *c).collect();
            let why = if !missing.is_empty() {
                format!(
                    "{} joined nothing outside of the sheet, or not alone",
                    missing.join(", ")
                )
            } else if distinct.len() < whole.len() || !distinct.is_disjoint(&grouped) {
                "one net is on it twice".to_owned()
            } else if whole.len() < 2 {
                "it has a single member".to_owned()
            } else {
                grouped.extend(&distinct);
                out.push(Group {
                    name: scope.fresh(&ident(&bundle.name, true), "bus"),
                    kind: kind.map(|(name, _)| name.clone()),
                    members: whole,
                    is_port: true,
                });
                continue;
            };
            let sheet = self.flat.sheets.get(bundle.sheet).map_or("", |s| s.file.as_str());
            let what = if bundle.kind.is_some() { "harness" } else { "bus" };
            self.losses.push(Loss::new(
                "schematic.bundle",
                format!(
                    "the {what} `{}` of `{sheet}` is a port for each net: {why}",
                    bundle.name
                ),
            ));
        }
        out
    }

    fn module(&mut self, sheets: &[usize], modules: &[Module], types: &mut Scope) -> Module {
        let main = self.flat.sheets.len();
        let Some(&sheet) = sheets.first() else {
            return Module::default();
        };
        let is_main = sheet == main;
        let mut scope = Scope::new();
        let mut module = Module {
            sheets: sheets.to_vec(),
            ..Module::default()
        };
        if is_main {
            module.name = "Main".to_owned();
        } else {
            let of = &self.flat.sheets[sheet];
            module.name = types.fresh(&type_name(&of.file), "Sheet");
            module.file = module.name.to_ascii_lowercase();
            module.doc = match sheets {
                [_] => format!("The sheet `{}` (`{}`).", of.names.join(" / "), of.file),
                _ => format!("The sheet `{}`, which is there {} times.", of.file, sheets.len()),
            };
            if of.names.is_empty() {
                module.doc = format!("The sheet `{}`.", of.file);
            }
        }
        // The parts as the schematic calls them; in a copied sheet, as the sheet does.
        let mut parts = self.own[sheet].clone();
        parts.sort_unstable();
        let is_copied = sheets.len() > 1;
        for k in parts {
            let inst = &self.flat.insts[k];
            let text = if is_copied { &inst.local } else { &inst.reference };
            module.parts.push((k, scope.fresh(&ident(text, false), "U")));
        }
        module.classes = self.classes(sheets);
        module.children = self.children(sheet, modules, &module.classes, &mut scope);
        let mut groups = self.groups(&module.classes, sheets, &mut scope);
        self.inherit(&module, modules, &mut groups, &mut scope);

        // Ports and nets, in the order of the flat netlist.
        let mut names: Vec<Option<String>> = vec![None; module.classes.len()];
        for group in &groups {
            for ((_, class), name) in group.members.iter().zip(group.nets()) {
                names[*class] = Some(name);
            }
        }
        // What stays inside of a sheet below has no name here.
        let class_of = class_of(&module.classes);
        let mut is_here: Vec<bool> = module.classes.iter().map(|c| c.is_port).collect();
        for (class, is_here) in module.classes.iter().zip(&mut is_here) {
            *is_here |= class.elements.iter().any(|(n, _)| *n < self.own[sheet].len());
        }
        for child in &module.children {
            for copy in &child.sheets {
                for class in self.joined(sheet, *copy, &modules[child.module], &class_of) {
                    is_here[class] = true;
                }
            }
        }
        let mut order: Vec<usize> = (0..module.classes.len()).collect();
        order.sort_by_key(|c| {
            (
                !module.classes[*c].is_port,
                module.classes[*c].nets.first().copied().flatten(),
                *c,
            )
        });
        let mut nets: Vec<String> = Vec::new();
        for c in order {
            let class = &module.classes[c];
            let Some(net) = class.nets.iter().flatten().next().map(|n| &self.flat.nets[*n]) else {
                continue;
            };
            if names[c].is_some() || !is_here[c] {
                continue;
            }
            let called = if is_main { None } else { self.called(class, sheets) };
            // One net in all copies is called what it is called everywhere.
            let is_one = class.nets.windows(2).all(|n| n[0] == n[1]);
            let (base, way) = match called {
                Some((name, way)) => (name, way),
                None if is_main || net.labelled && is_one => (net.name.clone(), None),
                None => {
                    let of_part = |(n, port): &Element| {
                        let k = self.all[sheet][*n];
                        let own = module.parts.iter().find(|(p, _)| *p == k);
                        Some(ident(&format!("net_{}_{port}", own?.1), true))
                    };
                    let inside = class.elements.iter().find_map(of_part);
                    (inside.unwrap_or_else(|| "net".to_owned()), None)
                }
            };
            let name = scope.fresh(&base, "net");
            if class.is_port {
                let meaning = self.port_meaning(class, &self.all[sheet], way);
                let meaning = meaning.map_or(String::new(), |m| format!(" is {m}"));
                module.declared.push(format!("port {name}: Net{meaning}"));
            } else {
                let ground = if net.ground { " is Return" } else { "" };
                nets.push(format!("net {name}{ground}"));
            }
            if let Some(style) = net.style {
                module.labels.push((name.clone(), style));
            }
            names[c] = Some(name);
        }
        for group in &groups {
            let (name, len) = (&group.name, group.members.len());
            match (&group.kind, group.is_port) {
                (Some(kind), true) => module.declared.push(format!("port {name}: {kind}")),
                (None, true) => module.declared.push(format!("port {name}: [Net; {len}]")),
                (Some(kind), false) => nets.push(format!("let {name} = {kind} {{}}")),
                (None, false) => nets.push(format!("net {name}: [Net; {len}]")),
            }
            module.interfaces.extend(group.kind.clone());
        }
        module.declared.extend(nets);
        let named = |c: usize| names[c].clone().unwrap_or_else(|| "nc".to_owned());
        for (n, k) in self.own[sheet].iter().enumerate() {
            for port in &self.flat.insts[*k].ports {
                if let Some(c) = class_of.get(&(n, port.as_str())) {
                    module.joined.push((*k, port.clone(), named(*c)));
                }
            }
        }
        for child in &module.children {
            module.uses.insert(child.module);
            let of = &modules[child.module];
            let nets: Vec<Vec<String>> = (child.sheets.iter())
                .map(|s| {
                    self.joined(sheet, *s, of, &class_of)
                        .into_iter()
                        .map(named)
                        .collect()
                })
                .collect();
            place_child(child, of, &groups, &nets, &mut module.placed);
        }
        module.names = names;
        module.groups = groups;
        if is_main {
            module.scope = scope;
        }
        module
    }

    /// The classes of a sheet that the ports of a sheet in it are on.
    fn joined(
        &self,
        sheet: usize,
        child: usize,
        of: &Module,
        class_of: &BTreeMap<(usize, &str), usize>,
    ) -> Vec<usize> {
        let offset = self.offset(sheet, child);
        let ports = of.classes.iter().filter(|c| c.is_port);
        ports
            .filter_map(|c| {
                let (n, port) = c.elements.first()?;
                class_of.get(&(n + offset, port.as_str())).copied()
            })
            .collect()
    }

    /// Where the parts of `child` begin among those of `sheet`.
    fn offset(&self, sheet: usize, child: usize) -> usize {
        let before = self.below[sheet].iter().take_while(|c| **c != child);
        self.own[sheet].len() + before.map(|c| self.all[*c].len()).sum::<usize>()
    }

    /// The modules in a sheet: numbered copies are an array.
    fn children(&self, sheet: usize, modules: &[Module], classes: &[Class], scope: &mut Scope) -> Vec<Child> {
        let sheets = self.flat.sheets;
        let mut arrays: BTreeMap<(&str, usize), Vec<(u32, usize)>> = BTreeMap::new();
        for child in &self.below[sheet] {
            if let Some((stem, number)) = numbered(sheet_name(&sheets[*child])) {
                let of = arrays.entry((stem, self.module[*child])).or_default();
                of.push((number, *child));
            }
        }
        let class_of = class_of(classes);
        arrays.retain(|(_, module), of| {
            // A list has no place for a port that is open.
            let is_open = |(_, child): &(u32, usize)| {
                let joined = self.joined(sheet, *child, &modules[*module], &class_of);
                joined
                    .iter()
                    .any(|c| classes[*c].nets.iter().all(Option::is_none))
            };
            of.sort_unstable();
            of.len() > 1 && !of.iter().any(is_open)
        });
        let mut out = Vec::new();
        for child in &self.below[sheet] {
            let found = arrays.iter().find(|(_, of)| of.iter().any(|(_, c)| c == child));
            let (name, copies) = match found {
                Some((_, of)) if of[0].1 != *child => continue,
                Some(((stem, _), of)) => (*stem, of.iter().map(|(_, c)| *c).collect()),
                None => (sheet_name(&sheets[*child]), vec![*child]),
            };
            out.push(Child {
                name: scope.fresh(&ident(name, true), "sheet"),
                module: self.module[*child],
                sheets: copies,
            });
        }
        out
    }

    /// Nets that go to one bus or harness of a sheet below are one here too, unless something else has claimed them.
    fn inherit(&self, module: &Module, modules: &[Module], groups: &mut Vec<Group>, scope: &mut Scope) {
        let Some(&sheet) = module.sheets.first() else {
            return;
        };
        let class_of = class_of(&module.classes);
        let mut taken: BTreeSet<usize> = (groups.iter())
            .flat_map(|g| g.members.iter().map(|(_, c)| *c))
            .collect();
        for child in &module.children {
            let of = &modules[child.module];
            let ports: Vec<usize> = (0..of.classes.len()).filter(|c| of.classes[*c].is_port).collect();
            for sheet_below in &child.sheets {
                let joined = self.joined(sheet, *sheet_below, of, &class_of);
                for group in of.groups.iter().filter(|g| g.is_port) {
                    let here = |(m, c): &(String, usize)| {
                        let at = ports.iter().position(|p| p == c)?;
                        Some((m.clone(), *joined.get(at)?))
                    };
                    let members: Vec<(String, usize)> = group.members.iter().filter_map(here).collect();
                    let distinct: BTreeSet<usize> = members.iter().map(|(_, c)| *c).collect();
                    let is_free = |c: &usize| {
                        let class = &module.classes[*c];
                        !taken.contains(c) && !class.is_port && class.nets.iter().all(Option::is_some)
                    };
                    if distinct.len() == group.members.len() && distinct.iter().all(is_free) {
                        taken.extend(&distinct);
                        groups.push(Group {
                            name: scope.fresh(&group.name, "bus"),
                            members,
                            is_port: false,
                            kind: group.kind.clone(),
                        });
                    }
                }
            }
        }
    }

    /// Joins what the written modules join, by their names, and holds it against the nets.
    fn is_faithful(&self, modules: &[Module]) -> bool {
        let mut joined: Vec<usize> = Vec::new();
        let mut of_name: BTreeMap<(usize, &str), usize> = BTreeMap::new();
        fn root(joined: &[usize], mut a: usize) -> usize {
            while joined[a] != a {
                a = joined[a];
            }
            a
        }

        let mut of_element: BTreeMap<Element, usize> = BTreeMap::new();
        for (sheet, module) in self.module.iter().enumerate() {
            let Some(module) = modules.get(*module) else {
                continue;
            };
            let first = module.sheets[0];
            for name in module.names.iter().flatten() {
                of_name.insert((sheet, name), joined.len());
                joined.push(joined.len());
            }
            for (k, port, name) in &module.joined {
                let place = self.own[first].iter().position(|p| p == k);
                let own = place.and_then(|p| self.own[sheet].get(p));
                if let (Some(own), Some(net)) = (own, of_name.get(&(sheet, name.as_str()))) {
                    of_element.insert((*own, port.clone()), *net);
                }
            }
        }
        for (sheet, module) in self.module.iter().enumerate() {
            let Some(module) = modules.get(*module) else {
                continue;
            };
            let first = module.sheets[0];
            let class_of = class_of(&module.classes);
            for copy in module.children.iter().flat_map(|c| &c.sheets) {
                let place = self.below[first].iter().position(|c| c == copy);
                let Some(below) = place.and_then(|p| self.below[sheet].get(p)) else {
                    return false;
                };
                let of = &modules[self.module[*copy]];
                let ports = of.classes.iter().zip(&of.names).filter(|(c, _)| c.is_port);
                for ((_, inside), class) in ports.zip(self.joined(first, *copy, of, &class_of)) {
                    let inside = inside.as_deref().and_then(|n| of_name.get(&(*below, n)));
                    let outside = module.names[class]
                        .as_deref()
                        .and_then(|n| of_name.get(&(sheet, n)));
                    if let (Some(a), Some(b)) = (inside, outside) {
                        let (a, b) = (root(&joined, *a), root(&joined, *b));
                        joined[a.max(b)] = a.min(b);
                    }
                }
            }
        }
        // Each net is one group of points, and each group one net.
        let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
        for (element, net) in &self.net_of {
            let Some(point) = of_element.get(element) else {
                return false;
            };
            pairs.insert((root(&joined, *point), *net));
        }
        let groups: BTreeSet<usize> = pairs.iter().map(|(g, _)| *g).collect();
        let nets: BTreeSet<usize> = pairs.iter().map(|(_, n)| *n).collect();
        // A point that is open in one copy of a sheet and not in another is alone on its net.
        let open = of_element.iter().filter(|(e, _)| !self.net_of.contains_key(*e));
        let open: Vec<usize> = open.map(|(_, point)| root(&joined, *point)).collect();
        let alone: BTreeSet<usize> = open.iter().copied().collect();
        groups.len() == pairs.len()
            && nets.len() == pairs.len()
            && alone.len() == open.len()
            && alone.is_disjoint(&groups)
    }

    fn finish(self, mut modules: Vec<Module>) -> Tree {
        let main = self.flat.sheets.len();
        // The path of every sheet, with a dot after it.
        let mut paths = vec![String::new(); main + 1];
        for sheet in std::iter::once(main).chain(0..main) {
            let Some(module) = modules.get(self.module[sheet]) else {
                continue;
            };
            let first = module.sheets[0];
            for child in &module.children {
                for (n, copy) in child.sheets.iter().enumerate() {
                    // The same place below this copy.
                    let place = self.below[first].iter().position(|c| c == copy);
                    let Some(own) = place.and_then(|p| self.below[sheet].get(p)) else {
                        continue;
                    };
                    let index = if child.sheets.len() > 1 {
                        format!("[{n}]")
                    } else {
                        String::new()
                    };
                    paths[*own] = format!("{}{}{index}.", paths[sheet], child.name);
                }
            }
        }
        let mut parts = vec![String::new(); self.flat.insts.len()];
        let mut nets = vec![String::new(); self.flat.nets.len()];
        for (sheet, path) in paths.iter().enumerate() {
            let Some(module) = modules.get(self.module[sheet]) else {
                continue;
            };
            let first = module.sheets[0];
            for (k, name) in &module.parts {
                let place = self.own[first].iter().position(|p| p == k);
                if let Some(own) = place.and_then(|p| self.own[sheet].get(p)) {
                    parts[*own] = format!("{path}{name}");
                }
            }
            let copy = module.sheets.iter().position(|s| *s == sheet).unwrap_or(0);
            for (class, name) in module.classes.iter().zip(&module.names) {
                let (Some(net), Some(name)) = (class.nets.get(copy).copied().flatten(), name) else {
                    continue;
                };
                // Every net is inside of one sheet, and leaves those below it.
                if !class.is_port {
                    nets[net] = format!("{path}{name}");
                }
            }
        }
        let scope = modules
            .last_mut()
            .map(|m| std::mem::take(&mut m.scope))
            .unwrap_or_default();
        let is_used = |kind: &&(String, Vec<String>)| modules.iter().any(|m| m.interfaces.contains(&kind.0));
        let interfaces = self.kinds.values().filter(is_used);
        let of = |(name, members): &(String, Vec<String>)| {
            (name.clone(), members.iter().map(|m| member_name(m)).collect())
        };
        Tree {
            is_faithful: self.is_faithful(&modules),
            interfaces: interfaces.map(of).collect(),
            parts,
            nets,
            scope,
            losses: self.losses,
            modules,
        }
    }
}

fn class_of(classes: &[Class]) -> BTreeMap<(usize, &str), usize> {
    let mut out = BTreeMap::new();
    for (c, class) in classes.iter().enumerate() {
        out.extend(class.elements.iter().map(|(n, port)| ((*n, port.as_str()), c)));
    }
    out
}

/// The name of a member of a harness.
fn member_name(member: &str) -> String {
    Scope::new().fresh(&ident(member, true), "net")
}

impl Group {
    /// Its members as the module names them.
    fn nets(&self) -> Vec<String> {
        let name = &self.name;
        let of = |(n, (member, _)): (usize, &(String, usize))| match self.kind {
            Some(_) => format!("{name}.{}", member_name(member)),
            None => format!("{name}[{n}]"),
        };
        self.members.iter().enumerate().map(of).collect()
    }
}

/// The lines that place a child: `nets` has for each of its copies what every port of `of` is joined to, `groups` are
/// those of the module it is placed in.
fn place_child(child: &Child, of: &Module, groups: &[Group], nets: &[Vec<String>], out: &mut Vec<String>) {
    let ports: Vec<usize> = (0..of.classes.len()).filter(|c| of.classes[*c].is_port).collect();
    let net = |copy: usize, class: usize| -> &str {
        let at = ports.iter().position(|p| *p == class);
        at.and_then(|at| nets.get(copy)?.get(at))
            .map_or("nc", String::as_str)
    };
    let whole = |kind: &Option<String>, nets: &[&str]| {
        let same =
            |g: &&Group| g.kind == *kind && g.nets().iter().map(String::as_str).eq(nets.iter().copied());
        groups.iter().find(same).map(|g| g.name.clone())
    };
    let is_array = nets.len() > 1;
    let mut block: Vec<String> = Vec::new();
    let mut after: Vec<String> = Vec::new();
    let grouped: BTreeSet<usize> = of
        .groups
        .iter()
        .filter(|g| g.is_port)
        .flat_map(|g| g.members.iter().map(|(_, c)| *c))
        .collect();
    for class in ports.iter().filter(|c| !grouped.contains(c)) {
        let Some(name) = &of.names[*class] else { continue };
        let each: Vec<&str> = (0..nets.len()).map(|copy| net(copy, *class)).collect();
        let to = match each.as_slice() {
            [first, rest @ ..] if rest.iter().all(|n| n == first) => (*first).to_owned(),
            each => whole(&None, each).unwrap_or_else(|| format!("[{}]", each.join(", "))),
        };
        block.push(format!("{name}: {to}"));
    }
    for group in of.groups.iter().filter(|g| g.is_port) {
        let name = &group.name;
        for copy in 0..nets.len() {
            let each: Vec<&str> = group.members.iter().map(|(_, c)| net(copy, *c)).collect();
            let members = group.members.iter().map(|(m, _)| member_name(m)).zip(&each);
            if is_array {
                let port = format!("{}[{copy}].{name}", child.name);
                match (whole(&group.kind, &each), &group.kind) {
                    (Some(whole), _) => after.push(format!("connect {port}, {whole}")),
                    (None, None) => after.push(entries(&format!("connect {port}, ["), &owned(&each), "]")),
                    (None, Some(_)) => {
                        after.extend(members.map(|(m, net)| format!("connect {port}.{m}, {net}")));
                    }
                }
                continue;
            }
            block.push(match (whole(&group.kind, &each), &group.kind) {
                (Some(whole), _) => format!("{name}: {whole}"),
                (None, Some(_)) => {
                    let members: Vec<String> = members.map(|(m, net)| format!("{m}: {net}")).collect();
                    format!("{name}: {{ {} }}", members.join(", "))
                }
                (None, None) if each.contains(&"nc") => {
                    let each: Vec<String> = each
                        .iter()
                        .enumerate()
                        .map(|(n, net)| format!("{name}[{n}]: {net}"))
                        .collect();
                    each.join(", ")
                }
                (None, None) => format!("{name}: [{}]", each.join(", ")),
            });
        }
    }
    let of_array = if is_array {
        format!(": [{}; {}]", of.name, nets.len())
    } else {
        String::new()
    };
    let call = format!("let {}{of_array} = {}()", child.name, of.name);
    let text = if block.is_empty() {
        call
    } else {
        entries(&format!("{call} {{ "), &block, " }")
    };
    out.extend(text.lines().map(str::to_owned));
    out.extend(after.iter().flat_map(|a| a.lines()).map(str::to_owned));
}

fn owned(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|t| (*t).to_owned()).collect()
}
