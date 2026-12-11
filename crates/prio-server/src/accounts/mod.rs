//! Accounts: the database of accounts, sessions and single-use links
//! (`db`), token and password handling (`secret`), token scopes (`scopes`)
//! and the account API (`api`).
//!
//! Design: `docs/superpowers/specs/2026-12-10-accounts-design.md`.

pub(crate) mod api;
pub mod db;
pub(crate) mod pairing;
pub(crate) mod rotation;
pub mod scopes;
pub mod secret;
