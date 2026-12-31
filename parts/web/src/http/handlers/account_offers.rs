use laravel::prelude::*;
use laravel::task;
use zs_model::Id;

use crate::models::{DistributorAccount, User};
use crate::services::part_world::{ask, audience};
use crate::views::offers::AccountOffers;

/// Live offers under the user's own distributor accounts. JSON and not a page prop: Inertia keeps props in
/// the browser's history, and these terms forbid keeping the data anywhere.
pub async fn show(Authenticated(user): Authenticated<User>, Params(part): Params<String>) -> laravel::Result<Response> {
    let id = Id(part);
    let question = ask(move |engine| engine.part(&id).map(|part| engine.live_question(&part.id)))
        .await?
        .or_abort(404)?;
    let accounts = DistributorAccount::query()
        .filter(DistributorAccount::user_id.eq(user.id))
        .get()
        .await?;
    let accounts = accounts
        .into_iter()
        .map(|account| (account.distributor.clone(), (*account.settings).clone()))
        .collect();
    let audience = audience(Some(&user));
    let offers = task::spawn_blocking(move || AccountOffers::ask(&question, accounts, &audience)).await?;

    Ok(Json(offers)
        .into_response()
        .with_header("cache-control", "no-store, private"))
}
