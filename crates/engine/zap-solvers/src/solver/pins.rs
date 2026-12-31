//! Pinned results as text: `zap.lock/<solver>/<subject>.toml` (docs 20, "The lock as pinned storage"). One file per
//! solver and subject, one line per item, in name order, so that a merge in Git touches only what changed.
//!
//! A file holds one [`Claim`] per distinct input. Contexts do not own results: two whose inputs are equal use one claim,
//! and one whose inputs move on leaves it to the others.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{InputHash, SolverId};
use crate::supply::merge::{UNSETTLED, entries};

/// The directory of the pins, at the project's root.
pub const LOCK_DIR: &str = "zap.lock";

/// The file of the pins of `solver` for `subject`: the module that is solved, with a suffix where a solver has several
/// results for it (`Main`, `Main.print`).
pub fn path(solver: &str, subject: &str) -> String {
    format!("{LOCK_DIR}/{solver}/{subject}.toml")
}

/// The solver and the subject of the pin file at `path`; `None` for any other file, those directly in the lock directory
/// included.
pub fn parse_path(path: &str) -> Option<(&str, &str)> {
    let (solver, file) = path.strip_prefix(LOCK_DIR)?.strip_prefix('/')?.split_once('/')?;
    let subject = file.strip_suffix(".toml")?;
    (!solver.is_empty() && !subject.is_empty() && !subject.contains('/')).then_some((solver, subject))
}

/// Who uses the result for the instance at `instance` of the design `context` builds: the context's name, with the path
/// where the subject is not the root.
pub fn user(context: &str, instance: &zap_model::Path) -> String {
    if instance.is_root() {
        context.to_owned()
    } else {
        format!("{context}:{instance}")
    }
}

/// One item of a result.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "T: DeserializeOwned"))]
pub struct Pin<T> {
    /// A hash of what was asked for this item alone. While it is the same, the item is not solved for its own sake.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asked: String,
    /// What was found. An unsolved item may have a result all the same: a part has to lie somewhere.
    #[serde(default = "Option::default", skip_serializing_if = "Option::is_none")]
    pub result: Option<T>,
    /// Why the item breaks what was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsolved: Option<String>,
}

impl<T> Pin<T> {
    pub fn solved(asked: impl Into<String>, result: T) -> Pin<T> {
        Pin {
            asked: asked.into(),
            result: Some(result),
            unsolved: None,
        }
    }

    pub fn unsolved(asked: impl Into<String>, why: impl Into<String>) -> Pin<T> {
        Pin {
            asked: asked.into(),
            result: None,
            unsolved: Some(why.into()),
        }
    }
}

/// The result of a solver for one subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pins<T> {
    pub items: BTreeMap<String, Pin<T>>,
    /// What the result was made from, for people and for who reads the result: data files with their checksums,
    /// quantities. The hash of the inputs decides, not this.
    pub from: BTreeMap<String, String>,
    /// Numbers that only ever grow (the highest designator given per prefix). A merge takes the higher one.
    pub high: BTreeMap<String, u64>,
    /// Another version of the solver made them, which may have hashed what was asked for in another way: a different
    /// [`Pin::asked`] says nothing then, only whether the result still fits.
    pub older: bool,
}

impl<T> Default for Pins<T> {
    fn default() -> Pins<T> {
        Pins {
            items: BTreeMap::new(),
            from: BTreeMap::new(),
            high: BTreeMap::new(),
            older: false,
        }
    }
}

impl<T> Pins<T> {
    /// The results there are, by item.
    pub fn results(&self) -> impl Iterator<Item = (&str, &T)> {
        self.items
            .iter()
            .filter_map(|(name, pin)| Some((name.as_str(), pin.result.as_ref()?)))
    }
}

/// A result as the file has it, whatever solver made it.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub used_by: BTreeSet<String>,
    /// The version of the solver that made it. The file has the one of its last result.
    pub version: u32,
    pub inputs: String,
    /// [`Pins::from`].
    pub from: BTreeMap<String, String>,
    pub high: BTreeMap<String, u64>,
    pub items: BTreeMap<String, toml::Value>,
}

impl Claim {
    /// The items as `T`; `None` when one of them is no `T`: another version of the solver wrote it, or a hand.
    pub fn read<T: DeserializeOwned>(&self) -> Option<Pins<T>> {
        let items = self
            .items
            .iter()
            .map(|(name, value)| Some((name.clone(), value.clone().try_into::<Pin<T>>().ok()?)))
            .collect::<Option<_>>()?;
        Some(Pins {
            items,
            from: self.from.clone(),
            high: self.high.clone(),
            older: false,
        })
    }

    /// Two branches solved the subject apart, and nobody has solved it again since.
    pub fn is_unsettled(&self) -> bool {
        self.inputs == UNSETTLED
    }

    fn same_result(&self, other: &Claim) -> bool {
        self.inputs == other.inputs
            && self.version == other.version
            && self.items == other.items
            && self.high == other.high
            && self.from == other.from
    }
}

/// Why a pin file cannot be read.
#[inception::error]
pub enum PinError {
    #[code("pins.syntax")]
    #[description("The pin file is not valid TOML.")]
    Syntax {
        #[caused_by]
        source: toml::de::Error,
    },
    #[code("pins.shape")]
    #[description("The pin file has an entry this build does not know.")]
    Shape { entry: String },
}

/// The pins of one solver for one subject.
#[derive(Clone, Debug, PartialEq)]
pub struct PinFile {
    pub solver: String,
    pub version: u32,
    claims: Vec<Claim>,
}

impl PinFile {
    pub fn new(solver: SolverId) -> PinFile {
        PinFile {
            solver: solver.name.to_owned(),
            version: solver.version,
            claims: Vec::new(),
        }
    }

    /// In the order of their first users.
    pub fn claims(&self) -> &[Claim] {
        &self.claims
    }

    pub(super) fn for_inputs(&self, inputs: &InputHash) -> Option<&Claim> {
        self.claims.iter().find(|c| c.inputs == inputs.0)
    }

    /// What `user` used last; for a new one what another uses, to start from.
    pub fn for_user(&self, user: &str) -> Option<&Claim> {
        self.claims
            .iter()
            .find(|c| c.used_by.contains(user))
            .or_else(|| self.claims.first())
    }

    /// `user` uses `result` from now on, and with it everyone who has these inputs.
    pub fn pin<T: Serialize>(&mut self, solver: SolverId, user: &str, inputs: &InputHash, result: &Pins<T>) {
        self.version = solver.version;
        let mut claim = Claim {
            used_by: BTreeSet::from([user.to_owned()]),
            version: solver.version,
            inputs: inputs.0.clone(),
            from: result.from.clone(),
            high: result.high.clone(),
            items: result
                .items
                .iter()
                .filter_map(|(name, pin)| Some((name.clone(), toml::Value::try_from(pin).ok()?)))
                .collect(),
        };
        for old in &mut self.claims {
            old.used_by.remove(user);
            if old.inputs == claim.inputs {
                claim.used_by.append(&mut old.used_by);
            }
        }
        self.claims.push(claim);
        self.tidy();
    }

    /// Every item under the name `now` gives it. One that is there under that name already wins.
    pub fn rename(&mut self, mut now: impl FnMut(&str) -> String) {
        for claim in &mut self.claims {
            let (same, moved): (Vec<_>, Vec<_>) = std::mem::take(&mut claim.items)
                .into_iter()
                .map(|(name, value)| (now(&name), name, value))
                .partition(|(to, name, _)| to == name);
            for (to, _, value) in same.into_iter().chain(moved) {
                claim.items.entry(to).or_insert(value);
            }
        }
    }
    /// Every user under the name `now` gives it.
    pub fn rename_users(&mut self, mut now: impl FnMut(&str) -> String) {
        for claim in &mut self.claims {
            claim.used_by = claim.used_by.iter().map(|user| now(user)).collect();
        }
        self.tidy();
    }
    /// Forgets the users `keep` does not know: contexts that are gone.
    pub fn retain_users(&mut self, keep: impl Fn(&str) -> bool) {
        for claim in &mut self.claims {
            claim.used_by.retain(|user| keep(user));
        }
        self.tidy();
    }

    fn tidy(&mut self) {
        self.claims.retain(|c| !c.used_by.is_empty());
        self.claims.sort_by(|a, b| a.used_by.cmp(&b.used_by));
    }

    pub fn is_empty(&self) -> bool {
        self.claims.is_empty()
    }

    pub fn to_text(&self) -> String {
        let string = |s: &str| toml::Value::String(s.to_owned()).to_string();
        let mut out = format!(
            "# Chosen by `zap solve`, kept until its inputs change; commit it.\nsolver = {}\nversion = {}\n",
            string(&self.solver),
            self.version
        );
        for claim in &self.claims {
            let users: Vec<String> = claim.used_by.iter().map(|u| string(u)).collect();
            out.push_str(&format!(
                "\n[[pinned]]\nused_by = [{}]\ninputs = {}\n",
                users.join(", "),
                string(&claim.inputs)
            ));
            if claim.version != self.version {
                out.push_str(&format!("version = {}\n", claim.version));
            }
            if !claim.from.is_empty() {
                out.push_str("\n[pinned.from]\n");
                for (name, value) in &claim.from {
                    let bare = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
                    let name = match !name.is_empty() && name.chars().all(bare) {
                        true => name.clone(),
                        false => string(name),
                    };
                    out.push_str(&format!("{name} = {}\n", string(value)));
                }
            }
            if !claim.high.is_empty() {
                out.push_str("\n[pinned.high]\n");
                for (name, value) in &claim.high {
                    out.push_str(&format!("{} = {value}\n", string(name)));
                }
            }
            out.push_str("\n[pinned.items]\n");
            for (name, value) in &claim.items {
                out.push_str(&format!("{} = {value}\n", string(name)));
            }
        }
        out
    }

    pub fn from_text(text: &str) -> Result<PinFile, PinError> {
        let mut table: toml::Table = text.parse().map_err(|e| PinError::syntax(e))?;
        let shape = |entry: &str| PinError::shape(entry.to_owned());
        let solver = match table.remove("solver") {
            Some(toml::Value::String(name)) => name,
            _ => return Err(shape("solver")),
        };
        let version = table
            .remove("version")
            .and_then(|v| u32::try_from(v.as_integer()?).ok())
            .ok_or_else(|| shape("version"))?;
        let pinned = match table.remove("pinned") {
            Some(toml::Value::Array(claims)) => claims,
            None => Vec::new(),
            Some(_) => return Err(shape("pinned")),
        };
        if let Some(other) = table.keys().next() {
            return Err(shape(other));
        }
        let mut file = PinFile {
            solver,
            version,
            claims: Vec::new(),
        };
        for claim in pinned {
            file.claims
                .push(read_claim(claim, version).ok_or_else(|| shape("pinned"))?);
        }
        file.tidy();
        Ok(file)
    }
}

/// `version` is the one of the file, for a claim that names none.
fn read_claim(claim: toml::Value, version: u32) -> Option<Claim> {
    let toml::Value::Table(mut claim) = claim else {
        return None;
    };
    let used_by = match claim.remove("used_by")? {
        toml::Value::Array(users) => users
            .into_iter()
            .map(|u| u.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let inputs = claim.remove("inputs")?.as_str()?.to_owned();
    let version = match claim.remove("version") {
        Some(own) => u32::try_from(own.as_integer()?).ok()?,
        None => version,
    };
    let from = match claim.remove("from") {
        Some(toml::Value::Table(from)) => from
            .into_iter()
            .map(|(name, v)| Some((name, v.as_str()?.to_owned())))
            .collect::<Option<_>>()?,
        None => BTreeMap::new(),
        Some(_) => return None,
    };
    let high = match claim.remove("high") {
        Some(toml::Value::Table(high)) => high
            .into_iter()
            .map(|(name, v)| Some((name, u64::try_from(v.as_integer()?).ok()?)))
            .collect::<Option<_>>()?,
        None => BTreeMap::new(),
        Some(_) => return None,
    };
    let items = match claim.remove("items") {
        Some(toml::Value::Table(items)) => items.into_iter().collect(),
        None => BTreeMap::new(),
        Some(_) => return None,
    };
    claim.is_empty().then_some(Claim {
        used_by,
        version,
        inputs,
        from,
        high,
        items,
    })
}

/// Pins of two branches made one.
#[derive(Clone, Debug, PartialEq)]
pub struct MergedPins {
    pub file: PinFile,
    /// What both sides solved differently, as `Default: c1`; the file has what the base had, and the claim counts for no
    /// input until the subject is solved again.
    pub unsettled: Vec<String>,
}

/// Merges per user and item what changed from `base` to `ours` and from `base` to `theirs`.
pub fn merge(base: Option<&PinFile>, ours: &PinFile, theirs: &PinFile) -> MergedPins {
    type Users = BTreeMap<String, Claim>;
    let users = |file: Option<&PinFile>| -> Users {
        let claims = file.iter().flat_map(|f| &f.claims);
        claims
            .flat_map(|c| {
                c.used_by.iter().map(|user| {
                    let own = Claim {
                        used_by: BTreeSet::new(),
                        ..c.clone()
                    };
                    (user.clone(), own)
                })
            })
            .collect()
    };
    let (b, o, t) = (users(base), users(Some(ours)), users(Some(theirs)));
    let (mut merged, open) = entries(&b, &o, &t);
    let mut unsettled = Vec::new();
    for user in open {
        // Gone on one side and solved again on the other: whoever solved it still needs it.
        let (Some(ours), Some(theirs)) = (o.get(&user), t.get(&user)) else {
            if let Some(left) = o.get(&user).or_else(|| t.get(&user)) {
                merged.insert(user, left.clone());
            }
            continue;
        };
        let nothing = BTreeMap::new();
        let before = b.get(&user).map_or(&nothing, |c| &c.items);
        let (items, apart) = entries(before, &ours.items, &theirs.items);
        let mut high = ours.high.clone();
        for (name, value) in &theirs.high {
            let at = high.entry(name.clone()).or_default();
            *at = (*at).max(*value);
        }
        unsettled.extend(apart.iter().map(|item| format!("{user}: {item}")));
        // Even where no item is in doubt: nobody has solved for what both sides changed together.
        let claim = Claim {
            used_by: BTreeSet::new(),
            // Of items from two versions the older one counts, or its hashes would be taken for the newer one's.
            version: ours.version.min(theirs.version),
            inputs: UNSETTLED.to_owned(),
            from: ours.from.clone(),
            high,
            items,
        };
        if apart.is_empty() {
            unsettled.push(format!("{user}: solved on both sides"));
        }
        merged.insert(user, claim);
    }
    let mut file = PinFile {
        solver: ours.solver.clone(),
        version: ours.version.max(theirs.version),
        claims: Vec::new(),
    };
    for (user, claim) in merged {
        let at = match file.claims.iter().position(|c| c.same_result(&claim)) {
            Some(at) => at,
            None => {
                file.claims.push(claim);
                file.claims.len() - 1
            }
        };
        if let Some(claim) = file.claims.get_mut(at) {
            claim.used_by.insert(user);
        }
    }
    file.tidy();
    MergedPins { file, unsettled }
}

/// [`merge`] of three versions of a pin file as text.
pub fn merge_text(base: Option<&str>, ours: &str, theirs: &str) -> Result<MergedPins, PinError> {
    let base = base.map(PinFile::from_text).transpose()?;
    Ok(merge(
        base.as_ref(),
        &PinFile::from_text(ours)?,
        &PinFile::from_text(theirs)?,
    ))
}

/// What differs between two versions of a pin file, one line each, for a person.
pub fn describe(before: Option<&PinFile>, after: Option<&PinFile>) -> Vec<String> {
    let users = |file: Option<&PinFile>| -> BTreeMap<String, Claim> {
        file.iter()
            .flat_map(|f| &f.claims)
            .flat_map(|c| c.used_by.iter().map(move |u| (u.clone(), c.clone())))
            .collect()
    };
    let (before, after) = (users(before), users(after));
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    // The same change for several users is told once.
    let mut told: BTreeMap<Vec<String>, Vec<&str>> = BTreeMap::new();
    for user in names {
        let lines = match (before.get(user), after.get(user)) {
            (None, Some(c)) => vec![format!("+ {} items pinned", c.items.len())],
            (Some(_), None) => vec!["- no longer pinned".to_owned()],
            (Some(a), Some(b)) => changes(a, b),
            (None, None) => Vec::new(),
        };
        if !lines.is_empty() {
            told.entry(lines).or_default().push(user);
        }
    }
    told.into_iter()
        .flat_map(|(lines, users)| {
            let users = users.join(", ");
            lines.into_iter().map(move |line| format!("{line} ({users})"))
        })
        .collect()
}

fn changes(a: &Claim, b: &Claim) -> Vec<String> {
    let shown = |v: &toml::Value| {
        let part = v.get("result").or_else(|| v.get("unsolved"));
        part.unwrap_or(v).to_string()
    };
    let names: BTreeSet<&String> = a.items.keys().chain(b.items.keys()).collect();
    let mut out: Vec<String> = names
        .into_iter()
        .filter_map(|name| match (a.items.get(name), b.items.get(name)) {
            (None, Some(new)) => Some(format!("+ {name}: {}", shown(new))),
            (Some(old), None) => Some(format!("- {name}: {}", shown(old))),
            (Some(old), Some(new)) if shown(old) != shown(new) => {
                Some(format!("~ {name}: {} becomes {}", shown(old), shown(new)))
            }
            _ => None,
        })
        .collect();
    if b.is_unsettled() && !a.is_unsettled() {
        out.push("~ left open by a merge".to_owned());
    } else if out.is_empty() && a.inputs != b.inputs {
        out.push("~ the inputs changed, the result did not".to_owned());
    }
    out
}
