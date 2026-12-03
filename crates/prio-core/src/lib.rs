//! Prio core: domain rules and engine over TaskChampion.

pub mod error;
pub mod keys;
pub mod model;
pub mod record;

pub use error::{PrioError, Result};
pub use model::*;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
