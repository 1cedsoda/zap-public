//! Small read helpers over the part world shared by rules, sync and the read models.

use crate::mentions::{MENTION, PROMOTION};
use std::sync::Arc;
use zs_identity::{
    OUTLINE, Outline, PACKAGE_NAME, PackageName, Resolved, Stated, maker_package, resolve_name,
};
use zs_model::{Claim, EntityKind, Hash, Id, Key, LicenceClass, Route, Scope, TermsRef, Unit, Value};
use zs_overlap::{PACKAGE_PROPERTIES, Policy, Reliability};
use zs_store::Reads;
use zs_terms::Audience;

pub(crate) const DECLARED: &str = "terms.declared";

pub(crate) fn err<E: ToString>(e: E) -> String {
    e.to_string()
}

pub(crate) fn visible(c: &Claim, audience: &Audience) -> bool {
    match &c.scope {
        Scope::Public => true,
        Scope::Tenant(t) => audience == &Audience::Tenant(t.clone()),
    }
}

pub(crate) fn scope_visible(s: &Scope, audience: &Audience) -> bool {
    match s {
        Scope::Public => true,
        Scope::Tenant(t) => audience == &Audience::Tenant(t.clone()),
    }
}

pub(crate) fn refs(claims: &[Arc<Claim>]) -> Vec<&Claim> {
    claims.iter().map(|c| &**c).collect()
}

pub(crate) fn public_claims(p: &dyn Reads, subject: &Id) -> Vec<Arc<Claim>> {
    let mut v = values(p, subject);
    v.retain(|c| c.scope == Scope::Public);
    v
}

/// The claims that state a value of the subject. That a document names it, and how it became a part, is
/// about the number and not about the part.
pub(crate) fn values(p: &dyn Reads, subject: &Id) -> Vec<Arc<Claim>> {
    let mut v = p.claims(subject);
    v.retain(|c| ![MENTION, PROMOTION].contains(&c.property.as_str()));
    v
}

/// The latest public claim of a property.
pub(crate) fn latest(p: &dyn Reads, subject: &Id, property: &str) -> Option<Arc<Claim>> {
    p.claims_of(subject, &[property])
        .into_iter()
        .filter(|c| c.scope == Scope::Public)
        .max_by_key(|c| c.id)
}

pub(crate) fn text(p: &dyn Reads, subject: &Id, property: &str) -> Option<String> {
    latest(p, subject, property).and_then(|c| c.value.as_text().map(str::to_owned))
}

/// Manufacturer slug and normalized number from the golden key.
pub(crate) fn golden(p: &dyn Reads, id: &Id) -> Option<(String, String)> {
    p.identity(id)?
        .keys
        .iter()
        .find(|k| k.namespace == "mpn")
        .and_then(|k| k.value.split_once('/').map(|(m, n)| (m.to_owned(), n.to_owned())))
}

pub(crate) fn mpn_of(p: &dyn Reads, id: &Id) -> String {
    text(p, id, "mpn")
        .or_else(|| golden(p, id).map(|(_, n)| n))
        .or_else(|| p.identity(id).map(|i| i.label.clone()))
        .unwrap_or_default()
}

pub(crate) fn manufacturer_of(p: &dyn Reads, id: &Id) -> String {
    text(p, id, "manufacturer")
        .or_else(|| golden(p, id).map(|(m, _)| m))
        .unwrap_or_default()
}

/// The names a package identity goes by, the plain ones of its outline included.
pub(crate) fn package_names_of(p: &dyn Reads, id: &Id) -> Vec<String> {
    let Some(i) = p.identity(id) else {
        return vec![];
    };
    i.keys
        .iter()
        .filter(|k| k.namespace == PACKAGE_NAME)
        .map(|k| k.value.clone())
        .collect()
}

/// The outline a package identity is. One without an outline key was made from a name, which then decides.
pub(crate) fn outline_of(p: &dyn Reads, id: &Id) -> Option<Outline> {
    let keys = &p.identity(id)?.keys;
    keys.iter()
        .find(|k| k.namespace == OUTLINE)
        .and_then(|k| Outline::from_form(&k.value))
        .or_else(|| {
            package_names_of(p, id)
                .iter()
                .find_map(|n| resolve_name(n, &Stated::default()).chosen().cloned())
        })
}

/// What the claims of a part say its package is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PartPackage {
    /// The label of the outline, else the name in one spelling.
    pub name: String,
    pub resolved: Resolved,
}

impl PartPackage {
    fn new(text: &str, resolved: Resolved) -> PartPackage {
        let name = match resolved.chosen() {
            Some(o) => o.label(),
            None => PackageName::parse(text).map_or_else(|| text.to_owned(), |n| n.name()),
        };
        PartPackage { name, resolved }
    }

    /// Whether a rule reads the name: only then it is worth an identity of its own.
    pub fn readable(&self) -> bool {
        self.outline().is_some() || PackageName::parse(&self.name).is_some()
    }

    /// Whether a library footprint this package's outline cannot be compared with goes by its name.
    fn names(&self, label: &str) -> bool {
        let stem = label.rsplit(':').next().unwrap_or(label);
        match (PackageName::parse(&self.name), PackageName::parse(stem)) {
            (Some(a), Some(b)) => a.name() == b.name(),
            (None, None) => stem.to_uppercase().contains(&self.name.to_uppercase()),
            _ => false,
        }
    }

    pub fn outline(&self) -> Option<&Outline> {
        self.resolved.chosen()
    }

    /// The keys its package identity has, the outline first.
    pub fn keys(&self) -> Vec<Key> {
        self.outline()
            .map_or_else(|| vec![Key::new(PACKAGE_NAME, &self.name)], Outline::keys)
    }

    pub fn identity(&self, p: &dyn Reads) -> Option<Id> {
        self.keys().iter().find_map(|k| p.lookup(k))
    }
}

/// The package of a part: the [`zs_overlap::reduce_package`] winner among its `package` and `package_text`
/// claims and `rel.package` relations. A reviewer decides first, a distributor or library next, an
/// extraction only alone. What the winning name leaves open, the part's pitch and the names that agree with
/// it settle. Without any of them the ordering tables that name the part count.
pub(crate) fn package_statement(p: &dyn Reads, part: &Id) -> Option<PartPackage> {
    let names = [PACKAGE_PROPERTIES.as_slice(), &["rel.package", "pitch"]].concat();
    let mut public = p.claims_of(part, &names);
    if public.iter().all(|c| c.property == "pitch") {
        public.extend(crate::mentions::package_claims(p, part));
    }
    public.retain(|c| c.scope == Scope::Public);
    let claims = refs(&public);
    let text_of = |c: &Claim| -> Option<String> {
        let t = c.value.as_text()?;
        if PACKAGE_PROPERTIES.contains(&c.property.as_str()) {
            // A name no rule reads still says that the part is in that package, and not in another one an
            // extraction or a linked symbol names.
            return t.chars().any(char::is_alphanumeric).then(|| t.to_owned());
        }
        // A distributor's relation points at the outline its text was taken to mean; beside the text it
        // would pass the assumption off as a fact.
        let texted = claims.iter().any(|o| {
            PACKAGE_PROPERTIES.contains(&o.property.as_str()) && o.source.connection == c.source.connection
        });
        if c.property != "rel.package" || texted {
            return None;
        }
        let id = p.resolve(&Id(t.to_owned()))?;
        outline_of(p, &id)
            .map(|o| o.form())
            .or_else(|| package_names_of(p, &id).into_iter().next())
    };
    let named: Vec<(Claim, Resolved)> = claims
        .iter()
        .filter_map(|c| {
            let text = text_of(c)?;
            let resolved = resolve_name(&text, &Stated::default());
            let mut c = (*c).clone();
            c.property = "package".into();
            c.value = Value::text(text);
            Some((c, resolved))
        })
        .collect();
    let stated: Vec<&Claim> = named.iter().map(|(c, _)| c).collect();
    let r = zs_overlap::reduce_package(&stated, &Policy::default(), &Reliability::default())?;
    let (winner, plain) = named.iter().find(|(c, _)| c.id == r.chosen)?;
    let text = winner.value.as_text()?;
    let mut resolved = resolve_name(text, &Stated::pitch(pitch_of(&claims, plain)));
    if !resolved.is_unique()
        && let Some((_, o)) = named
            .iter()
            .rev()
            .find(|(_, o)| o.is_unique() && o.chosen().is_some_and(|o| resolved.admits(o)))
    {
        resolved = o.clone();
    }
    // Then the package code the maker put into the part number.
    if !resolved.is_unique()
        && let Some((maker, _)) = golden(p, part)
        && let Some(coded) = maker_package(
            &maker,
            &mpn_of(p, part),
            PackageName::parse(text).map(|n| n.terminals),
        )
        && let own @ Resolved::Unique(_) = coded.resolve(&Stated::default())
        && own.compatible(&resolved)
    {
        resolved = own;
    }
    Some(PartPackage::new(text, resolved))
}

/// The package of a part with its identity; `None` until [`crate::discover::packages`] made one.
pub(crate) fn package_of(p: &dyn Reads, part: &Id) -> Option<(Id, PartPackage)> {
    let said = package_statement(p, part)?;
    Some((said.identity(p)?, said))
}

/// The pitch claim of a part in millimetres. An extracted one counts only if the extraction's package agrees
/// with `package`, since a datasheet section for a sibling package states the sibling's pitch, and only if
/// the datasheet states it: a nominal one was derived from the name it would settle.
fn pitch_of(claims: &[&Claim], package: &Resolved) -> Option<f64> {
    let mut extracted = claims
        .iter()
        .filter(|c| c.route == Route::Extract && c.property == "package")
        .peekable();
    let extraction_agrees = extracted.peek().is_none()
        || extracted.any(|c| {
            c.value
                .as_text()
                .is_some_and(|t| resolve_name(t, &Stated::default()).compatible(package))
        });
    claims
        .iter()
        .rev()
        .filter(|c| c.property == "pitch")
        .filter(|c| {
            c.route != Route::Extract || extraction_agrees && c.confidence > zs_extract::NOMINAL_CONFIDENCE
        })
        .find_map(|c| match c.value {
            Value::Quantity {
                value,
                unit: Unit::Metre,
            } => Some(value * 1000.0),
            _ => None,
        })
}
/// Symbol identities linked to a part by a `link` candidate that was not rejected.
pub(crate) fn linked_symbols(p: &dyn Reads, part: &Id) -> Vec<Id> {
    let me = p.resolve(part);
    let mut out = Vec::new();
    for c in p.candidates_of(part) {
        if c.advice != "link" || c.resolved.as_deref() == Some("distinct") {
            continue;
        }
        let (a, b) = (p.resolve(&c.a), p.resolve(&c.b));
        let other = if a == me {
            b
        } else if b == me {
            a
        } else {
            continue;
        };
        if let Some(o) = other
            && p.identity(&o).is_some_and(|i| i.kind == EntityKind::Symbol)
            && !out.contains(&o)
        {
            out.push(o);
        }
    }
    out
}

/// Reference designator from a category text.
pub(crate) fn reference_for(category: &str) -> &'static str {
    let c = category.to_lowercase();
    if c.contains("resistor") {
        "R"
    } else if c.contains("capacitor") {
        "C"
    } else if c.contains("ferrite") {
        "FB"
    } else if c.contains("inductor") {
        "L"
    } else if c.contains("light emitting")
        || c.contains("led")
        || c.contains("diode")
        || c.contains("rectifier")
        || c.contains("tvs")
    {
        "D"
    } else if c.contains("transistor") || c.contains("mosfet") {
        "Q"
    } else if c.contains("crystal") || c.contains("oscillator") || c.contains("resonator") {
        "Y"
    } else if c.contains("connector") || c.contains("usb") {
        "J"
    } else {
        "U"
    }
}

/// The outline of a library footprint: what its connection measured on the pads, else what its name (KiCad
/// stem, LibrePCB name or keywords) can mean.
fn source_outline(p: &dyn Reads, id: &Id) -> Resolved {
    if let Some(o) = text(p, id, "outline").and_then(|t| Outline::from_form(&t)) {
        return Resolved::Unique(o);
    }
    let under = p.identity(id).and_then(|i| {
        let parents = i.parents.iter().rev().filter_map(|x| p.identity(x));
        parents.into_iter().find_map(|x| {
            let k = x.keys.iter().find(|k| k.namespace == OUTLINE)?;
            Outline::from_form(&k.value)
        })
    });
    if let Some(o) = under {
        return Resolved::Unique(o);
    }
    let label = p.identity(id).map(|i| i.label.clone()).unwrap_or_default();
    let stem = label.rsplit(':').next().unwrap_or(&label);
    let keywords = text(p, id, "keywords").unwrap_or_default();
    std::iter::once(stem)
        .chain(keywords.split(','))
        .map(|n| resolve_name(n.trim(), &Stated::default()))
        .find(|r| *r != Resolved::Unknown)
        .unwrap_or(Resolved::Unknown)
}

/// Footprint source identities of a part, like for like: sources drawn for the part's outline first, those
/// whose outline is not certain next, and, while the part's outline is assumed, those of the outlines it
/// could be last. A linked symbol's footprint or a LibrePCB device's package of another outline is dropped,
/// also when the part's package is known by name only: then a source must go by that name.
/// At equal fit, linked sources come before the library footprints under the package identity.
/// `(identity, connection)`.
pub(crate) fn footprint_sources(p: &dyn Reads, part: &Id) -> Vec<(Id, String)> {
    let mut linked: Vec<(Id, String)> = Vec::new();
    fn push(out: &mut Vec<(Id, String)>, id: Id, conn: String) {
        if !out.iter().any(|(i, _)| *i == id) {
            out.push((id, conn));
        }
    }
    let rel = |subject: &Id, out: &mut Vec<(Id, String)>| {
        for c in p
            .claims_of(subject, &["rel.footprint"])
            .into_iter()
            .filter(|c| c.scope == Scope::Public)
        {
            if let Some(id) = c.value.as_text().and_then(|t| p.resolve(&Id(t.to_owned()))) {
                push(out, id, c.source.connection.clone());
            }
        }
    };
    for s in linked_symbols(p, part) {
        rel(&s, &mut linked);
    }
    rel(part, &mut linked);
    let Some(said) = package_statement(p, part) else {
        return linked;
    };
    let letter = text(p, part, "category")
        .map(|c| reference_for(&c))
        .unwrap_or("U");
    let fit = |id: &Id| -> Option<u8> {
        let source = source_outline(p, id);
        match (said.outline(), &source) {
            (Some(want), Resolved::Unique(o)) if o == want => Some(0),
            (_, Resolved::Unique(o)) if said.resolved.admits(o) => Some(2),
            (Some(want), _) => source.admits(want).then_some(1),
            (None, _) => p.identity(id).is_some_and(|i| said.names(&i.label)).then_some(1),
        }
    };
    let mut ranked: Vec<(u8, u8, u8, usize, String, Id, String)> = Vec::new();
    for (i, (id, conn)) in linked.into_iter().enumerate() {
        if let Some(f) = fit(&id) {
            ranked.push((f, 0, 0, i, String::new(), id, conn));
        }
    }
    let mut packages: Vec<Id> = said.identity(p).into_iter().collect();
    if let Resolved::Default { others, .. } = &said.resolved {
        packages.extend(others.iter().filter_map(|o| p.lookup(&o.key())));
    }
    for pkg in &packages {
        for i in p.children(pkg) {
            let conn = if i.keys.iter().any(|k| k.namespace == "kicad.footprint") {
                "kicad"
            } else if i.keys.iter().any(|k| k.namespace == "librepcb.package") {
                "librepcb"
            } else {
                continue;
            };
            let Some(f) = fit(&i.id) else {
                continue;
            };
            let stem = i.label.rsplit(':').next().unwrap_or(&i.label);
            ranked.push((
                f,
                1,
                u8::from(!stem.starts_with(&format!("{letter}_"))),
                i.label.len(),
                i.label.clone(),
                i.id.clone(),
                conn.to_owned(),
            ));
        }
    }
    ranked.sort();
    let mut out = Vec::new();
    for (_, _, _, _, _, id, conn) in ranked {
        push(&mut out, id, conn);
    }
    out
}

/// The latest source file of an identity with this media type.
pub(crate) fn source_file(p: &dyn Reads, id: &Id, media: &str) -> Option<Hash> {
    p.files_of(id, Some(zs_model::ArtifactKind::SourceFile))
        .into_iter()
        .rev()
        .find(|a| a.media_type == media)
        .map(|a| a.hash.clone())
}

/// `(connection, locator, upstream)` of the latest locator claim of a property.
pub(crate) fn locator(
    p: &dyn Reads,
    subject: &Id,
    property: &str,
) -> Option<(String, String, Option<String>)> {
    let c = latest(p, subject, property)?;
    let (conn, loc) = c.value.as_text()?.split_once('|')?;
    Some((conn.to_owned(), loc.to_owned(), c.upstream.clone()))
}

/// 3D model locators reachable from a part, STEP first.
/// Every datasheet locator of a part once, the one stated last first.
pub(crate) fn document_locators(p: &dyn Reads, part: &Id) -> Vec<(String, String, Option<String>)> {
    let mut out: Vec<(String, String, Option<String>)> = Vec::new();
    for c in p.claims_of(part, &["locator.document"]).iter().rev() {
        if c.scope != Scope::Public {
            continue;
        }
        if let Some((conn, loc)) = c.value.as_text().and_then(|t| t.split_once('|'))
            && !out.iter().any(|(c, l, _)| c == conn && l == loc)
        {
            out.push((conn.to_owned(), loc.to_owned(), c.upstream.clone()));
        }
    }
    out
}
pub(crate) fn model_locators(p: &dyn Reads, part: &Id) -> Vec<(String, String)> {
    let mut subjects = vec![part.clone()];
    subjects.extend(footprint_sources(p, part).into_iter().map(|(i, _)| i));
    let mut out: Vec<(String, String)> = Vec::new();
    for s in subjects {
        for c in p
            .claims_of(&s, &["locator.model3d"])
            .into_iter()
            .filter(|c| c.scope == Scope::Public)
        {
            if let Some((conn, loc)) = c.value.as_text().and_then(|t| t.split_once('|')) {
                let v = (conn.to_owned(), loc.to_owned());
                if !out.contains(&v) {
                    out.push(v);
                }
            }
        }
    }
    out.sort_by_key(|(_, l)| !l.to_lowercase().ends_with(".step"));
    out
}

pub(crate) fn current_ref(p: &dyn Reads, id: &str) -> TermsRef {
    p.latest_terms(id).map(|t| t.reference()).unwrap_or(TermsRef {
        id: id.to_owned(),
        version: 1,
    })
}

pub(crate) fn class_name(c: LicenceClass) -> String {
    serde_json::to_value(c)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_model::{Identity, IdentityStatus, SourceRef};
    use zs_store::{Event, Store};

    /// Ids of the first store: any text is an id, and these are easy to read in a test.
    fn id(kind: EntityKind, n: u64) -> Id {
        Id(format!("{}-{n:06}", kind.prefix()))
    }

    fn identity(kind: EntityKind, n: u64, label: &str, keys: Vec<Key>, parents: Vec<Id>) -> Event {
        Event::IdentityCreated {
            identity: Identity {
                id: id(kind, n),
                kind,
                label: label.into(),
                keys,
                status: IdentityStatus::Active,
                parents,
            },
        }
    }

    fn package(n: u64, name: &str) -> Event {
        let keys = PartPackage::new(name, resolve_name(name, &Stated::default())).keys();
        identity(EntityKind::Package, n, name, keys, vec![])
    }

    fn footprint(n: u64, label: &str, parent: u64) -> Event {
        identity(
            EntityKind::Package,
            n,
            label,
            vec![Key::new("kicad.footprint", label)],
            vec![id(EntityKind::Package, parent)],
        )
    }

    fn claim(subject: &Id, route: Route, property: &str, value: Value, rule: Option<&str>) -> Event {
        let (connection, upstream) = match route {
            Route::Extract => ("zapsourcing", Some("manufacturer:microchip".to_owned())),
            _ => ("jlcpcb", None),
        };
        Event::ClaimAdded {
            claim: Claim {
                id: 0,
                subject: subject.clone(),
                property: property.into(),
                value,
                source: SourceRef {
                    connection: connection.into(),
                    record: "r".into(),
                },
                upstream,
                route,
                evidence: vec![],
                confidence: 0.95,
                conditions: vec![],
                valid_from: None,
                recorded: zs_model::now(),
                change_set: 0,
                terms: TermsRef {
                    id: connection.into(),
                    version: 1,
                },
                scope: Scope::Public,
                rule: rule.map(str::to_owned),
            },
        }
    }

    const OLD: Option<&str> = Some("extract.datasheet@1004:package@1");

    /// LCSC C6203: JLCPCB sells the SOIC-8; an older extractor read `SOT-23-3` (and its 0.5 mm pitch) from
    /// a datasheet that covers several packages.
    #[test]
    fn the_distributor_package_beats_a_disagreeing_extraction() {
        let s = Store::memory();
        let part = id(EntityKind::Part, 1);
        let soic = id(EntityKind::Package, 1);
        s.append(vec![
            package(1, "SOIC-8"),
            package(2, "SOT-23-3"),
            footprint(3, "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm", 1),
            package(4, "SOIC-8_P0.5mm"),
            footprint(5, "Package_SO:Odd-SOIC-8_P0.5mm", 4),
            identity(EntityKind::Part, 1, "MCP1700", vec![], vec![]),
            claim(&part, Route::Import, "package_text", Value::text("SOIC-8"), None),
            claim(
                &part,
                Route::Import,
                "rel.package",
                Value::text(soic.as_str()),
                None,
            ),
            claim(&part, Route::Extract, "package", Value::text("SOT-23-3"), OLD),
            claim(
                &part,
                Route::Extract,
                "pitch",
                Value::qty(0.5e-3, Unit::Metre),
                OLD,
            ),
        ])
        .unwrap();
        let p = &s;
        let named = |id: &Id| package_of(p, id).map(|(i, s)| (i, s.name));
        assert_eq!(named(&part), Some((soic, "SOIC-8".to_owned())));
        // The pitch came with the losing package, so it does not pull the 0.5 mm variant in.
        let sources = footprint_sources(p, &part);
        assert_eq!(sources, vec![(id(EntityKind::Package, 3), "kicad".to_owned())]);

        // Alone, the extraction names the package.
        let other = id(EntityKind::Part, 2);
        s.append(vec![
            identity(EntityKind::Part, 2, "X", vec![], vec![]),
            claim(&other, Route::Extract, "package", Value::text("SOT-23-3"), OLD),
        ])
        .unwrap();
        assert_eq!(named(&other).map(|(_, n)| n), Some("SOT-23-3".to_owned()));
    }

    /// MDD's SS34F: `SMAF` once had no outline, and the SMA footprint of the `SS34` symbol took its place.
    #[test]
    fn a_package_known_by_name_only_refuses_the_footprint_of_another() {
        let s = Store::memory();
        let part = id(EntityKind::Part, 1);
        let linked = |n: u64| {
            let to = Value::text(id(EntityKind::Package, n).as_str());
            claim(&part, Route::Import, "rel.footprint", to, None)
        };
        let odd = vec![Key::new("kicad.footprint", "D_SMXF")];
        s.append(vec![
            package(1, "SMA"),
            footprint(2, "Diode_SMD:D_SMA", 1),
            identity(EntityKind::Package, 3, "Diode_SMD:D_SMXF", odd, vec![]),
            identity(EntityKind::Part, 1, "SS34F", vec![], vec![]),
            linked(2),
            linked(3),
        ])
        .unwrap();
        let sources = || -> Vec<Id> {
            let found = footprint_sources(&s, &part);
            found.into_iter().map(|(i, _)| i).collect()
        };
        let pkg = |n| id(EntityKind::Package, n);
        assert_eq!(sources(), vec![pkg(2), pkg(3)], "nothing names the package");
        let sold = Value::text("SMXF");
        s.append(vec![
            claim(&part, Route::Import, "package_text", sold, None),
            claim(&part, Route::Extract, "package", Value::text("SMA"), OLD),
        ])
        .unwrap();
        let said = package_statement(&s, &part).unwrap();
        assert_eq!((said.name.as_str(), said.outline()), ("SMXF", None));
        assert_eq!(sources(), vec![pkg(3)], "only the footprint of that name");
    }

    /// TI's DSG is a 2 × 2 mm WSON-8; the ordering table only says eight leads.
    #[test]
    fn the_package_code_in_the_part_number_settles_a_no_lead_body() {
        let s = Store::memory();
        let add = |n: u64, maker: &str| {
            let part = id(EntityKind::Part, n);
            let key = Key::new("mpn", format!("{maker}/TMP1075DSGR"));
            let sold = Value::text("WSON-8");
            s.append(vec![
                identity(EntityKind::Part, n, "TMP1075DSGR", vec![key], vec![]),
                claim(&part, Route::Import, "package_text", sold, None),
            ])
            .unwrap();
            package_statement(&s, &part).unwrap()
        };
        let ti = add(1, "ti");
        assert_eq!(ti.outline().map(|o| o.body), Some((2.0, 2.0)));
        assert!(ti.resolved.is_unique());
        let other = add(2, "acme");
        assert_eq!(other.outline(), None, "no body is assumed");
        assert!(other.resolved.assumed().is_some());
    }

    #[test]
    fn footprints_that_fit_the_known_pitch_come_first() {
        let s = Store::memory();
        let part = id(EntityKind::Part, 1);
        let fp = |n| (id(EntityKind::Package, n), "kicad".to_owned());
        s.append(vec![
            package(1, "TSSOP-20"),
            footprint(2, "Package_SO:TSSOP-20_4.4x6.5mm_P0.65mm", 1),
            package(3, "TSSOP-20_P0.5mm"),
            footprint(4, "Package_SO:TSSOP-20_4.4x5mm_P0.5mm", 3),
            package(5, "SOT-23-3"),
            footprint(6, "Package_TO_SOT_SMD:SOT-23", 5),
            package(7, "SOT-23-3_MO-178"),
            footprint(8, "Package_TO_SOT_SMD:SOT-23-3", 7),
            identity(EntityKind::Part, 1, "TSSOP part", vec![], vec![]),
            claim(
                &part,
                Route::Import,
                "package_text",
                Value::text("TSSOP-20"),
                None,
            ),
        ])
        .unwrap();
        // Nothing says which pitch: the usual one is an assumption, so the other stays in sight behind it.
        let assumed = |id: &Id| package_statement(&s, id).unwrap().resolved.assumed();
        assert!(assumed(&part).is_some());
        assert_eq!(footprint_sources(&s, &part), vec![fp(2), fp(4)]);
        s.append(vec![
            claim(&part, Route::Extract, "package", Value::text("TSSOP-20"), OLD),
            claim(
                &part,
                Route::Extract,
                "pitch",
                Value::qty(0.5e-3, Unit::Metre),
                OLD,
            ),
        ])
        .unwrap();
        assert_eq!(assumed(&part), None);
        assert_eq!(footprint_sources(&s, &part), vec![fp(4)]);

        // A package text that names the outline picks the MO-178 land pattern over KiCad's TO-236 `SOT-23`.
        let sot = id(EntityKind::Part, 2);
        s.append(vec![
            identity(EntityKind::Part, 2, "SOT part", vec![], vec![]),
            claim(
                &sot,
                Route::Import,
                "package_text",
                Value::text("SOT-23-3 (MO-178)"),
                None,
            ),
        ])
        .unwrap();
        assert_eq!(footprint_sources(&s, &sot), vec![fp(8)]);
        let plain = id(EntityKind::Part, 3);
        s.append(vec![
            identity(EntityKind::Part, 3, "plain SOT part", vec![], vec![]),
            claim(&plain, Route::Import, "package_text", Value::text("SOT-23"), None),
        ])
        .unwrap();
        assert_eq!(footprint_sources(&s, &plain), vec![fp(6), fp(8)]);
    }
}
