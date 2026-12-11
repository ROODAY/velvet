//! TypeScript-only shapes for the web wrapper (feature `ts`).
//! The other generated types are exported where they are defined.

use ts_rs::TS;

/// The JSON body of every error the wasm wrapper throws.
#[derive(TS)]
#[ts(export)]
#[allow(dead_code)]
pub struct ErrorBody {
    pub kind: ErrorKind,
    pub message: String,
    /// The server's error code on `account` errors (`wrong_credentials`,
    /// `account_disabled`, `http_502`, ...); `other_tasks` or `no_tasks` on
    /// a refused rejoin; `choose_join` on a join that needs a mode.
    #[ts(optional)]
    pub code: Option<String>,
}

/// Mirrors [`crate::PrioError::kind`].
#[derive(TS)]
#[ts(export, rename_all = "snake_case")]
#[allow(dead_code)]
pub enum ErrorKind {
    InvalidInput,
    NotFound,
    DuplicateListName,
    SyncUnreachable,
    SyncRejected,
    UnknownAccount,
    HistoryMismatch,
    UploadPending,
    SignedOut,
    WrongKey,
    RotationInProgress,
    EmailUnconfirmed,
    Account,
    Storage,
    Corrupt,
}

/// How `chrono::Weekday` appears in JSON (its `Display` form), as a union
/// instead of the plain `string` ts-rs would emit for the chrono type.
#[derive(TS)]
#[ts(export)]
#[allow(dead_code)]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

/// The JSON result of `sync`.
#[derive(TS)]
#[ts(export)]
#[allow(dead_code)]
pub struct SyncResult {
    pub changed: bool,
}

/// The JSON result of `checkKey`; the secret is never included.
#[derive(TS)]
#[ts(export)]
#[allow(dead_code)]
pub struct KeyInfo {
    /// The server this key was created on.
    pub url: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PrioError;

    #[test]
    fn error_kinds_match_the_ts_union() {
        let all = [
            PrioError::InvalidInput(String::new()),
            PrioError::NotFound(String::new()),
            PrioError::DuplicateListName(String::new()),
            PrioError::SyncUnreachable(String::new()),
            PrioError::SyncRejected(String::new()),
            PrioError::UnknownAccount(String::new()),
            PrioError::HistoryMismatch(String::new()),
            PrioError::UploadPending(String::new()),
            PrioError::SignedOut,
            PrioError::WrongKey,
            PrioError::RotationInProgress,
            PrioError::EmailUnconfirmed,
            PrioError::Account {
                status: 0,
                code: String::new(),
                message: String::new(),
            },
            PrioError::Storage(String::new()),
            PrioError::Corrupt(String::new()),
        ];
        let decl = ErrorKind::decl();
        for e in all {
            assert!(decl.contains(&format!("\"{}\"", e.kind())), "{decl}");
        }
    }

    #[test]
    fn weekday_union_matches_the_wire_format() {
        let decl = Weekday::decl();
        for d in 0..7 {
            let w = chrono::Weekday::try_from(d as u8).unwrap();
            let json = serde_json::to_string(&w).unwrap();
            assert!(decl.contains(&json), "{json} not in {decl}");
        }
    }

    #[test]
    fn export_bindings() {
        // Forces a (re)write of every generated file, including the ones
        // above, regardless of which per-type export tests were filtered in.
        ErrorBody::export_all().unwrap();
        Weekday::export_all().unwrap();
        SyncResult::export_all().unwrap();
        KeyInfo::export_all().unwrap();
        crate::join::JoinMode::export_all().unwrap();
        crate::join::JoinCheck::export_all().unwrap();
        crate::sync::ServerProbe::export_all().unwrap();
        crate::account::ServerInfo::export_all().unwrap();
        crate::account::Me::export_all().unwrap();
        crate::account::SessionInfo::export_all().unwrap();
        crate::account::Grant::export_all().unwrap();
        crate::strength::Strength::export_all().unwrap();
    }
}
