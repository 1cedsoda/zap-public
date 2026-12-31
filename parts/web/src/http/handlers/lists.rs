use laravel::http::UploadedFile;
use laravel::inertia::{self, Page, props};
use laravel::model::create;
use laravel::prelude::*;
use laravel::str;
use laravel::validation::invalid;
use std::collections::BTreeSet;
use zs_bom::Match;
use zs_engine::view::OfferState;
use zs_model::Id;

use crate::models::PartsList;
use crate::services::part_world::{PartWorld, ask};
use crate::views::lists::{CURRENCIES, ListLines, ListPricing, Picks, picked};
use crate::views::models::formats_of_lists;

/// Session key of the lists this browser opened; the lists of others are not listed.
const OWN: &str = "parts_lists";
const LONGEST: usize = 1_000_000;

#[laravel::input]
#[validate(anyone)]
pub struct StoreList {
    #[validate(max_length(1000000))]
    text: Option<String>,
    #[validate(extensions("csv", "tsv", "txt"), max_kilobytes(1024))]
    file: Option<UploadedFile>,
    #[validate(max_length(120))]
    name: Option<String>,
}

#[laravel::query]
pub struct ListOptions {
    #[validate(min_value(1), max_value(1000000))]
    boards: Option<u32>,
    #[validate(one_of(["USD", "EUR", "GBP", "CHF", "JPY", "CNY"]))]
    currency: Option<String>,
}

pub async fn index(session: Session) -> laravel::Result<Page> {
    let own: Vec<String> = session.get(OWN).unwrap_or_default();
    let lists = PartsList::query()
        .filter(PartsList::token.is_in(own))
        .order_by(PartsList::id.desc())
        .get()
        .await?;

    Ok(inertia::render("Lists/Index", props! { lists }))
}

pub async fn store(session: Session, Valid(form): Valid<StoreList>) -> laravel::Result<Redirect> {
    let (source, file_name) = match (form.file, form.text) {
        (Some(file), _) => {
            let name = file.client_name().to_owned();
            (zs_bom::decode(&file.bytes().await?), Some(name))
        }
        (None, Some(text)) => (text, None),
        (None, None) => invalid!(text => "Paste a parts list or choose a file."),
    };
    if source.len() > LONGEST {
        invalid!(text => "The list is too long.");
    }
    if zs_bom::parse(&source).lines.is_empty() {
        invalid!(text => "No line of this text names a part.");
    }

    let list = create!(PartsList {
        token: str::random(32),
        name: form.name.or(file_name).unwrap_or_else(|| "Parts list".to_owned()),
        source,
        boards: 1,
        picks: Picks::new(),
    })
    .await?;

    let mut own: Vec<String> = session.get(OWN).unwrap_or_default();
    own.push(list.token.clone());
    session.put(OWN, own);

    Ok(Redirect::to(format!("/lists/{}", list.token)))
}

pub async fn show(
    world: Inject<PartWorld>,
    Params(token): Params<String>,
    Query(options): Query<ListOptions>,
) -> laravel::Result<Page> {
    let list = PartsList::query()
        .filter(PartsList::token.eq(token))
        .first_or_fail()
        .await?;
    let boards = options.boards.unwrap_or(list.boards).max(1);
    let currency = options.currency.unwrap_or_else(|| CURRENCIES[0].to_owned());
    let content = world.with(|engine| ListLines::new(&list.source, &list.picks, engine))?;

    let (source, picks) = (list.source.clone(), picked(&list.picks));
    let wanted = currency.clone();

    Ok(inertia::render(
        "Lists/Show",
        props! {
            list,
            boards,
            currency,
            currencies => CURRENCIES,
            lines => content.lines,
            skipped => content.skipped,
            formats => formats_of_lists(),
            pricing => inertia::defer(async move || price(source, picks, boards.into(), wanted).await).rescue(),
        },
    ))
}

async fn price(source: String, picks: zs_engine::Picks, boards: u64, currency: String) -> laravel::Result<ListPricing> {
    let text = source.clone();
    let chosen = picks.clone();
    let (lines, _) = ask(move |engine| engine.match_list(&text, &chosen)).await?;
    let parts: BTreeSet<String> = lines
        .into_iter()
        .filter(|(line, _)| !line.dnp)
        .filter_map(|(_, found)| match found {
            Match::Exact { part } => Some(part.part),
            _ => None,
        })
        .collect();
    // One part at a time, so other requests get their turn at the engine in between; the pricing below
    // finds these offers in the store. A distributor that is silent would cost its time limit per part, so
    // the rest is left to the engine, which asks it only once.
    for part in parts {
        let answers = ask(move |engine| engine.offers(&Id(part), false)).await?;
        if answers.iter().any(|answer| answer.state == OfferState::TimedOut) {
            break;
        }
    }

    ask(move |engine| {
        engine
            .price_list(&source, &picks, boards, &currency)
            .map(|view| ListPricing::new(view, engine))
    })
    .await?
    .map_err(laravel::Error::msg)
}

pub async fn destroy(session: Session, Params(token): Params<String>) -> laravel::Result<Redirect> {
    PartsList::query()
        .filter(PartsList::token.eq(token.clone()))
        .first_or_fail()
        .await?
        .delete()
        .await?;

    let mut own: Vec<String> = session.get(OWN).unwrap_or_default();
    own.retain(|known| *known != token);
    session.put(OWN, own);

    Ok(Redirect::to("/lists"))
}
