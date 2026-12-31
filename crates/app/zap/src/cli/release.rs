//! `zap release`: the files of a context that is ready, made from a commit, with a manifest of what they were made of and a
//! tag (spec section 10.9). Who `[approvers]` of `zap.toml` names puts a signature under the manifest before the tag is
//! made. Everything stays on this machine: the last line says what to push.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zap_base::diag::Diagnostic;
use zap_base::world::{Commit, CommitDisk, Date, Disk as _, VPath, Vcs as _, VcsError};
use zap_build::packages::PackageCache;
use zap_build::release::manifest::{
    Difference, Inputs, Kind, Manifest, Sums, checksum, differences, made_of,
};
use zap_build::release::{Release, Surroundings};
use zap_build::{Build, BuildOptions, project::Project};
use zap_fs::{GitRepository, OsDisk, package_cache_dir};
use zap_io::gerber::Assembler;
use zap_session::rights::{Act, Actor, admit};

use crate::cad::{Importer, Settings};
use crate::cli::Env;
use crate::cli::args::ReleaseArgs;
use crate::cli::error::CliError;
use crate::cli::git::git;
use crate::cli::report::write_all;
use crate::cli::{edit, project, ready};
use crate::fab::{FabFolder, counted};
use crate::releases::{GitReleases, is_name};

mod sign;

use sign::Approval;

/// Asks the person at the terminal a question; `None` where nobody is there.
pub type Ask<'a> = &'a mut dyn FnMut(&str) -> Option<String>;

/// The outputs of a release in the project.
const OUT: &str = "out/release";

fn refused(code: &str, why: impl Into<String>) -> CliError {
    CliError::agent(code.to_owned(), why.into())
}

fn vcs(error: VcsError) -> CliError {
    CliError::git(error.to_string())
}

/// What a finding of the build says, as the reason nothing was made.
fn found(problem: &Diagnostic) -> CliError {
    refused(problem.code.as_str(), problem.message.clone())
}

/// A person at the terminal, or nobody.
pub fn terminal(question: &str) -> Option<String> {
    use std::io::{IsTerminal as _, stderr, stdin};
    if !stdin().is_terminal() {
        return None;
    }
    write!(stderr(), "{question}").ok()?;
    let mut line = String::new();
    stdin().read_line(&mut line).ok()?;
    Some(line.trim().to_owned())
}

/// A release at work: the project, its repository and the tag.
struct Work<'a> {
    dir: PathBuf,
    /// The directory of the project in the repository.
    within: VPath,
    repository: GitRepository,
    tag: &'a str,
}

/// What a commit has of a release.
struct Stated {
    commit: Commit,
    project: Project,
    manifest: Manifest,
    /// The checksum of the manifest's file: what is signed.
    sum: String,
    /// What the commit has now, which should be what the manifest says.
    inputs: Inputs,
}

pub fn release(
    args: &ReleaseArgs,
    env: &Env,
    ask: Ask<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let project = project::open(env, args.project.as_deref())?;
    if args.approve.is_some()
        && let Some(agent) = crate::server::trees::agent_of(&project.dir)
    {
        admit(&Actor::agent(agent), Act::Approve).map_err(|d| found(&d))?;
    }
    edit::not_in_a_tree(&project.dir)?;
    if !is_name(&args.name) || args.name.starts_with(['-', '/', '.']) {
        return Err(refused(
            "release.name",
            format!("`{}` is no name for a tag", args.name),
        ));
    }
    if env.zap_std.is_some() {
        return Err(refused(
            "release.std",
            "`ZAP_STD` names a library of this machine that nobody else has: unset it",
        ));
    }
    let dir = project
        .dir
        .canonicalize()
        .map_err(|e| CliError::at(&project.dir, e))?;
    let no_repository = || CliError::no_repository(dir.display().to_string());
    let repository = GitRepository::open(&dir).ok_or_else(no_repository)?;
    let work = Work {
        within: repository.relative(&dir).ok_or_else(no_repository)?,
        repository,
        tag: &args.name,
        dir: dir.clone(),
    };
    match &args.approve {
        _ if args.verify => work.verify(out),
        Some(role) => work.approve(role, args.key.as_deref(), ask, out),
        None => work.make(args.context.as_deref(), out, err),
    }
}

impl Work<'_> {
    fn git(&self, args: &[&str]) -> Result<String, CliError> {
        let done = git(&self.dir, args)?;
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
        match done.status.success() {
            true => Ok(text(&done.stdout)),
            false => Err(CliError::git(text(&done.stderr))),
        }
    }

    fn tagged(&self) -> Option<Commit> {
        self.repository.commit(&format!("refs/tags/{}", self.tag)).ok()
    }

    /// Refuses where the files are not those of the last commit: a release is built from what everybody can get.
    fn clean(&self) -> Result<Commit, CliError> {
        if self.tagged().is_some() {
            let why = format!(
                "there is a tag `{}` already: a release is never made anew",
                self.tag
            );
            return Err(refused("release.exists", why));
        }
        let output = format!(
            "{}/",
            self.within
                .join("out")
                .map_or("out".to_owned(), |p| p.to_string())
        );
        let status = self.repository.status(&self.within).map_err(vcs)?;
        let mut changed = status
            .iter()
            .map(|f| f.path.to_string())
            .filter(|p| !p.starts_with(&output));
        if let Some(first) = changed.next() {
            let more = changed.count();
            let and = if more > 0 {
                format!(" and {}", counted(more, "other file"))
            } else {
                String::new()
            };
            let why =
                format!("the last commit does not have `{first}`{and} as it is: commit or undo that first");
            return Err(refused("release.uncommitted", why));
        }
        // The commits made here have nothing else in them.
        if !git(&self.dir, ["diff", "--cached", "--quiet"])?.status.success() {
            let why = "other files of the repository are staged for a commit: commit or unstage them first";
            return Err(refused("release.uncommitted", why));
        }
        self.repository.commit("HEAD").map_err(vcs)
    }

    /// The release as `commit` states it; `None` without a manifest.
    fn stated(&self, commit: Commit) -> Result<Option<Stated>, CliError> {
        let disk = CommitDisk::new(&self.repository, commit.id.clone());
        let Ok(bytes) = disk.read(&self.dir.join(Manifest::path(self.tag))) else {
            return Ok(None);
        };
        let wrong = |why: String| {
            let path = Manifest::path(self.tag);
            refused("release.manifest", format!("`{path}` cannot be read: {why}"))
        };
        let text = std::str::from_utf8(&bytes).map_err(|e| wrong(e.to_string()))?;
        let manifest = Manifest::parse(text).map_err(wrong)?;
        let cache = package_cache_dir();
        let cache = cache.as_deref().map(|dir| PackageCache { disk: &OsDisk, dir });
        let (project, inputs) = made_of(&disk, &self.dir, cache).map_err(|e| CliError::project(e))?;
        Ok(Some(Stated {
            commit,
            project,
            manifest,
            sum: checksum(&bytes),
            inputs,
        }))
    }

    /// The project as `commit` has it, on `date`, built in `context`. Only what is pinned: nothing is solved, so nothing
    /// depends on the machine.
    fn build(&self, commit: &Commit, date: Date, context: Option<&str>) -> Result<Build, CliError> {
        let cache = package_cache_dir();
        let around = Surroundings {
            disk: &OsDisk,
            cache: cache.as_deref().map(|dir| PackageCache { disk: &OsDisk, dir }),
            zap_std: None,
        };
        let on = Commit {
            date,
            ..commit.clone()
        };
        let release =
            Release::read(&self.repository, &on, &self.dir, around).map_err(|e| CliError::project(e))?;
        let mut options = BuildOptions {
            context: context.map(str::to_owned),
            models: Some(Arc::new(Importer::new(
                &Settings::from_process().in_project(&self.dir),
            ))),
            releases: Some(GitReleases::new(&self.dir, None)),
            code: crate::code::for_build([]),
            ..BuildOptions::default()
        };
        options.solve.read = true;
        let build = release.build(options);
        build.ok_or_else(|| refused("release.main", "the commit has no main file"))
    }

    /// Writes everything the makers get to `to`, which has nothing else afterwards. Returns the checksums.
    fn write(&self, build: &Build, date: Date, to: &Path) -> Result<Sums, CliError> {
        let stages = build.assembly_stages();
        let by = [Assembler::Jlcpcb, Assembler::Pcbway];
        let by = by.into_iter().find(|by| stages.iter().any(|s| s.form() == *by));
        let folder = FabFolder::of(build, by, Some(date), &[]).map_err(|d| found(&d))?;
        if let Some(wrong) = folder.diagnostics().iter().find(|d| d.is_error()) {
            return Err(found(wrong));
        }
        // The project may come from anybody: a link in it must not lead the files elsewhere.
        if let Some(link) = to
            .ancestors()
            .take_while(|p| *p != self.dir)
            .find(|p| p.is_symlink())
        {
            return Err(refused("release.link", format!("`{}` is a link", link.display())));
        }
        if to.exists() {
            fs::remove_dir_all(to).map_err(|e| CliError::at(to, e))?;
        }
        folder.write(build, &to.join("fab"))?;
        let netlist = to.join(format!("{}.netlist", build.name()));
        fs::write(&netlist, build.elaborated().netlist_text.as_bytes())
            .map_err(|e| CliError::at(&netlist, e))?;
        let mut sums = Sums::new();
        let mut pending = vec![(to.to_path_buf(), String::new())];
        while let Some((dir, prefix)) = pending.pop() {
            for entry in fs::read_dir(&dir).map_err(|e| CliError::at(&dir, e))? {
                let path = entry.map_err(|e| CliError::at(&dir, e))?.path();
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if path.is_dir() {
                    pending.push((path, format!("{prefix}{name}/")));
                } else {
                    let bytes = fs::read(&path).map_err(|e| CliError::at(&path, e))?;
                    sums.insert(format!("{prefix}{name}"), checksum(&bytes));
                }
            }
        }
        Ok(sums)
    }

    fn make(&self, context: Option<&str>, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
        let head = self.clean()?;
        if let Some(stated) = self.stated(head.clone())? {
            if context.is_some_and(|c| c != stated.manifest.context) {
                let of = &stated.manifest.context;
                let why = format!("the manifest of `{}` is of the context `{of}`", self.tag);
                return Err(refused("release.context", why));
            }
            return self.finish(&stated, out);
        }
        let build = self.build(&head, head.date, context)?;
        let report = ready::of_build(&build)?;
        if !report.ready {
            write_all(err, &ready::text(&report))?;
            return Ok(1);
        }
        let Some(name) = build.context_name() else {
            let why = "a release is of a context: name it with `--context`, or state one";
            return Err(refused("release.context", why));
        };
        if let Some(blocker) = build.blockers().first() {
            return Err(found(blocker));
        }
        let to = self.dir.join(OUT).join(self.tag);
        let disk = CommitDisk::new(&self.repository, head.id.clone());
        let cache = package_cache_dir();
        let cache = cache.as_deref().map(|dir| PackageCache { disk: &OsDisk, dir });
        let (_, inputs) = made_of(&disk, &self.dir, cache).map_err(|e| CliError::project(e))?;
        let mut manifest = Manifest::new(self.tag, &name, (head.date, head.id.as_str()), inputs);
        manifest.outputs = self.write(&build, head.date, &to)?;
        let path = Manifest::path(self.tag);
        let text = manifest.text().map_err(|why| refused("release.manifest", why))?;
        crate::cli::commands::write_file(&self.dir.join(&path), &text)?;
        self.git(&["add", "--force", "--", &path])?;
        self.git(&[
            "commit",
            "--quiet",
            "-m",
            &format!("Release {}", self.tag),
            "--",
            &path,
        ])?;
        let made = counted(manifest.outputs.len(), "file");
        write_all(
            out,
            &format!(
                "made {made} of `{name}` in {OUT}/{}\ncommitted {path}\n",
                self.tag
            ),
        )?;
        let head = self.repository.commit("HEAD").map_err(vcs)?;
        match self.stated(head)? {
            Some(stated) => self.finish(&stated, out),
            None => Err(refused("release.manifest", format!("the commit has no `{path}`"))),
        }
    }

    /// Refuses where the project is no longer what the manifest was made of.
    fn unchanged(&self, stated: &Stated) -> Result<(), CliError> {
        let changed = stated.manifest.inputs.differences(&stated.inputs);
        if changed.is_empty() {
            return Ok(());
        }
        let why = format!(
            "the release was made of something else:\n{}delete `{}`, commit that and run `zap release {}` again",
            told(&changed),
            Manifest::path(self.tag),
            self.tag
        );
        Err(refused("release.changed", why))
    }

    /// The approvals in the commits since the manifest came in, or in the tag; those that hold for the manifest.
    fn approvals(&self, stated: &Stated, in_tag: bool) -> Result<Vec<Approval>, CliError> {
        let text = if in_tag {
            self.git(&[
                "for-each-ref",
                "--format=%(contents)",
                &format!("refs/tags/{}", self.tag),
            ])?
        } else {
            let path = Manifest::path(self.tag);
            let since = self.git(&["log", "-1", "--format=%H", "--", &path])?;
            self.git(&["log", "--reverse", "--format=%B", &format!("{since}..HEAD")])?
        };
        let approvers = &stated.project.manifest.approvers;
        let mut out: Vec<Approval> = Vec::new();
        for approval in text.lines().filter_map(Approval::read) {
            let Some(keys) = approvers.get(&approval.role) else {
                continue;
            };
            let is_known = out.iter().any(|a| a.role == approval.role);
            if !is_known && approval.holds(self.tag, &stated.sum, keys)? {
                out.push(approval);
            }
        }
        Ok(out)
    }

    fn missing<'s>(stated: &'s Stated, given: &[Approval]) -> Vec<&'s str> {
        let roles = stated.project.manifest.approvers.keys();
        roles
            .filter(|role| !given.iter().any(|a| a.role == **role))
            .map(String::as_str)
            .collect()
    }

    /// Makes the tag, or says who has yet to approve.
    fn finish(&self, stated: &Stated, out: &mut dyn Write) -> Result<u8, CliError> {
        self.unchanged(stated)?;
        let given = self.approvals(stated, false)?;
        let missing = Self::missing(stated, &given);
        if !missing.is_empty() {
            let mut text = format!(
                "no tag yet: `{}` waits for {}\n",
                self.tag,
                counted(missing.len(), "approval")
            );
            for role in missing {
                text.push_str(&format!("  zap release {} --approve {role}\n", self.tag));
            }
            write_all(out, &text)?;
            return Ok(0);
        }
        let mut message = format!(
            "Release {}\n\nContext {}, made on {} from {}.\n\nRelease-manifest: {}",
            self.tag, stated.manifest.context, stated.manifest.date, stated.manifest.commit, stated.sum
        );
        for approval in &given {
            message.push_str(&format!("\n{}", approval.trailer()));
        }
        self.git(&[
            "tag",
            "--annotate",
            "-m",
            &message,
            "--",
            self.tag,
            stated.commit.id.as_str(),
        ])?;
        let branch = self
            .repository
            .head()
            .map_err(vcs)?
            .branch
            .unwrap_or_else(|| "HEAD".to_owned());
        write_all(
            out,
            &format!(
                "tagged {} at {}\nnothing has left this machine; to publish it: git push origin {branch} {}\n",
                self.tag,
                stated.commit.id.short(),
                self.tag
            ),
        )?;
        Ok(0)
    }

    fn approve(
        &self,
        role: &str,
        key: Option<&Path>,
        ask: Ask<'_>,
        out: &mut dyn Write,
    ) -> Result<u8, CliError> {
        let head = self.clean()?;
        let Some(stated) = self.stated(head)? else {
            let why = format!(
                "there is nothing to approve: run `zap release {}` first",
                self.tag
            );
            return Err(refused("release.manifest", why));
        };
        self.unchanged(&stated)?;
        let approvers = &stated.project.manifest.approvers;
        let Some(keys) = approvers.get(role) else {
            let known: Vec<&str> = approvers.keys().map(String::as_str).collect();
            let why = format!(
                "`[approvers]` in `zap.toml` has no role `{role}`; it has: {}",
                known.join(", ")
            );
            return Err(refused("release.role", why));
        };
        if self.approvals(&stated, false)?.iter().any(|a| a.role == role) {
            write_all(out, &format!("`{role}` has approved `{}` already\n", self.tag))?;
            return self.finish(&stated, out);
        }
        let manifest = &stated.manifest;
        write_all(
            out,
            &format!(
                "{} of `{}`, {} from {}, manifest {}\n",
                self.tag,
                manifest.context,
                counted(manifest.outputs.len(), "file"),
                manifest.commit.get(..8).unwrap_or(&manifest.commit),
                stated.sum
            ),
        )?;
        let question = format!("Type {} to approve it as {role}: ", self.tag);
        match ask(&question) {
            // Not a session, so nobody has told it who acts; at a terminal it is taken for a person.
            None => {
                let nobody = Actor::agent("nobody at a terminal");
                admit(&nobody, Act::Approve).map_err(|d| found(&d))?;
            }
            Some(answer) if answer == self.tag => {}
            Some(_) => return Err(refused("release.declined", "not approved: nothing was signed")),
        }
        let key = match key {
            Some(key) => key.to_path_buf(),
            None => match self.git(&["config", "--path", "user.signingkey"]) {
                Ok(key) if !key.is_empty() => PathBuf::from(key),
                _ => {
                    let why = "name your SSH key with `--key FILE`, or set `user.signingkey` in Git";
                    return Err(refused("release.key", why));
                }
            },
        };
        let who = self.git(&["var", "GIT_COMMITTER_IDENT"])?;
        let by = who.rsplit_once('>').map_or(who.as_str(), |(name, _)| name);
        let today = crate::date::today().map(|d| d.to_string()).unwrap_or_default();
        let approval = Approval::sign(role, &format!("{by}>"), &today, (self.tag, &stated.sum), &key)?;
        if !approval.holds(self.tag, &stated.sum, keys)? {
            let why = format!(
                "`{}` is no key of `{role}` in `[approvers]` of `zap.toml`",
                key.display()
            );
            return Err(refused("release.key", why));
        }
        let message = format!("Approve {} as {role}\n\n{}", self.tag, approval.trailer());
        self.git(&["commit", "--quiet", "--allow-empty", "-m", &message])?;
        write_all(out, &format!("approved as {role}\n"))?;
        let head = self.repository.commit("HEAD").map_err(vcs)?;
        self.finish(
            &Stated {
                commit: head,
                ..stated
            },
            out,
        )
    }

    /// Builds the release again from its tag, or from the last commit before there is one, and compares every checksum.
    fn verify(&self, out: &mut dyn Write) -> Result<u8, CliError> {
        let tagged = self.tagged();
        let is_tagged = tagged.is_some();
        let commit = match tagged {
            Some(commit) => commit,
            None => self.repository.commit("HEAD").map_err(vcs)?,
        };
        let Some(stated) = self.stated(commit)? else {
            let why = format!("there is no release `{}` here", self.tag);
            return Err(refused("release.manifest", why));
        };
        let manifest = &stated.manifest;
        let Some(date) = manifest.day() else {
            return Err(refused(
                "release.manifest",
                format!("`{}` is no date", manifest.date),
            ));
        };
        let build = self.build(&stated.commit, date, Some(&manifest.context))?;
        let to = self.dir.join(OUT).join(format!("{}.check", self.tag));
        let outputs = self.write(&build, date, &to)?;
        let mut wrong = manifest.inputs.differences(&stated.inputs);
        wrong.extend(differences("outputs", &manifest.outputs, &outputs));
        let mut text = String::new();
        if wrong.is_empty() {
            fs::remove_dir_all(&to).map_err(|e| CliError::at(&to, e))?;
            text.push_str(&format!(
                "{} is reproduced: {} with the checksums of its manifest\n",
                self.tag,
                counted(outputs.len(), "file")
            ));
        } else {
            text.push_str(&format!(
                "{} is not reproduced; what came out is in {OUT}/{}.check\n",
                self.tag, self.tag
            ));
            text.push_str(&told(&wrong));
        }
        let given = self.approvals(&stated, is_tagged)?;
        for a in &given {
            text.push_str(&format!("approved as {} by {} on {}\n", a.role, a.by, a.on));
        }
        let missing = Self::missing(&stated, &given);
        for role in &missing {
            text.push_str(&format!("not approved as {role}\n"));
        }
        if !is_tagged {
            text.push_str("there is no tag yet: this was the last commit\n");
        }
        write_all(out, &text)?;
        Ok(u8::from(!wrong.is_empty() || !missing.is_empty()))
    }
}

/// One line for each difference.
fn told(all: &[Difference]) -> String {
    let line = |d: &Difference| {
        let what = match d.kind {
            Kind::Changed => "another",
            Kind::Gone => "gone",
            Kind::New => "new",
        };
        format!("  {} {}: {what}\n", d.of, d.name)
    };
    all.iter().map(line).collect()
}
