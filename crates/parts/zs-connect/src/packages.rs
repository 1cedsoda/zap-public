//! Package identities of library footprints and package names. A drawn footprint is an outline by its pads;
//! its name only settles what the pads leave open.

use crate::record::{Fact, Parent};
use zs_check::outline_of_footprint;
use zs_identity::{Outline, PACKAGE_NAME, PackageName, Resolved, Stated};
use zs_ir::Footprint;
use zs_model::{EntityKind, Key, Value};

/// The package identity of an outline: its key first, then the names that mean only it.
pub fn outline_parent(o: &Outline) -> Parent {
    Parent {
        entity: EntityKind::Package,
        keys: o.keys(),
        label: o.label(),
    }
}

/// The package identity of a library footprint. A name whose outline would be an assumption gives none; one
/// that no outline is known for (`TSSOPW-28`) still names a package.
pub fn footprint_parent(fp: Option<&Footprint>, name: &str) -> Option<Parent> {
    let outline = match fp {
        Some(fp) => outline_of_footprint(fp, name).outline().cloned(),
        None => match zs_identity::resolve_name(name, &Stated::default()) {
            Resolved::Unique(o) => Some(o),
            _ => None,
        },
    };
    if let Some(o) = outline {
        return Some(outline_parent(&o));
    }
    let n = PackageName::parse(name)?;
    (n.resolve(&Stated::default()) == Resolved::Unknown).then(|| Parent {
        entity: EntityKind::Package,
        keys: vec![Key::new(PACKAGE_NAME, n.name())],
        label: n.name(),
    })
}

/// The package identity a distributor's package text leads to: the outline it means, assumed or not. The text
/// itself is a claim beside it, so the assumption stays visible.
pub fn text_parent(text: &str) -> Option<Parent> {
    let n = PackageName::parse(text)?;
    Some(match n.resolve(&Stated::default()).chosen() {
        Some(o) => outline_parent(o),
        None => Parent {
            entity: EntityKind::Package,
            keys: vec![Key::new(PACKAGE_NAME, n.name())],
            label: n.name(),
        },
    })
}

/// The outline a footprint record states, for readers that hold no geometry.
pub fn outline_fact(parent: Option<&Parent>) -> Option<Fact> {
    let key = parent?
        .keys
        .iter()
        .find(|k| k.namespace == zs_identity::OUTLINE)?;
    Some(Fact::own("outline", Value::text(&key.value)))
}

/// The packages a sync asks for. Every variant of a wanted package counts (another pitch or lead span), so
/// the engine can choose by outline once it knows more.
pub struct Wanted(Vec<(PackageName, Resolved)>);

impl Wanted {
    pub fn new(packages: &[String]) -> Wanted {
        Wanted(
            packages
                .iter()
                .filter_map(|s| {
                    let n = PackageName::parse(s)?;
                    let r = n.resolve(&Stated::default());
                    Some((n, r))
                })
                .collect(),
        )
    }

    pub fn has(&self, name: &PackageName) -> bool {
        let means = name.resolve(&Stated::default());
        self.0
            .iter()
            .any(|(w, r)| w.variant_of(name) || r.compatible(&means))
    }
}
