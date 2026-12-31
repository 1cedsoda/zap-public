use laravel::inertia;
use laravel::prelude::*;

use crate::services::part_world::PartWorld;

const BATCH: usize = 5;

/// Runs a few queued jobs in the web process, for a demo without a separate `zs work` worker.
pub async fn store(world: Inject<PartWorld>) -> laravel::Result<Redirect> {
    let jobs = world.with(|engine| engine.work(BATCH))?;

    inertia::flash("toast", format!("Ran {} job(s)", jobs.len()))?;

    Ok(Redirect::back())
}
