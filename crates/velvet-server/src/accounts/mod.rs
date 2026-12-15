//! Accounts: the database of accounts, sessions and single-use links
//! (`db`), token and password handling (`secret`), token scopes (`scopes`)
//! and the account API (`api`).

pub(crate) mod api;
pub mod db;
pub(crate) mod pairing;
pub(crate) mod rotation;
pub mod scopes;
pub mod secret;
