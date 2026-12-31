use laravel::inertia::{self, Page, props};
use laravel::model::create;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde::Serialize;

use crate::models::{DistributorAccount, User};
use crate::services::distributors::{ACCOUNTS, Distributor, Settings, connection, distributor, shops};

#[laravel::input]
#[validate(authenticated)]
pub struct ConnectAccount {
    #[validate(max_length(400))]
    client_id: Option<String>,
    #[validate(max_length(400))]
    client_secret: Option<String>,
    #[validate(max_length(400))]
    api_key: Option<String>,
    #[validate(max_length(2))]
    site: Option<String>,
    #[validate(max_length(3))]
    currency: Option<String>,
    #[validate(max_length(80))]
    store: Option<String>,
}

#[derive(Serialize)]
struct Row {
    #[serde(flatten)]
    distributor: &'static Distributor,
    connected: bool,
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let own = DistributorAccount::query()
        .filter(DistributorAccount::user_id.eq(user.id))
        .get()
        .await?;
    let distributors: Vec<Row> = ACCOUNTS
        .iter()
        .filter_map(|account| distributor(account.id))
        .map(|distributor| Row {
            distributor,
            connected: own.iter().any(|account| account.distributor == distributor.id),
        })
        .collect();

    Ok(inertia::render(
        "Accounts/Index",
        props! { distributors, shops => shops() },
    ))
}

/// Keeps the key. Whether the distributor takes it shows with the first question.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<String>,
    Valid(form): Valid<ConnectAccount>,
) -> laravel::Result<Redirect> {
    let distributor = distributor(&id).or_abort(404)?;
    let mut settings = Settings::new();
    for field in distributor.fields {
        let given = match field.name {
            "client_id" => &form.client_id,
            "client_secret" => &form.client_secret,
            "api_key" => &form.api_key,
            "site" => &form.site,
            "currency" => &form.currency,
            _ => &form.store,
        };
        match given.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
            Some(text) => {
                settings.insert(field.setting.to_owned(), text.to_owned());
            }
            None if !field.required => {}
            None if field.name == "client_id" => invalid!(client_id => "The client ID is missing."),
            None if field.name == "client_secret" => invalid!(client_secret => "The client secret is missing."),
            None => invalid!(api_key => "The API key is missing."),
        }
    }
    if connection(&settings).is_none() {
        invalid!(store => "This shop is not known.");
    }

    DistributorAccount::update_or_create(
        DistributorAccount::user_id.eq(user.id) & DistributorAccount::distributor.eq(distributor.id),
        create!(DistributorAccount {
            user_id: user.id,
            distributor: distributor.id,
            settings,
        }),
    )
    .await?;
    inertia::flash("toast", format!("{} is connected", distributor.name))?;

    Ok(Redirect::to("/accounts"))
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<String>,
) -> laravel::Result<Redirect> {
    let distributor = distributor(&id).or_abort(404)?;
    DistributorAccount::query()
        .filter(DistributorAccount::user_id.eq(user.id))
        .filter(DistributorAccount::distributor.eq(distributor.id))
        .delete()
        .await?;
    inertia::flash("toast", format!("The key for {} is deleted", distributor.name))?;

    Ok(Redirect::to("/accounts"))
}
