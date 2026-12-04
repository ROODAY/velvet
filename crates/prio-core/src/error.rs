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
            PrioError::Storage(_) => "storage",
            PrioError::Corrupt(_) => "corrupt",
        }
    }
}
