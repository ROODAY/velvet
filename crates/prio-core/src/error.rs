//! Typed errors for prio-core.

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PrioError {
    #[error("{0}")]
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
    /// This device rebuilt its replica to upload it to the server named here
    /// (`upload_to_server`), and that upload hasn't finished: until it does,
    /// syncing anywhere else could replay the rebuilt replica over that
    /// server's history. Holds the server URL, never a key.
    #[error("This device's upload to {0} hasn't finished. Retry it, or use the server's tasks.")]
    UploadPending(String),
    /// The server no longer accepts this device's session (`401`).
    #[error("Signed out. Sign in again to keep syncing.")]
    SignedOut,
    #[error("This key doesn't unlock this account's tasks.")]
    WrongKey,
    #[error("Sync paused: your encryption key is being replaced.")]
    RotationInProgress,
    #[error("Confirm your email to start syncing. Your tasks are safe on this device.")]
    EmailUnconfirmed,
    /// An account API error: HTTP status, the server's error code and its message.
    #[error("{message}")]
    Account {
        status: u16,
        code: String,
        message: String,
    },
    #[error("storage error: {0}")]
    Storage(String),
    #[error("corrupt data: {0}")]
    Corrupt(String),
}

pub type Result<T> = std::result::Result<T, PrioError>;

impl From<taskchampion::Error> for PrioError {
    fn from(e: taskchampion::Error) -> Self {
        // A TaskChampion error can carry a session URL: never show its token.
        PrioError::Storage(crate::sync::redact(&e.to_string()))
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
            PrioError::UploadPending(_) => "upload_pending",
            PrioError::SignedOut => "signed_out",
            PrioError::WrongKey => "wrong_key",
            PrioError::RotationInProgress => "rotation_in_progress",
            PrioError::EmailUnconfirmed => "email_unconfirmed",
            PrioError::Account { .. } => "account",
            PrioError::Storage(_) => "storage",
            PrioError::Corrupt(_) => "corrupt",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_input_displays_the_message_alone() {
        assert_eq!(
            PrioError::InvalidInput("a subtask can't repeat".into()).to_string(),
            "a subtask can't repeat"
        );
    }

    #[test]
    fn taskchampion_errors_never_carry_a_session_token() {
        let token = "AbC-_9".repeat(7) + "x";
        assert_eq!(token.len(), 43);
        let e = taskchampion::Error::Server(format!(
            "http://h.example/s/{token}/v1/client/add-version/x responded with 500"
        ));
        let msg = PrioError::from(e).to_string();
        assert!(!msg.contains(&token), "{msg}");
        assert!(msg.contains("/s/<token>/"), "{msg}");
    }
}
