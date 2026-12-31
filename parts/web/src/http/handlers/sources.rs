use laravel::inertia::{self, Page, props};
use laravel::prelude::*;

use crate::services::part_world::PartWorld;

pub async fn index(world: Inject<PartWorld>) -> laravel::Result<Page> {
    let (sources, stats) = world.with(|engine| (engine.sources(), engine.stats()))?;

    Ok(inertia::render("Sources/Index", props! { sources, stats }))
}
