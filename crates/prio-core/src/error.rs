//! Typed errors for prio-core.

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PrioError {
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("a list named {0:?} already exists")]
    DuplicateListName(String),
    #[error("sync server unreachable: {0}")]
    SyncUnreachable(String),
    #[error("sync rejected: {0}")]
    SyncRejected(String),
    /// The server answered `404` on a client route: it does not have this account.
    #[error("this server doesn't have your account: {0}")]
    UnknownAccount(String),
    /// The server's history for this account does not continue this
    /// device's: it was rebuilt elsewhere (`410 Gone` on get-child-version)
    /// or this replica's base is gone (`OutOfSync`).
    #[error("this server's history doesn't match this device's: {0}")]
    HistoryMismatch(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("corrupt data: {0}")]
    Corrupt(String),
}

pub type Result<T> = std::result::Result<T, PrioError>;

impl From<taskchampion::Error> for PrioError {
    fn from(e: taskchampion::Error) -> Self {
        PrioError::Storage(e.to_string())
    }
}

impl PrioError {
    /// Stable machine-readable kind, used by the web wrapper.
    pub fn kind(&self) -> &'static str {
        match self {
            PrioError::InvalidInput(_) => "invalid_input",
            PrioError::NotFound(_) => "not_found",
            PrioError::DuplicateListName(_) => "duplicate_list_name",
            PrioError::SyncUnreachable(_) => "sync_unreachable",
            PrioError::SyncRejected(_) => "sync_rejected",
            PrioError::UnknownAccount(_) => "unknown_account",
            PrioError::HistoryMismatch(_) => "history_mismatch",
            PrioError::Storage(_) => "storage",
            PrioError::Corrupt(_) => "corrupt",
        }
    }
}
