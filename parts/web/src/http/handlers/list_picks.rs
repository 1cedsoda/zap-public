use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::invalid;
use zs_model::Id;

use crate::models::PartsList;
use crate::services::part_world::PartWorld;

#[laravel::input]
#[validate(anyone)]
pub struct StorePick {
    #[validate(required)]
    row: u64,
    /// The chosen part; none to undo the choice.
    part: Option<String>,
}

pub async fn store(
    world: Inject<PartWorld>,
    Params(token): Params<String>,
    Valid(form): Valid<StorePick>,
) -> laravel::Result<Redirect> {
    let mut list = PartsList::query()
        .filter(PartsList::token.eq(token))
        .first_or_fail()
        .await?;
    let mut picks = list.picks.0.clone();

    match form.part {
        Some(part) => {
            let known = world.with(|engine| engine.part_hit(&Id(part.clone())).is_some())?;
            if !known {
                invalid!(part => "This part is not known.");
            }
            picks.insert(form.row.to_string(), part);
        }
        None => {
            picks.remove(&form.row.to_string());
        }
    }
    update!(list { picks: picks }).await?;

    Ok(Redirect::back())
}
