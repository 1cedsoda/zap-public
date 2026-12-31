//! The answer to [`zap_protocol::Query::Inspect`]: an instance, port or net as the tree the inspector shows
//! (docs/19-next.typ, "Inspector as a localized tree"), with the words of std in the reader's language.

use std::collections::{BTreeMap, BTreeSet};

use zap_build::Build;
use zap_lang::Checked;
use zap_lang::outcome::Elaborated;
use zap_lang::query::design;
use zap_lang::query::path;
use zap_lang::query::world::World;
use zap_lang::text::{Texts, Vocabulary};
use zap_model::{Design, NodeKind, Path, PortType, Segment, Value};
use zap_protocol::query::{InspectKind, InspectNode, InspectSection, Inspection, LimitsInfo, SectionKind};

use super::query::field_text;

struct Inspect<'a> {
    of: &'a Elaborated,
    words: &'static Vocabulary,
    language: &'a str,
    /// What a design calls its own objects.
    titles: Option<Titles<'a>>,
}

/// The titles and names of a project: `title` where the source has one, else the vocabulary of
/// whoever declares the thing.
struct Titles<'a> {
    design: &'a design::Design,
    values: World<'a>,
    checked: &'a Checked,
    texts: Texts<'a>,
    /// The instances by their path as text.
    instances: BTreeMap<String, usize>,
}

impl<'a> Titles<'a> {
    fn of(build: &'a Build) -> Option<Titles<'a>> {
        let program = build.checked();
        let design = build.design()?;
        let instances = design.instances.iter().enumerate();
        Some(Titles {
            design,
            values: program.values(build.outside()),
            checked: &program.checked,
            texts: Texts::new(&program.checked),
            instances: instances.map(|(at, i)| (i.path.to_string(), at)).collect(),
        })
    }

    fn label(&self, path: &Path, language: &str) -> Option<String> {
        // The innermost instance around it, or itself.
        let segments = path.segments();
        let (at, below) = (0..=segments.len()).rev().find_map(|n| {
            let (instance, below) = segments.split_at_checked(n)?;
            let instance = Path::from_segments(instance.to_vec()).to_string();
            Some((*self.instances.get(&instance)?, below))
        })?;
        let below = below.iter().fold(path::Path::root(), |path, s| match s {
            Segment::Name(name) => path.child(name.as_str()),
            _ => path,
        });
        let place = (at, &below);
        let reader = [language, "en"];
        let shown = self
            .design
            .label(&self.values, &self.texts, self.checked, place, &reader)?;
        Some(shown.text)
    }
}

pub(crate) fn inspect(build: &Build, path: &str, language: &str) -> Result<Inspection, String> {
    let of = &**build.elaborated();
    let at = if path.is_empty() {
        Path::root()
    } else {
        Path::parse(path).ok_or_else(|| format!("`{path}` is not a design path"))?
    };
    let inspect = Inspect {
        of,
        words: Vocabulary::std(),
        language,
        titles: Titles::of(build),
    };
    if of.design.instance(&at).is_some() {
        let limits = build.part_limits(&at).map(|limits| LimitsInfo {
            known: limits.known.word().to_owned(),
            source: limits.known.source().map(str::to_owned),
            open: limits.open.iter().map(Path::to_string).collect(),
        });
        return Ok(Inspection {
            limits,
            ..inspect.instance(&at)
        });
    }
    if !of.design.names(&at) {
        return Err(format!("`{path}` is nothing of the design"));
    }
    let scope = declared_in(&at).unwrap_or_default();
    let node = inspect.object(&at, &scope, inspect.owner(&scope).as_deref());
    let kind = match node.kind {
        InspectKind::Port => SectionKind::Ports,
        InspectKind::Parameter => SectionKind::Parameters,
        InspectKind::Field => SectionKind::Results,
        _ => SectionKind::Nets,
    };
    Ok(Inspection {
        path: at.to_string(),
        component: None,
        label: None,
        purposes: Vec::new(),
        limits: None,
        sections: vec![InspectSection {
            kind,
            nodes: vec![node],
        }],
    })
}

/// The instance (or root) whose body declares `path`: without trailing indices and keys, then without the name.
fn declared_in(path: &Path) -> Option<Path> {
    let segments = path.segments();
    let name = segments.iter().rposition(|s| matches!(s, Segment::Name(_)))?;
    Some(Path::from_segments(segments.get(..name)?.to_vec()))
}

/// `path` as it is written below `scope`.
fn name_below(path: &Path, scope: &Path) -> String {
    let below = path.segments().get(scope.segments().len()..).unwrap_or_default();
    Path::from_segments(below.to_vec()).to_string()
}

fn node(kind: InspectKind, name: impl Into<String>, path: String) -> InspectNode {
    InspectNode {
        kind,
        name: name.into(),
        path,
        label: None,
        value: None,
        empty: false,
        children: Vec::new(),
    }
}

impl Inspect<'_> {
    fn design(&self) -> &Design {
        &self.of.design
    }

    /// The name std knows the component of `instance` by. What a project declares itself is not std's: a net `a` of
    /// a project is no "Terminal A".
    fn owner(&self, instance: &Path) -> Option<String> {
        let def = &self.design().instance(instance)?.def;
        self.of_std(def)
    }

    fn of_std(&self, name: &str) -> Option<String> {
        let name = name.rsplit("::").next().unwrap_or(name);
        self.words.entry(&format!("type.{name}"), "en")?;
        Some(name.to_owned())
    }

    fn word(&self, key: &str) -> Option<String> {
        self.words.entry(key, self.language).map(|s| s.text)
    }

    fn member(&self, area: &str, owner: Option<&str>, name: &str) -> Option<String> {
        let shown = self.words.member(area, owner?, name, self.language)?;
        Some(shown.text)
    }

    fn instance(&self, at: &Path) -> Inspection {
        let def = self.design().instance(at).map(|i| i.def.clone());
        let mut sections = Vec::new();
        let mut section = |kind, nodes: Vec<InspectNode>| {
            if !nodes.is_empty() {
                sections.push(InspectSection { kind, nodes });
            }
        };
        section(SectionKind::Parameters, self.parameters(at));
        section(
            SectionKind::Ports,
            self.declared(at, |kind| kind != NodeKind::Net),
        );
        section(SectionKind::Nets, self.declared(at, |kind| kind == NodeKind::Net));
        section(SectionKind::Content, self.content(at));
        section(SectionKind::Results, self.results(at));
        Inspection {
            path: at.to_string(),
            label: def.as_deref().and_then(|d| self.component_label(at, d)),
            component: def,
            purposes: self.purposes(at),
            limits: None,
            sections,
        }
    }

    fn title(&self, path: &Path) -> Option<String> {
        self.titles.as_ref()?.label(path, self.language)
    }

    fn component_label(&self, at: &Path, def: &str) -> Option<String> {
        self.title(at)
            .or_else(|| self.word(&format!("type.{}", self.of_std(def)?)))
    }

    fn purposes(&self, part: &Path) -> Vec<InspectNode> {
        let of = self.of.purposes.iter().filter(|p| p.part == *part);
        of.map(|p| InspectNode {
            label: self.word(&format!("meaning.{}", p.meaning)),
            value: Some(p.text()),
            ..node(InspectKind::Purpose, "purpose", String::new())
        })
        .collect()
    }

    /// The parameters: discrete ones as written, quantity ones as the field they became.
    fn parameters(&self, at: &Path) -> Vec<InspectNode> {
        let design = self.design();
        let Some(instance) = design.instance(at) else {
            return Vec::new();
        };
        let owner = self.owner(at);
        let declared = design.component(&instance.def);
        let names: BTreeSet<&String> = declared
            .into_iter()
            .flat_map(|d| d.params.keys())
            .chain(instance.params.keys())
            .collect();
        names
            .into_iter()
            .map(|name| {
                let path = at.child(name.as_str());
                let mut out = self.field(&path, InspectKind::Parameter, name, owner.as_deref());
                if let Some(value) = instance.params.get(name) {
                    let written = match value {
                        Value::Str(text) => text.clone(),
                        other => other.to_string(),
                    };
                    out.value.get_or_insert(written);
                }
                out
            })
            .collect()
    }

    /// The fields of an instance that are no parameters: what it computes.
    fn results(&self, at: &Path) -> Vec<InspectNode> {
        let design = self.design();
        let parameters = design
            .instance(at)
            .and_then(|i| design.component(&i.def))
            .map(|d| &d.params);
        let owner = self.owner(at);
        let depth = at.segments().len() + 1;
        design
            .fields()
            .iter()
            .filter(|(path, _)| path.segments().len() == depth && path.starts_with(at))
            .map(|(path, _)| (path, name_below(path, at)))
            .filter(|(_, name)| parameters.is_none_or(|p| !p.contains_key(name)))
            .map(|(path, name)| self.field(path, InspectKind::Field, &name, owner.as_deref()))
            .collect()
    }

    /// A field with its value; without one where the design has no field at `path`.
    fn field(&self, path: &Path, kind: InspectKind, name: &str, owner: Option<&str>) -> InspectNode {
        let field = self.design().field(path);
        InspectNode {
            label: self.title(path).or_else(|| self.member("field", owner, name)),
            value: field.map(|_| field_text(self.design(), path)),
            empty: field.is_some_and(|f| f.is_empty()),
            ..node(kind, name, field.map(|_| path.to_string()).unwrap_or_default())
        }
    }

    /// The ports or nets that the body of `at` declares.
    fn declared(&self, at: &Path, is: impl Fn(NodeKind) -> bool) -> Vec<InspectNode> {
        let depth = at.segments().len() + 1;
        let owner = self.owner(at);
        self.design()
            .objects()
            .iter()
            .filter(|(path, o)| path.segments().len() == depth && o.scope == *at && is(o.kind))
            .map(|(path, _)| self.object(path, at, owner.as_deref()))
            .collect()
    }

    /// A port or net with its meanings, what it is connected to, its fields and its members (`bus.sda`, `io[2]`).
    fn object(&self, path: &Path, above: &Path, owner: Option<&str>) -> InspectNode {
        let design = self.design();
        let name = name_below(path, above);
        let object = design.objects().get(path);
        let kind = match object.map(|o| o.kind) {
            Some(NodeKind::Net) => InspectKind::Net,
            Some(NodeKind::Pin | NodeKind::Port) => InspectKind::Port,
            None if design.field(path).is_some() => {
                return self.field(path, InspectKind::Field, &name, owner);
            }
            None => InspectKind::Member,
        };
        let mut children = Vec::new();
        let net = self.of.nets.iter().find(|n| n.members.contains(path));
        let meanings = match self.of.pin_meanings.get(path) {
            Some(of_pin) => Some(of_pin),
            None => net
                .filter(|n| n.name == *path)
                .and_then(|n| self.of.meanings.get(&n.name)),
        };
        for meaning in meanings.into_iter().flatten() {
            let word = meaning.split('(').next().unwrap_or(meaning);
            children.push(InspectNode {
                label: self.word(&format!("meaning.{word}")),
                value: Some(meaning.clone()),
                ..node(InspectKind::Meaning, "meaning", String::new())
            });
        }
        if let Some(net) = net {
            let others: Vec<String> = if net.name == *path {
                net.pins.iter().map(ToString::to_string).collect()
            } else {
                vec![net.name.to_string()]
            };
            if !others.is_empty() {
                children.push(InspectNode {
                    value: Some(others.join(", ")),
                    ..node(InspectKind::Connection, "net", net.name.to_string())
                });
            }
        }
        // What a member is called depends on the interface it is a member of.
        let ty = design.shape(path).ok();
        let inner = ty.as_ref().and_then(|t| match innermost(t) {
            PortType::Interface(name) => self.of_std(name),
            _ => None,
        });
        children.extend(self.below(path).into_iter().map(|child| {
            let field = design.field(&child).is_some();
            let owner = if field { Some("") } else { inner.as_deref() };
            self.object(&child, path, owner)
        }));
        InspectNode {
            label: self.title(path).or_else(|| self.member("port", owner, &name)),
            children,
            ..node(kind, name, path.to_string())
        }
    }

    /// What is one step below `path`: fields, then members.
    fn below(&self, path: &Path) -> Vec<Path> {
        let design = self.design();
        let depth = path.segments().len();
        let step = |p: &Path| {
            let segments = p.segments().get(..=depth)?;
            p.starts_with(path)
                .then(|| Path::from_segments(segments.to_vec()))
        };
        let fields = design.fields().keys().filter(|p| p.segments().len() == depth + 1);
        let fields: Vec<Path> = fields.filter_map(step).collect();
        let deep = design.fields().keys().filter(|p| p.segments().len() > depth + 1);
        let members: BTreeSet<Path> = design.nodes().keys().chain(deep).filter_map(step).collect();
        fields.into_iter().chain(members).collect()
    }

    /// The instances the body of `at` declares, each with its parameters and results.
    fn content(&self, at: &Path) -> Vec<InspectNode> {
        self.design()
            .instances()
            .iter()
            .filter(|(path, _)| declared_in(path).as_ref() == Some(at))
            .map(|(path, instance)| {
                let mut children = self.purposes(path);
                children.extend(self.parameters(path));
                children.extend(self.results(path));
                InspectNode {
                    label: self.component_label(path, &instance.def),
                    value: Some(instance.def.clone()),
                    children,
                    ..node(InspectKind::Instance, name_below(path, at), path.to_string())
                }
            })
            .collect()
    }
}

/// The type of the elements of a collection, however deep.
fn innermost(ty: &PortType) -> &PortType {
    match ty {
        PortType::Array { elem, .. } | PortType::Keyed { elem, .. } => innermost(elem),
        other => other,
    }
}

/// The headlines of `codes` in the reader's language, for those that have one; `ops.*` stands for all that begin so.
pub(crate) fn headlines(codes: &[String], language: &str) -> std::collections::BTreeMap<String, String> {
    let words = Vocabulary::std();
    let of = codes.iter().filter_map(|code| {
        let shown = words.entry(code, language)?;
        shown.translated.then(|| (code.clone(), shown.text))
    });
    let families = codes.iter().filter_map(|code| code.strip_suffix('*'));
    let of_families = families.flat_map(|family| words.starting_with(family, language));
    of.chain(of_families.map(|(code, text)| (code.to_owned(), text.to_owned())))
        .collect()
}
