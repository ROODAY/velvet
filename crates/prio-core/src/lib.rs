//! Prio core: domain rules and engine over TaskChampion.

pub mod account;
pub mod engine;
pub mod error;
pub mod export;
pub mod import_google;
pub mod index;
pub mod join;
pub mod key;
pub mod keys;
pub mod model;
pub mod order;
pub mod pairing;
pub mod record;
pub mod rejoin;
pub mod reminders;
pub mod repeat;
pub mod store;
#[cfg(feature = "strength")]
pub mod strength;
pub mod sync;
#[cfg(feature = "ts")]
pub mod ts;
pub mod views;

pub use error::{PrioError, Result};
pub use model::*;
pub use repeat::next_when;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
