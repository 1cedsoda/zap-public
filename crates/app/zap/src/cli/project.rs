//! The project of a command on the file system: [`zap_build::project`] over the disk, and its world.

use std::path::Path;

use zap_base::diag::FileId;
use zap_base::world::Inputs;
use zap_base::world::{MemoryWorld, Root, VPath, World, WorldErrorKind};
use zap_build::project::{Linked, Project};
use zap_fs::{FsWorld, OsDisk};
use zap_lang::project::{ProjectWorld, discover};

use crate::cli::Env;
use crate::cli::error::CliError;

/// The project of `path`, relative to the working directory; of the working directory for `None`.
pub fn open(env: &Env, path: Option<&Path>) -> Result<Project, CliError> {
    Project::discover(&OsDisk, &env.resolve(path)).map_err(|e| CliError::project(e))
}

/// The directory `ZAP_STD` names.
pub fn zap_std(env: &Env) -> Option<std::path::PathBuf> {
    env.zap_std.as_ref().map(|dir| env.cwd.join(dir))
}

/// The date the build of `project` is of, for its world.
fn inputs(project: &Project, env: &Env) -> Result<Inputs, CliError> {
    let date = crate::date::of_build(&project.dir, env.source_date.as_deref());
    Ok(zap_build::date::inputs(date.map_err(|e| CliError::date(e))?))
}
/// The files of `project` and of the projects it depends on, with the std files mounted at `std/`.
pub fn world(project: &Project, linked: &Linked, env: &Env) -> Result<ProjectWorld<FsWorld>, CliError> {
    let fs = FsWorld::builder(&project.dir)
        .dependencies(linked.dirs.clone())
        .inputs(inputs(project, env)?)
        .verified(linked.packages.clone())
        .build()
        .map_err(|e| CliError::world(e))?;
    let std = project
        .std_files(&OsDisk, zap_std(env).as_deref())
        .map_err(|e| CliError::project(e))?;
    Ok(ProjectWorld::new(fs, std))
}

/// The same, read once, with `sources` in place of the sources on disk.
pub fn memory(
    project: &Project,
    linked: &Linked,
    env: &Env,
    sources: Option<Vec<(String, String)>>,
) -> Result<ProjectWorld<MemoryWorld>, CliError> {
    let failed = |e| CliError::project(e);
    let mut files = zap_build::project::files(&OsDisk, &project.dir).map_err(failed)?;
    if let Some(sources) = sources {
        files.retain(|(path, _)| !discover::is_project_file(path));
        files.extend(sources.into_iter().map(|(path, text)| (path, text.into_bytes())));
    }
    let mut world = MemoryWorld::from_files(files).map_err(|e| CliError::world(e))?;
    world.set_inputs(inputs(project, env)?);
    for (path, data) in zap_build::project::dependency_files(&OsDisk, linked).map_err(failed)? {
        world
            .set_file(path.root, path.path, data)
            .map_err(|e| CliError::world(e))?;
    }
    let std = project
        .std_files(&OsDisk, zap_std(env).as_deref())
        .map_err(failed)?;
    Ok(ProjectWorld::new(world, std))
}
/// The id of the root file of `project` in `world`.
pub fn main_id(project: &Project, world: &dyn World) -> Result<FileId, CliError> {
    let path = VPath::new(&project.main).map_err(|_| CliError::path(project.main.clone()))?;
    world.resolve(&Root::Project, &path).map_err(|e| match e.kind() {
        WorldErrorKind::NotFound { path } => CliError::no_main(path.clone()),
        _ => CliError::world(e),
    })
}
