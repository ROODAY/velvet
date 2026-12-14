//! Telling sessions to sync before their sign-out lands, so a device sees
//! "signed out" within seconds instead of at its next scheduled sync.
//!
//! Every revoking path takes a [`Notice`] first (a revoke deletes the
//! sessions' push registrations with them), revokes, and sends the notice
//! only once the revoke has committed. A failed revoke sends nothing.

use tracing::warn;

use crate::push::ttl_ms;
use crate::push_store::Target;
use crate::{AppState, now_ms};

/// The sessions about to be revoked and where to push them.
pub(crate) struct Notice {
    sessions: Vec<i64>,
    targets: Vec<Target>,
}

impl Notice {
    /// For `sessions` that are about to be revoked: reads their push
    /// registrations. A failed read only costs the pushes; the event
    /// streams are still closed.
    pub(crate) async fn prepare(state: &AppState, sessions: Vec<i64>) -> Notice {
        let since = now_ms() - ttl_ms(state.cfg.registration_ttl);
        let targets = match state.store.targets_of(&sessions, since).await {
            Ok(targets) => targets,
            Err(e) => {
                warn!(error = %e, "reading push registrations for a sign-out failed");
                Vec::new()
            }
        };
        Notice { sessions, targets }
    }

    /// For a session that signs itself out: its event streams (a browser's
    /// other tabs) are told, but it gets no push, as it asked.
    pub(crate) fn own(session: i64) -> Notice {
        Notice {
            sessions: vec![session],
            targets: Vec::new(),
        }
    }

    /// Pushes the targets and closes the sessions' event streams (each says
    /// `sync` first). Call it after the revoke committed.
    pub(crate) fn send(self, state: &AppState) {
        for target in self.targets {
            state.pusher.send(target);
        }
        state.events.kick(&self.sessions);
    }
}

/// The ids of `account`'s sessions, except `except`, that are in `only` (or
/// all of them, if `only` is `None`).
pub(crate) async fn session_ids(
    state: &AppState,
    account: i64,
    except: i64,
    only: Option<&[i64]>,
) -> crate::accounts::db::Result<Vec<i64>> {
    Ok(state
        .db
        .sessions(account)
        .await?
        .into_iter()
        .map(|s| s.id)
        .filter(|&id| id != except && only.is_none_or(|ids| ids.contains(&id)))
        .collect())
}
