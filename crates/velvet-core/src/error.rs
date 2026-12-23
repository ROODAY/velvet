//! Typed errors for velvet-core.

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum VelvetError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("a list named {0:?} already exists")]
    DuplicateListName(String),
    #[error("a tag named {0:?} already exists")]
    DuplicateTagName(String),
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
    /// The data on this device or on the server is from a newer Velvet
    /// (a schema above [`crate::keys::SCHEMA_VERSION`]): writing or syncing
    /// could damage it, so both stop. Reading keeps working.
    #[error("Update Velvet to keep syncing")]
    UpdateRequired,
    #[error("storage error: {0}")]
    Storage(String),
    #[error("corrupt data: {0}")]
    Corrupt(String),
}

pub type Result<T> = std::result::Result<T, VelvetError>;

impl From<taskchampion::Error> for VelvetError {
    fn from(e: taskchampion::Error) -> Self {
        // A TaskChampion error can carry a session URL: never show its token.
        VelvetError::Storage(crate::sync::redact(&e.to_string()))
    }
}

impl VelvetError {
    /// Stable machine-readable kind, used by the web wrapper.
    pub fn kind(&self) -> &'static str {
        match self {
            VelvetError::InvalidInput(_) => "invalid_input",
            VelvetError::NotFound(_) => "not_found",
            VelvetError::DuplicateListName(_) => "duplicate_list_name",
            VelvetError::DuplicateTagName(_) => "duplicate_tag_name",
            VelvetError::SyncUnreachable(_) => "sync_unreachable",
            VelvetError::SyncRejected(_) => "sync_rejected",
            VelvetError::UnknownAccount(_) => "unknown_account",
            VelvetError::HistoryMismatch(_) => "history_mismatch",
            VelvetError::UploadPending(_) => "upload_pending",
            VelvetError::SignedOut => "signed_out",
            VelvetError::WrongKey => "wrong_key",
            VelvetError::RotationInProgress => "rotation_in_progress",
            VelvetError::EmailUnconfirmed => "email_unconfirmed",
            VelvetError::Account { .. } => "account",
            VelvetError::UpdateRequired => "update_required",
            VelvetError::Storage(_) => "storage",
            VelvetError::Corrupt(_) => "corrupt",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_input_displays_the_message_alone() {
        assert_eq!(
            VelvetError::InvalidInput("a subtask can't repeat".into()).to_string(),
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
        let msg = VelvetError::from(e).to_string();
        assert!(!msg.contains(&token), "{msg}");
        assert!(msg.contains("/s/<token>/"), "{msg}");
    }
}
