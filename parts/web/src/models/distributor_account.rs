use laravel::crypt::Encrypted;
use laravel::model::model;
use laravel::time::Timestamp;

use crate::services::distributors::Settings;

/// A user's own key for a distributor. It is read to ask the distributor and never shown again, not even
/// to its owner.
#[model]
pub struct DistributorAccount {
    pub id: u64,
    pub user_id: u64,
    pub distributor: String,
    #[serde(skip)]
    pub settings: Encrypted<Settings>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
