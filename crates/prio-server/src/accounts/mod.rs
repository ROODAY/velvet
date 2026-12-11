//! Accounts: the database of accounts, sessions and single-use links
//! (`db`), token and password handling (`secret`) and token scopes
//! (`scopes`).
//!
//! Design: `docs/superpowers/specs/2026-12-10-accounts-design.md`.

pub mod db;
pub mod scopes;
pub mod secret;
