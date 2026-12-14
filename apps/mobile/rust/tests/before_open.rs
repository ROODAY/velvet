//! Its own test binary: the engine singleton is process-wide, and nothing
//! here ever opens it.

use velvet_mobile::api::engine::*;
use velvet_mobile::api::types::*;

fn assert_not_open<T: std::fmt::Debug>(r: Result<T, BridgeError>) {
    let e = r.unwrap_err();
    assert_eq!(e.kind, "storage");
    assert_eq!(e.message, "storage error: engine not open");
}

#[tokio::test]
async fn calls_before_open_fail_with_storage() {
    assert_not_open(lists("2026-12-04".into()));
    assert_not_open(list_view(ListKeyDto::MyTasks, "2026-12-04".into()));
    assert_not_open(starred("2026-12-04".into()));
    assert_not_open(task(uuid::Uuid::new_v4().to_string()));
    assert_not_open(reminders(0, 1, None));
    assert_not_open(revision());
    assert_not_open(exec(CommandDto::Undo).await);
    assert_not_open(set_tz("UTC".into()).await);
}
