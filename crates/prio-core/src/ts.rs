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
    Storage,
    Corrupt,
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
            PrioError::Storage(String::new()),
            PrioError::Corrupt(String::new()),
        ];
        let decl = ErrorKind::decl();
        for e in all {
            assert!(decl.contains(&format!("\"{}\"", e.kind())), "{decl}");
        }
    }

    #[test]
    fn export_bindings() {
        // Forces a (re)write of every generated file, including the ones
        // above, regardless of which per-type export tests were filtered in.
        ErrorBody::export_all().unwrap();
        SyncResult::export_all().unwrap();
        KeyInfo::export_all().unwrap();
        crate::join::JoinMode::export_all().unwrap();
        crate::join::JoinCheck::export_all().unwrap();
    }
}
