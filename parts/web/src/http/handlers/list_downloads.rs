use std::collections::BTreeSet;

use laravel::auth::Auth;
use laravel::http::Download;
use laravel::prelude::*;
use zs_bom::Match;
use zs_model::Id;

use crate::models::{PartsList, User};
use crate::services::export;
use crate::services::part_world::{ask, audience};
use crate::views::lists::picked;

#[laravel::query]
pub struct DownloadOptions {
    #[default]
    format: String,
}

/// The parts that are matched without doubt, as one library.
pub async fn show(
    auth: Auth<User>,
    Params(token): Params<String>,
    Query(options): Query<DownloadOptions>,
) -> laravel::Result<Download> {
    if options.format == "web" || zs_target::target(&options.format).is_none() {
        return Err(laravel::abort(404));
    }
    let list = PartsList::query()
        .filter(PartsList::token.eq(token))
        .first_or_fail()
        .await?;

    let audience = audience(auth.user().await?.as_ref());
    let (source, picks, format) = (list.source.clone(), picked(&list.picks), options.format.clone());
    let archive = ask(move |engine| {
        let (lines, _) = engine.match_list(&source, &picks);
        let parts: BTreeSet<Id> = lines
            .into_iter()
            .filter(|(line, _)| !line.dnp)
            .filter_map(|(_, found)| match found {
                Match::Exact { part } => Some(Id(part.part)),
                _ => None,
            })
            .collect();
        export::library(engine, &parts.into_iter().collect::<Vec<_>>(), &format, &audience)
    })
    .await?;

    let name = format!("{}-{}.zip", zs_target::safe_name(&list.name), options.format);
    Ok(Download::new(name, archive.map_err(laravel::Error::msg)?))
}
