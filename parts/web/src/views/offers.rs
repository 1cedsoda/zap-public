use std::collections::BTreeMap;

use serde::Serialize;
use zs_engine::view::{OfferAnswer, OfferState, OfferView};
use zs_engine::{Engine, LiveQuestion, live_offers};
use zs_model::Id;
use zs_terms::Audience;

use crate::services::distributors::{ACCOUNTS, PATIENCE, Settings, connection};

#[derive(Debug, Serialize)]
pub struct OffersView {
    pub offers: Vec<OfferView>,
    pub unanswered: Vec<Unanswered>,
}

/// A distributor that lists the part and gave no answer now.
#[derive(Debug, Serialize)]
pub struct Unanswered {
    pub distributor: String,
    pub sku: String,
    pub timed_out: bool,
    pub reason: Option<String>,
    /// Whether an older offer of it is shown instead.
    pub recorded: bool,
}

impl OffersView {
    pub fn load(engine: &mut Engine, id: &Id) -> OffersView {
        let answers = engine.offers(id, false);
        OffersView {
            unanswered: answers.iter().filter_map(Unanswered::of).collect(),
            offers: answers.into_iter().flat_map(|answer| answer.offers).collect(),
        }
    }
}

impl Unanswered {
    fn of(answer: &OfferAnswer) -> Option<Unanswered> {
        (answer.state != OfferState::Answered).then(|| Unanswered {
            distributor: answer.distributor.clone(),
            sku: answer.sku.clone(),
            timed_out: answer.state == OfferState::TimedOut,
            reason: answer.reason.clone(),
            recorded: !answer.offers.is_empty(),
        })
    }
}

/// Offers under a user's own distributor accounts. Sent as JSON to a signed-in user and kept by nobody.
#[derive(Debug, Serialize)]
pub struct AccountOffers {
    pub distributors: Vec<AccountDistributor>,
}

#[derive(Debug, Serialize)]
pub struct AccountDistributor {
    pub id: &'static str,
    pub name: &'static str,
    #[serde(flatten)]
    pub answer: AccountAnswer,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AccountAnswer {
    /// The user has no key for this distributor.
    NotConnected,
    Answered {
        offers: Vec<OfferView>,
    },
    NoAnswer {
        reason: Option<String>,
    },
    TimedOut,
}

impl AccountOffers {
    pub fn ask(question: &LiveQuestion, accounts: BTreeMap<String, Settings>, audience: &Audience) -> AccountOffers {
        let connections = accounts.values().filter_map(connection).collect();
        let mut answers: BTreeMap<String, OfferAnswer> = live_offers(question, connections, audience, PATIENCE)
            .into_iter()
            .map(|answer| (answer.connection.clone(), answer))
            .collect();
        let distributors = ACCOUNTS
            .iter()
            .map(|account| AccountDistributor {
                id: account.id,
                name: account.name,
                answer: match answers.remove(account.id) {
                    None => AccountAnswer::NotConnected,
                    Some(answer) => match answer.state {
                        OfferState::Answered => AccountAnswer::Answered { offers: answer.offers },
                        OfferState::NoAnswer => AccountAnswer::NoAnswer { reason: answer.reason },
                        OfferState::TimedOut => AccountAnswer::TimedOut,
                    },
                },
            })
            .collect();
        AccountOffers { distributors }
    }
}
