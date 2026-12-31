//! Two states of the project compared ([`Query::Diff`]) and drawn ([`ViewKey::Diff`]): two revisions, the texts as they
//! are now and a revision, or two contexts.
//!
//! What is different comes from [`zap_build::compare`], which both states tell from their own files and pins; the symbols
//! are compared here, as they are drawn. A comparison takes a build of each state and all their sheets, so an editor makes
//! it in a [`CompareJob`] off its thread.
//!
//! [`Query::Diff`]: zap_protocol::Query::Diff

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_base::world::Commit;
use zap_build::compare::{Change, Kind, Nature, Subject};
use zap_build::release::NoRelease;
use zap_build::{Build, BuildOptions, Checks, compare as builds};
use zap_model::Path;
use zap_protocol::ViewKey;
use zap_protocol::compare::{
    ChangeDetail, ChangeInfo, ChangeNature, ChangePlace, ChangeSubject, DiffKind, DiffReport, RevisionInfo,
    Side, SideInfo, Sides,
};
use zap_protocol::scene::PlacedObject;
use zap_scene::board::SceneCache;

use super::codes;
use super::kept::Kept;
use super::query::NoAnswer;
use super::views::{self, Drawn};

mod job;
mod paint;

pub(super) use job::Comparisons;
pub use job::{CompareDone, CompareJob};
use paint::Both;

/// How many commits [`revisions`] lists when nobody says.
const LISTED: usize = 50;

/// What is different between two states, with everything both draw.
#[derive(Debug)]
pub struct Comparison {
    pub report: DiffReport,
    changes: Vec<Change>,
    /// By the path of the sheet's instance; the board without one.
    views: BTreeMap<Option<String>, Both>,
}

/// A build that is there, or one made for the comparison.
enum Held<'b> {
    Here(&'b Build),
    Made(Arc<Build>),
}

impl Deref for Held<'_> {
    type Target = Build;

    fn deref(&self) -> &Build {
        match self {
            Held::Here(build) => build,
            Held::Made(build) => build,
        }
    }
}

impl Comparison {
    /// Compares the two `sides` of the project that `now` is a build of (slow: it builds and lays out what is not there).
    pub fn new(now: &Build, sides: &Sides) -> Result<Comparison, NoAnswer> {
        let (old, from) = side(now, &sides.from)?;
        let (new, to) = side(now, &sides.to)?;
        let has_board = builds::has_board(&old) || builds::has_board(&new);
        if has_board {
            match (&old, &new) {
                (Held::Here(_), Held::Made(made)) => made.layout_beside(&old),
                _ => old.layout_beside(&new),
            }
        }
        let mut changes = builds::compare(&old, &new);
        let mut views = sheets(&old, &new, &mut changes);
        if has_board {
            // The meshes of what both boards have are made once.
            let mut cache = SceneCache::default();
            let mut drawn =
                |build: &Build| Some(views::draw_board(build, &views::printed(build), &mut cache));
            views.insert(None, Both::new(drawn(&old), drawn(&new), (Nm::ZERO, Nm::ZERO)));
        }
        builds::sort(&mut changes);
        let mut places: Vec<Vec<ChangePlace>> = vec![Vec::new(); changes.len()];
        // The board after the sheets.
        let ordered = views
            .iter_mut()
            .rev()
            .partition::<Vec<_>, _>(|(sheet, _)| sheet.is_some());
        for (sheet, both) in ordered.0.into_iter().rev().chain(ordered.1) {
            both.know(sheet.as_deref(), &changes);
            for (at, (min, max)) in both.places(&changes) {
                if let Some(places) = places.get_mut(at) {
                    places.push(ChangePlace {
                        sheet: sheet.clone(),
                        min_nm: (min.x.0, min.y.0),
                        max_nm: (max.x.0, max.y.0),
                    });
                }
            }
        }
        let shown: BTreeSet<&String> = places.iter().flatten().filter_map(|p| p.sheet.as_ref()).collect();
        let report = DiffReport {
            from,
            to,
            sheets: shown.into_iter().cloned().collect(),
            has_board,
            changes: changes
                .iter()
                .zip(places)
                .map(|(c, places)| told(c, places))
                .collect(),
        };
        Ok(Comparison {
            report,
            changes,
            views,
        })
    }

    /// The picture `view` names, a [`ViewKey::Diff`]; `None` when neither state has the sheet.
    pub fn draw(&self, view: &ViewKey) -> Option<Drawn> {
        let ViewKey::Diff { sheet, look, .. } = view else {
            return None;
        };
        let scene = self.views.get(sheet)?.scene(view, *look, &self.changes);
        Some(Drawn::unsourced(scene))
    }

    /// The sheets that either state has, the root's (`""`) first.
    pub fn sheets(&self) -> impl Iterator<Item = &str> {
        self.views.keys().filter_map(|sheet| sheet.as_deref())
    }
}

/// The commits that changed the project of `build`, the newest first.
pub(crate) fn revisions(build: &Build, count: Option<i64>) -> Result<Vec<RevisionInfo>, NoAnswer> {
    let count = count.map_or(LISTED, |n| usize::try_from(n).unwrap_or(0));
    let releases = build.options().releases.as_ref();
    let listed = releases.map_or(Err(NoRelease::NoRepository), |r| r.history(count));
    let listed = listed.map_err(|why| no_revision("HEAD", why))?;
    Ok(listed.iter().map(revision).collect())
}

fn revision(commit: &Commit) -> RevisionInfo {
    RevisionInfo {
        id: commit.id.to_string(),
        date: commit.date.to_string(),
        summary: commit.summary.clone(),
    }
}

fn no_revision(name: &str, why: NoRelease) -> NoAnswer {
    match why {
        NoRelease::NoRepository => NoAnswer::new(
            codes::NO_REPOSITORY,
            "the project is in no Git repository, so it has no revisions",
        ),
        NoRelease::UnknownTag => {
            NoAnswer::new(codes::UNKNOWN_REVISION, format!("there is no revision `{name}`"))
        }
        NoRelease::Unreadable(why) => NoAnswer::new(
            codes::UNREADABLE,
            format!("the project cannot be read from `{name}`: {why}"),
        ),
    }
}

/// The build of one side: `now`, or one of other files or another context.
fn side<'b>(now: &'b Build, side: &Side) -> Result<(Held<'b>, SideInfo), NoAnswer> {
    if now.options().module.is_some() {
        let message = "a module is shown by itself: show a context to compare it";
        return Err(NoAnswer::new(codes::NO_CONTEXT, message));
    }
    let own = now.context_name();
    let context = side.context.clone().or_else(|| own.clone());
    let (build, commit) = match &side.revision {
        Some(name) => {
            let releases = now.options().releases.as_ref();
            let found = releases.map_or(Err(NoRelease::NoRepository), |r| r.revision(name));
            let (commit, release) = found.map_err(|why| no_revision(name, why))?;
            let built = release.build_like(now, context.as_deref()).ok_or_else(|| {
                let message = format!("`{name}` does not have the root file of the project");
                NoAnswer::new(codes::NO_DESIGN, message)
            })?;
            (Held::Made(built), Some(revision(&commit)))
        }
        None if context == own => (Held::Here(now), None),
        None => {
            let options = BuildOptions {
                context: context.clone(),
                solve: Default::default(),
                // Another board would push out what the edits of the one that is shown go by.
                layouts: Default::default(),
                ..now.options().clone()
            };
            let built = Build::new(now.files().clone(), now.root(), options);
            (Held::Made(Arc::new(built)), None)
        }
    };
    let place = side
        .revision
        .as_deref()
        .map_or_else(String::new, |name| format!(" at `{name}`"));
    if let Some(context) = &context
        && !build.context_names().contains(context)
    {
        let message = format!("there is no context `{context}`{place}");
        return Err(NoAnswer::new(codes::NO_CONTEXT, message));
    }
    if !build.elaborated().elaborated {
        let found = &build.analysis(Checks::Edit).diagnostics;
        let why = found.iter().find(|d| d.is_error()).map_or("", |d| &d.message);
        let message = format!("the design does not elaborate{place}: {why}");
        return Err(NoAnswer::new(codes::NO_DESIGN, message));
    }
    let info = SideInfo {
        revision: side.revision.clone(),
        commit,
        context,
    };
    Ok((build, info))
}

/// The sheets of both states, the old ones laid on the new ones; what stands elsewhere on them goes into `changes`.
fn sheets(old: &Build, new: &Build, changes: &mut Vec<Change>) -> BTreeMap<Option<String>, Both> {
    let mut kept = Kept::default();
    let (labels_old, labels_new) = (views::printed(old), views::printed(new));
    let key = |path: &Path| ViewKey::Schematic {
        sheet: path.to_string(),
    };
    let design = &new.elaborated().design;
    let mut out = BTreeMap::new();
    let mut was: BTreeMap<Path, (Path, Drawn)> = old
        .sheets()
        .into_iter()
        .map(|path| {
            let drawn = kept.sheet(&key(&path), old, &labels_old, &path);
            (design.current_path(&path), (path, drawn))
        })
        .collect();
    // From here on `kept` goes on from the old design: a sheet that shows the same is not drawn twice.
    for path in new.sheets() {
        let is = kept.sheet(&key(&path), new, &labels_new, &path);
        let before = was.remove(&path).map(|(_, drawn)| drawn);
        let mut shift = (Nm::ZERO, Nm::ZERO);
        if let Some(before) = before.as_ref().filter(|b| !Arc::ptr_eq(&b.scene, &is.scene)) {
            let pairs = symbols(new, &before.scene.objects, &is.scene.objects);
            shift = most_common_step(&pairs);
            changes.extend(
                pairs
                    .iter()
                    .filter_map(|pair| moved(old, new, &path, pair, shift)),
            );
        }
        out.insert(Some(path.to_string()), Both::new(before, Some(is), shift));
    }
    for (path, before) in was.into_values() {
        let both = Both::new(Some(before), None, (Nm::ZERO, Nm::ZERO));
        out.entry(Some(path.to_string())).or_insert(both);
    }
    out
}

/// The symbols that both sheets have.
fn symbols<'s>(
    new: &Build,
    old: &'s [PlacedObject],
    now: &'s [PlacedObject],
) -> Vec<(&'s PlacedObject, &'s PlacedObject)> {
    let design = &new.elaborated().design;
    let by_path: BTreeMap<&str, &PlacedObject> = now.iter().map(|o| (o.path.as_str(), o)).collect();
    old.iter()
        .filter_map(|o| {
            let to = design.current_path(&Path::parse(&o.path)?).to_string();
            Some((o, *by_path.get(to.as_str())?))
        })
        .collect()
}

/// How far most symbols went together. A sheet is laid out around its content, so one more symbol at its edge moves all
/// the others: nobody would call them moved.
fn most_common_step(pairs: &[(&PlacedObject, &PlacedObject)]) -> (Nm, Nm) {
    let mut counts: BTreeMap<(Nm, Nm), usize> = BTreeMap::new();
    for (was, is) in pairs {
        *counts.entry(step(was, is)).or_default() += 1;
    }
    // The least step of those equally common.
    let best = counts.into_iter().max_by_key(|((x, y), n)| {
        let far = x.0.unsigned_abs().saturating_add(y.0.unsigned_abs());
        (*n, std::cmp::Reverse(far))
    });
    best.map_or((Nm::ZERO, Nm::ZERO), |(step, _)| step)
}

fn step(was: &PlacedObject, is: &PlacedObject) -> (Nm, Nm) {
    let less = |a: Nm, b: Nm| Nm(a.0.saturating_sub(b.0));
    (less(is.at.x, was.at.x), less(is.at.y, was.at.y))
}

fn moved(
    old: &Build,
    new: &Build,
    sheet: &Path,
    (was, is): &(&PlacedObject, &PlacedObject),
    shift: (Nm, Nm),
) -> Option<Change> {
    if step(was, is) == shift && (was.rotation, was.mirror) == (is.rotation, is.mirror) {
        return None;
    }
    let (from, to) = (Path::parse(&was.path)?, Path::parse(&is.path)?);
    let alike = builds::is_symbol_stated_alike((old.elaborated(), &from), (new.elaborated(), &to));
    let nature = if alike { Nature::Solved } else { Nature::Layout };
    let mut change = Change::new(Subject::Symbol, Kind::Moved, nature);
    change.was = Some(was.path.clone());
    change.is = Some(is.path.clone());
    change.designator = builds::designator(new, &to);
    change.sheets.insert(sheet.to_string());
    let at = |p: Point2| Some(builds::point(p));
    change.detail("position", at(was.at), at(is.at));
    let turn = |o: &PlacedObject| Some(builds::turn(o.rotation));
    change.detail("rotation", turn(was), turn(is));
    change.detail(
        "mirror",
        Some(was.mirror.to_string()),
        Some(is.mirror.to_string()),
    );
    Some(change)
}

fn told(change: &Change, places: Vec<ChangePlace>) -> ChangeInfo {
    ChangeInfo {
        subject: match change.subject {
            Subject::Part => ChangeSubject::Part,
            Subject::Net => ChangeSubject::Net,
            Subject::Bom => ChangeSubject::Bom,
            Subject::Board => ChangeSubject::Board,
            Subject::Placement => ChangeSubject::Placement,
            Subject::Copper => ChangeSubject::Copper,
            Subject::Symbol => ChangeSubject::Symbol,
        },
        kind: match change.kind {
            Kind::Added => DiffKind::Added,
            Kind::Removed => DiffKind::Removed,
            Kind::Moved => DiffKind::Moved,
            Kind::Changed => DiffKind::Changed,
        },
        nature: match change.nature {
            Nature::Electrical => ChangeNature::Electrical,
            Nature::Supply => ChangeNature::Supply,
            Nature::Layout => ChangeNature::Layout,
            Nature::Naming => ChangeNature::Naming,
            Nature::Solved => ChangeNature::Solved,
        },
        was: change.was.clone(),
        is: change.is.clone(),
        designator: change.designator.clone(),
        layers: change.layers.iter().cloned().collect(),
        details: change
            .details
            .iter()
            .map(|d| ChangeDetail {
                what: d.what.clone(),
                was: d.was.clone(),
                is: d.is.clone(),
            })
            .collect(),
        places,
    }
}
