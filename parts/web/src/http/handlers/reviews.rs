use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::{ValidRequest, invalid};
use std::collections::BTreeMap;
use zs_engine::view::{PinProposal, ReviewDecision};
use zs_model::{Id, Value};

use crate::models::User;
use crate::services::part_world::PartWorld;

/// The author of decisions made without a login, so the claim still names where it came from.
const DEV_AUTHOR: &str = "web";

/// The property of pins that wait for a person.
const PINS: &str = "pin_table.proposal";

#[laravel::input]
#[validate(anyone)]
pub struct StoreReview {
    #[validate(required)]
    subject: String,
    #[validate(required)]
    property: String,
    #[validate(required, one_of(["accept", "correct", "reject"]))]
    action: String,
    claim: Option<u64>,
    value: Option<String>,
    #[validate(required, min_length(3), max_length(2000))]
    reason: String,
}

pub async fn index(world: Inject<PartWorld>) -> laravel::Result<Page> {
    let (items, pins) = world.with(|engine| {
        let items = engine.review_queue();
        let pins: BTreeMap<Id, PinProposal> = items
            .iter()
            .filter(|item| item.property == PINS)
            .filter_map(|item| Some((item.subject.clone(), engine.pin_proposal(&item.subject)?)))
            .collect();
        (items, pins)
    })?;

    Ok(inertia::render("Review/Index", props! { items, pins }))
}

pub async fn store(world: Inject<PartWorld>, input: ValidRequest<StoreReview>) -> laravel::Result<Redirect> {
    let user: Option<User> = input.request().user().await?;
    let (form, _) = input.into_parts();

    let value = match (form.action.as_str(), form.value) {
        ("correct", Some(text)) => Some(parse_value(&text)),
        ("correct", None) => invalid!(value => "A correction needs the value to record."),
        (_, _) => None,
    };
    // A mention is a number, not one of several values: there is no claim to pick.
    if form.property != "mention" && form.action != "correct" && form.claim.is_none() {
        invalid!(claim => "Pick the claim to accept or reject.");
    }

    let mention = form.property == "mention";
    let pins = (form.property == PINS).then(|| form.action.clone());
    let decision = ReviewDecision {
        subject: Id(form.subject),
        property: form.property,
        action: form.action,
        claim: form.claim,
        value,
        author: user.map(|user| user.email).unwrap_or_else(|| DEV_AUTHOR.to_owned()),
        reason: form.reason,
    };

    match world.with(|engine| engine.review(decision))? {
        Ok(_) if mention => inertia::flash("toast", "The decision is recorded")?,
        Ok(_) if pins.as_deref() == Some("reject") => {
            inertia::flash("toast", "The pins are rejected. No symbol is made from them.")?
        }
        Ok(_) if pins.is_some() => inertia::flash("toast", "The pins are confirmed.")?,
        Ok(claim) => inertia::flash("toast", format!("Recorded review claim {claim}"))?,
        Err(error) => invalid!(reason => error),
    }

    Ok(Redirect::back())
}

/// A reviewer types a value as text; JSON in the engine's `Value` shape (`{"type": "quantity", ..}`) is
/// taken as typed, anything else as text.
fn parse_value(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|_| Value::text(text.trim()))
}
