use laravel::db::Json;
use laravel::model::model;
use laravel::time::Timestamp;

use crate::views::lists::Picks;

/// A pasted or uploaded parts list as it came in. What its lines mean is worked out on every visit, so it
/// follows the part data.
#[model]
pub struct PartsList {
    #[serde(skip)]
    pub id: u64,
    /// Unguessable: whoever has the address can open the list.
    pub token: String,
    pub name: String,
    #[serde(skip)]
    pub source: String,
    pub boards: u32,
    #[serde(skip)]
    pub picks: Json<Picks>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
