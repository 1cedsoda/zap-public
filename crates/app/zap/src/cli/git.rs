//! `zap init`, `zap diff` and `zap merge`: Git's diff and merge drivers for Zap sources and `zap.lock` (docs 12,
//! "Git"), on the merge engine of the session (`zap_session::merge`).
//!
//! Git calls a driver per file with temporary copies of its versions. What a rename in one file means for the others
//! is therefore read from the commits being merged ([`commits`]), when Git names them.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use zap_base::files::{LOCK, LOCK_PARTS};
use zap_base::world::MANIFEST;
use zap_build::packages::{PACKAGES_FILE, PackagePins};
use zap_lang::MAIN;

use zap_session::merge::{self, Files, Merged, Prefer};
use zap_solvers::solver::{PinFile, pins};
use zap_solvers::supply::Lock;

use crate::cli::Env;
use crate::cli::args::{DiffArgs, InitArgs, MergeArgs};
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::write_all;

/// What `.gitattributes` says of each kind of file a driver reads.
const ATTRIBUTES: [&str; 2] = [
    "*.zap diff=zap merge=zap",
    // A pattern for a directory says nothing of the files in it.
    "zap.lock/** diff=zap merge=zap",
];
/// What Git passes for a version that does not exist.
const NO_FILE: &str = "/dev/null";
/// The length of Git's conflict markers unless an attribute says otherwise.
const MARKER_SIZE: usize = 7;

// ---- zap init ------------------------------------------------------------------------------------------------------

/// Registers the drivers in `.gitattributes` of the project and in the configuration of its repository only.
pub fn init(args: &InitArgs, env: &Env, err: &mut dyn Write) -> Result<u8, CliError> {
    let dir = project::open(env, args.path.as_deref())?.dir;
    if !git(&dir, ["rev-parse", "--is-inside-work-tree"])?
        .status
        .success()
    {
        return Err(CliError::no_repository(dir.display().to_string()));
    }
    let program = std::env::current_exe().map_err(|e| CliError::at(Path::new("zap"), e))?;
    let program = quoted(&program.to_string_lossy());
    // Git reads `%` in a merge driver as the start of a placeholder.
    let merger = program.replace('%', "%%");
    let settings = [
        ("diff.zap.command", format!("{program} diff --git --")),
        ("merge.zap.name", "Zap sources, statement by statement".to_owned()),
        (
            "merge.zap.driver",
            format!("{merger} merge --git -- %O %A %B %L %P %S %X %Y"),
        ),
        ("merge.zap.recursive", "zap-base".to_owned()),
        (
            "merge.zap-base.name",
            "Zap sources, one base out of several".to_owned(),
        ),
        (
            "merge.zap-base.driver",
            format!("{merger} merge --git --base -- %O %A %B %L %P"),
        ),
    ];
    for (key, value) in &settings {
        let done = git(&dir, ["config", "--local", "--replace-all", key, value])?;
        if !done.status.success() {
            return Err(CliError::git(
                String::from_utf8_lossy(&done.stderr).trim().to_owned(),
            ));
        }
    }

    let file = dir.join(".gitattributes");
    let mut text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(CliError::at(&file, e)),
    };
    let missing: Vec<&str> = ATTRIBUTES
        .into_iter()
        .filter(|line| !text.lines().any(|l| l.trim() == *line))
        .collect();
    if !missing.is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        for line in missing {
            text.push_str(line);
            text.push('\n');
        }
        fs::write(&file, text).map_err(|e| CliError::at(&file, e))?;
    }
    write_all(
        err,
        &format!(
            "Git uses zap for diffs and merges of Zap files in this repository; commit {}, and run `zap init` in every other clone\n",
            file.display()
        ),
    )?;
    Ok(0)
}

/// `text` as one word of the shell Git runs drivers with.
fn quoted(text: &str) -> String {
    let text = if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.to_owned()
    };
    format!("'{}'", text.replace('\'', "'\\''"))
}

pub(super) fn git<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(
    dir: &Path,
    args: I,
) -> Result<Output, CliError> {
    Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .map_err(|e| CliError::at(Path::new("git"), e))
}

// ---- what both drivers read ----------------------------------------------------------------------------------------

/// The text of `file`; nothing for the one that does not exist.
fn text_of(env: &Env, file: &str) -> Result<Option<String>, CliError> {
    if file == NO_FILE {
        return Ok(None);
    }
    let file = env.cwd.join(file);
    fs::read_to_string(&file)
        .map(Some)
        .map_err(|e| CliError::at(&file, e))
}

/// Whether `path` is the pin file of the dependencies, wherever the project is in the repository.
fn is_packages(path: &str) -> bool {
    Path::new(path).ends_with(PACKAGES_FILE)
}

/// Whether `path` is the file with the locked parts.
fn is_lock(path: &str) -> bool {
    Path::new(path).ends_with(LOCK_PARTS)
}

/// The solver whose pins the file at `path` has.
fn solver_of(path: &str) -> Option<&str> {
    let at = path.rfind(&format!("{LOCK}/"))?;
    let below = at == 0 || path[..at].ends_with('/');
    let (solver, _) = pins::parse_path(path.get(at..)?)?;
    below.then_some(solver)
}

/// The directory of the project `path` is in.
fn project_dir(env: &Env, path: &str) -> Option<PathBuf> {
    let file = env.cwd.join(path);
    file.ancestors()
        .skip(1)
        .find(|dir| dir.join(MANIFEST).is_file())
        .map(Path::to_path_buf)
}

fn one(path: &str, text: Option<&str>) -> Files {
    text.map(|t| (path.to_owned(), Arc::from(t)))
        .into_iter()
        .collect()
}

// ---- zap diff ------------------------------------------------------------------------------------------------------

/// `zap diff OLD NEW`, or as Git's external diff (`--git`).
pub fn diff(args: &DiffArgs, env: &Env, out: &mut dyn Write) -> Result<u8, CliError> {
    let files: Vec<&str> = args.files.iter().map(String::as_str).collect();
    let (title, path, old, new, modes) = match (args.git, files.as_slice()) {
        (false, [old, new]) => (format!("{old} → {new}"), *new, *old, *new, None),
        (true, [path]) => {
            write_all(out, &format!("{path}\n  not merged yet\n"))?;
            return Ok(0);
        }
        (true, [path, old, _, old_mode, new, _, new_mode]) => (
            (*path).to_owned(),
            *path,
            *old,
            *new,
            Some((*old_mode, *new_mode)),
        ),
        (true, [path, old, _, old_mode, new, _, new_mode, renamed, ..]) => (
            format!("{path} → {renamed}"),
            *renamed,
            *old,
            *new,
            Some((*old_mode, *new_mode)),
        ),
        _ => return Err(CliError::arguments(files.len())),
    };
    let (before, after) = (text_of(env, old)?, text_of(env, new)?);
    let mut text = title;
    match (&before, &after) {
        (None, Some(_)) => text.push_str(" (new)"),
        (Some(_), None) => text.push_str(" (deleted)"),
        _ => {}
    }
    text.push('\n');
    if let Some((a, b)) = modes.filter(|(a, b)| a != b && before.is_some() && after.is_some()) {
        text.push_str(&format!("  ~ mode {a} becomes {b}\n"));
    }
    let same = before == after;
    let (before, after) = (before.unwrap_or_default(), after.unwrap_or_default());
    let lines = differences(path, &before, &after);
    if lines.is_empty() && !same {
        text.push_str("  ~ only spaces and line ends changed\n");
    }
    for line in lines {
        for line in line.lines() {
            text.push_str(&format!("  {line}\n"));
        }
    }
    write_all(out, &text)?;
    Ok(0)
}

fn differences(path: &str, before: &str, after: &str) -> Vec<String> {
    if is_packages(path) {
        let read = |text: &str| match text {
            "" => Some(PackagePins::default()),
            text => PackagePins::from_toml(text).ok(),
        };
        if let (Some(before), Some(after)) = (read(before), read(after)) {
            return crate::cli::deps::changes(&before, &after)
                .lines()
                .map(str::to_owned)
                .collect();
        }
    }
    if solver_of(path).is_some() {
        let read = |text: &str| match text {
            "" => Ok(None),
            text => PinFile::from_text(text).map(Some),
        };
        if let (Ok(before), Ok(after)) = (read(before), read(after)) {
            return pins::describe(before.as_ref(), after.as_ref());
        }
    }
    if is_lock(path) {
        let read = |text: &str| match text {
            "" => Some(Lock::new(1)),
            text => Lock::from_toml(text).ok(),
        };
        if let (Some(before), Some(after)) = (read(before), read(after)) {
            return zap_solvers::supply::merge::describe(&before, &after);
        }
    }

    let found = merge::difference(MAIN, &one(path, Some(before)), &one(path, Some(after)));
    let renames = found.renames.iter().map(|r| {
        let scope = r.scope.iter().map(|s| format!("{s}.")).collect::<String>();
        format!("~ {scope}{} renamed to {}", r.old, r.new)
    });
    renames.chain(found.changes.iter().map(merge::describe)).collect()
}

// ---- zap merge -----------------------------------------------------------------------------------------------------

/// `zap merge BASE OURS THEIRS`, or as Git's merge driver (`--git`), which has the result in the file of ours. Exit code
/// 1 when there are conflicts; they stand in the text between markers.
pub fn merge(args: &MergeArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let files: Vec<&str> = args.files.iter().map(String::as_str).collect();
    let ([base, ours, theirs], size, path, labels) = match (args.git, files.as_slice()) {
        (false, [base, ours, theirs]) => ([*base, *ours, *theirs], MARKER_SIZE, *ours, None),
        (true, [base, ours, theirs, size, path, labels @ ..]) => (
            [*base, *ours, *theirs],
            size.parse().unwrap_or(MARKER_SIZE),
            *path,
            <[&str; 3]>::try_from(labels).ok(),
        ),
        _ => return Err(CliError::arguments(files.len())),
    };
    let versions = [text_of(env, base)?, text_of(env, ours)?, text_of(env, theirs)?];
    let target = match (&args.out, args.git) {
        (Some(file), _) => Some(env.cwd.join(file)),
        (None, true) => Some(env.cwd.join(ours)),
        (None, false) => None,
    };
    let job = Job {
        env,
        path,
        versions: versions.each_ref().map(|t| t.as_deref().unwrap_or("")),
        size,
        labels,
        base_only: args.base,
    };
    let Done {
        text,
        conflicts,
        notes,
    } = job.run()?;
    match &target {
        Some(file) => fs::write(file, text).map_err(|e| CliError::at(file, e))?,
        None => write_all(out, &text)?,
    }
    if args.base {
        return Ok(0);
    }
    let mut told = String::new();
    for (what, list) in [
        ("in conflict", &conflicts),
        ("left open, to be chosen again", &notes),
    ] {
        if !list.is_empty() {
            told.push_str(&format!("zap merge: {path}: {what}:\n"));
            for line in list {
                told.push_str(&format!("  {line}\n"));
            }
        }
    }
    write_all(err, &told)?;
    Ok(u8::from(!conflicts.is_empty()))
}

struct Job<'a> {
    env: &'a Env,
    path: &'a str,
    /// Base, ours, theirs.
    versions: [&'a str; 3],
    size: usize,
    /// How Git calls the base, ours and theirs.
    labels: Option<[&'a str; 3]>,
    /// The result is a base for another merge.
    base_only: bool,
}

struct Done {
    text: String,
    conflicts: Vec<String>,
    /// What needs a command, not a decision.
    notes: Vec<String>,
}

impl Job<'_> {
    fn run(&self) -> Result<Done, CliError> {
        if is_packages(self.path)
            && let Some(done) = self.packages()
        {
            return Ok(done);
        }
        if let Some(solver) = solver_of(self.path)
            && let Some(done) = self.pins(solver)
        {
            return Ok(done);
        }
        if is_lock(self.path)
            && let Some(done) = self.lock()?
        {
            return Ok(done);
        }
        Ok(self.source())
    }

    /// `None` when a version is no pin file this build reads: then it is text.
    fn packages(&self) -> Option<Done> {
        let [base, ours, theirs] = self.versions;
        let read = |text: &str| PackagePins::from_toml(text).ok();
        let base = match base.trim() {
            "" => None,
            _ => Some(read(base)?),
        };
        let (merged, open) = PackagePins::merge(base.as_ref(), &read(ours)?, &read(theirs)?);
        let notes = open
            .into_iter()
            .map(|key| format!("packages.{key} (run `zap deps update`)"));
        Some(Done {
            text: merged.to_toml(),
            conflicts: Vec::new(),
            notes: notes.collect(),
        })
    }

    /// What both sides solved differently goes back to the base and is solved again by the next build that may.
    fn pins(&self, solver: &str) -> Option<Done> {
        let [base, ours, theirs] = self.versions;
        let base = Some(base).filter(|b| !b.trim().is_empty());
        let merged = pins::merge_text(base, ours, theirs).ok()?;
        let notes = merged.unsettled.into_iter();
        Some(Done {
            text: merged.file.to_text(),
            conflicts: Vec::new(),
            notes: notes
                .map(|item| format!("{item} (run `zap solve {solver}`)"))
                .collect(),
        })
    }

    /// `None` when a version is no lock this build reads whole: then it is text.
    fn lock(&self) -> Result<Option<Done>, CliError> {
        let [base, ours, theirs] = self.versions;
        let base = Some(base).filter(|b| !b.trim().is_empty());
        let Ok(merged) = zap_solvers::supply::merge::merge_text(base, ours, theirs) else {
            return Ok(None);
        };
        let text = merged
            .lock
            .to_toml()
            .map_err(|e| CliError::supply(self.path.to_owned(), e))?;
        Ok(Some(Done {
            text,
            conflicts: Vec::new(),
            notes: merged
                .unsettled
                .into_iter()
                .map(|key| format!("{key} (run `zap lock`)"))
                .collect(),
        }))
    }

    fn source(&self) -> Done {
        let project = project_dir(self.env, self.path);

        let files = self
            .labels
            .and_then(|labels| commits(self.env, project.as_deref()?, self.path, labels, self.versions))
            .unwrap_or_else(|| self.versions.map(|t| one(self.path, Some(t))));
        let run = |prefer| -> Merged { merge::merge_file(MAIN, self.path, files.each_ref(), prefer) };
        let text = |merged: &Merged| {
            merged
                .files
                .get(self.path)
                .map(|t| t.to_string())
                .unwrap_or_default()
        };
        if self.base_only {
            return Done {
                text: text(&run(Prefer::Base)),
                conflicts: Vec::new(),
                notes: Vec::new(),
            };
        }
        let merged = run(Prefer::Ours);
        let ours = text(&merged);
        // A name in conflict is told for every file; this one may not have it.
        let theirs = if merged.conflicts.is_empty() {
            ours.clone()
        } else {
            text(&run(Prefer::Theirs))
        };
        if ours == theirs {
            return Done {
                text: ours,
                conflicts: Vec::new(),
                notes: Vec::new(),
            };
        }
        // An older Git leaves the placeholders it does not know.
        let label = |at: usize, or: &'static str| {
            self.labels
                .and_then(|l| l.get(at).copied())
                .filter(|l| !l.is_empty() && !l.starts_with('%'))
                .unwrap_or(or)
                .to_owned()
        };
        Done {
            text: merge::marked(
                [&ours, &theirs],
                [&label(1, "ours"), &label(2, "theirs")],
                self.size,
            ),
            conflicts: merged.conflicts.iter().map(|c| c.describe()).collect(),
            notes: Vec::new(),
        }
    }
}

/// The files of the project that tell of renames, in the three commits being merged, together with the versions of the
/// file itself. `None` when the labels name no commits or others than the versions come from (a stash, several bases):
/// the file is then merged by itself.
fn commits(
    env: &Env,
    project: &Path,
    path: &str,
    labels: [&str; 3],
    versions: [&str; 3],
) -> Option<[Files; 3]> {
    let revisions = labels.map(|label| commit(env, label));
    let [Some(base), Some(ours), Some(theirs)] = revisions else {
        return None;
    };
    let within = project.strip_prefix(&env.cwd).ok()?.to_str()?.replace('\\', "/");
    let mut paths = BTreeSet::from([path.to_owned()]);
    for side in [&ours, &theirs] {
        let mut command = vec![
            "diff-tree",
            "-r",
            "-z",
            "--name-only",
            "--no-renames",
            &base,
            side,
            "--",
        ];
        if !within.is_empty() {
            command.push(&within);
        }
        let names = git(&env.cwd, command).ok().filter(|o| o.status.success())?;
        let names = String::from_utf8(names.stdout).ok()?;
        paths.extend(
            names
                .split('\0')
                .filter(|p| p.ends_with(".zap") && !p.ends_with(".pcb.zap") && !p.ends_with(".sch.zap"))
                .map(str::to_owned),
        );
    }
    // The names stand in a request of one line each.
    paths.retain(|p| !p.contains('\n'));
    let mut out = [Files::new(), Files::new(), Files::new()];
    let requests: Vec<(usize, &String)> = (0..3).flat_map(|i| paths.iter().map(move |p| (i, p))).collect();
    let names: Vec<String> = requests
        .iter()
        .map(|(i, p)| format!("{}:{p}", [&base, &ours, &theirs][*i]))
        .collect();
    for ((i, p), text) in requests.into_iter().zip(blobs(&env.cwd, &names)?) {
        if let Some(text) = text {
            out[i].insert(p.clone(), Arc::from(text));
        }
    }
    let same = |(files, text): (&Files, &str)| files.get(path).map_or("", |t| &**t) == text;
    out.iter().zip(versions).all(same).then_some(out)
}

/// The commit a label begins with: `HEAD`, `topic`, `1a2b3c4 (the subject)`, `parent of 1a2b3c4 (the subject)`.
fn commit(env: &Env, label: &str) -> Option<String> {
    let (label, parent) = match label.strip_prefix("parent of ") {
        Some(label) => (label, "^"),
        None => (label, ""),
    };
    let name = label.split(' ').next()?;
    let found = git(
        &env.cwd,
        [
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("{name}{parent}^{{commit}}"),
        ],
    )
    .ok()?;
    let id = String::from_utf8(found.stdout).ok()?.trim().to_owned();
    (found.status.success() && !id.is_empty()).then_some(id)
}

/// The texts of `names` (`commit:path`) in order; `None` inside for one that does not exist or is no text.
fn blobs(dir: &Path, names: &[String]) -> Option<Vec<Option<String>>> {
    let mut child = Command::new("git")
        .current_dir(dir)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut input = child.stdin.take()?;
    let request = names.iter().map(|n| format!("{n}\n")).collect::<String>();
    // Git answers while it reads: written from here, a long list would wait for its own answers.
    let writer = std::thread::spawn(move || input.write_all(request.as_bytes()));
    let output = child.wait_with_output().ok()?;
    writer.join().ok()?.ok()?;
    let mut rest = output.stdout.as_slice();
    let mut out = Vec::with_capacity(names.len());
    for _ in names {
        let end = rest.iter().position(|b| *b == b'\n')?;
        let header = std::str::from_utf8(rest.get(..end)?).ok()?;
        rest = rest.get(end + 1..)?;
        if header.ends_with(" missing") {
            out.push(None);
            continue;
        }
        let size: usize = header.rsplit(' ').next()?.parse().ok()?;
        out.push(String::from_utf8(rest.get(..size)?.to_vec()).ok());
        rest = rest.get(size + 1..)?;
    }
    Some(out)
}
