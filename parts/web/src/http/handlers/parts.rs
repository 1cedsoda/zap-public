use laravel::auth::Auth;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use zs_model::Id;

use crate::models::User;
use crate::services::part_world::{PartWorld, ask, audience};
use crate::support::Outcome;
use crate::views::models::ModelsView;
use crate::views::offers::OffersView;
use crate::views::part::{AlternatesView, PartPage};
use crate::views::search::{self, Filters};

#[laravel::query]
pub struct PartFilters {
    #[default]
    q: String,
    /// The engine calls the search text `text`; links written that way work as well.
    text: Option<String>,
    #[default]
    symbol: bool,
    #[default]
    footprint: bool,
    #[default]
    body: bool,
    #[default]
    in_stock: bool,
    manufacturer: Option<String>,
    package: Option<String>,
    licence: Option<String>,
    #[default = 1]
    #[validate(min_value(1))]
    page: u32,
}

pub async fn index(world: Inject<PartWorld>, Query(query): Query<PartFilters>) -> laravel::Result<Page> {
    let given = |value: Option<String>| value.filter(|value| !value.is_empty());
    let filters = Filters {
        q: given(query.text).unwrap_or(query.q),
        symbol: query.symbol,
        footprint: query.footprint,
        body: query.body,
        in_stock: query.in_stock,
        manufacturer: given(query.manufacturer),
        package: given(query.package),
        licence: given(query.licence),
    };
    let page = query.page as usize;
    let results = world
        .with(|engine| search::search(engine, filters, page))?
        .map_err(laravel::Error::msg)?;

    Ok(inertia::render("Parts/Index", props! { results }))
}

pub async fn show(
    world: Inject<PartWorld>,
    auth: Auth<User>,
    Params(id): Params<String>,
) -> laravel::Result<Result<Page, Redirect>> {
    let id = Id(id);
    let audience = audience(auth.user().await?.as_ref());
    let (part, mentioned) = world.with(|engine| {
        let part = engine.part_for(&id, &audience).map(|part| PartPage::new(part, engine));
        let mentioned = part.is_none() && engine.mention(&id).is_some();
        (part, mentioned)
    })?;
    if mentioned {
        return Ok(Err(Redirect::to(format!("/mentions/{id}"))));
    }
    let part = part.or_abort(404)?;

    let models_id = part.id.clone();
    let offers_id = part.id.clone();
    let alternates_id = part.id.clone();

    Ok(Ok(inertia::render(
        "Parts/Show",
        props! {
            part,
            models => inertia::defer(async move || -> laravel::Result<Outcome<ModelsView>> {
                Ok(ask(move |engine| ModelsView::load(engine, &models_id, &audience)).await?.into())
            })
            .group("models")
            .rescue(),
            offers => inertia::defer(async move || -> laravel::Result<OffersView> {
                ask(move |engine| OffersView::load(engine, &offers_id)).await
                            })
                            .group("offers")
                            .rescue(),
                            alternates => inertia::defer(async move || -> laravel::Result<Outcome<AlternatesView>> {
                                Ok(ask(move |engine| AlternatesView::load(engine, &alternates_id)).await?.into())
                            })
                            .group("alternates")
                            .rescue(),
        },
    )))
}
