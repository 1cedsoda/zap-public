use laravel::auth::Auth;
use laravel::http::Download;
use laravel::prelude::*;
use zs_model::Id;

use crate::models::User;
use crate::services::export;
use crate::services::part_world::{ask, audience};

#[laravel::query]
pub struct DownloadOptions {
    #[default]
    format: String,
}

pub async fn show(
    auth: Auth<User>,
    Params(id): Params<String>,
    Query(options): Query<DownloadOptions>,
) -> laravel::Result<Download> {
    if options.format == "web" || zs_target::target(&options.format).is_none() {
        return Err(laravel::abort(404));
    }
    let id = Id(id);
    let audience = audience(auth.user().await?.as_ref());
    let format = options.format.clone();
    let (mpn, archive) = ask(move |engine| {
        let part = engine.part(&id)?;
        Some((part.mpn, export::part(engine, &part.id, &format, &audience)))
    })
    .await?
    .or_abort(404)?;

    let name = format!("{}-{}.zip", zs_target::safe_name(&mpn), options.format);
    Ok(Download::new(name, archive.map_err(laravel::Error::msg)?))
}
