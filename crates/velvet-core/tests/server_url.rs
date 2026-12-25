//! The server URL setting against real sync servers: the probe, servers
//! without the account, the recovery calls and the move check.
//! These tests sync each account's session route at any base URL (the
//! account's server, another name for it, or a proxy or redirect in front of
//! it). Each test has its own velvet-servers; skipped locally when the binary
//! is missing (`cargo build -p velvet-server`).
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;
use velvet_core::engine::{Command, Engine, EngineConfig, is_choose_join};
use velvet_core::join::{JoinMode, is_other_tasks};
use velvet_core::sync::{
    ServerProbe, ServerUrl, SyncConfig, check_moved_session, probe, session_url,
};
use velvet_core::test_support::{
    Account, Fault, FaultProxy, PlainClient, VelvetServer, fault_proxy, http_server,
    redirect_server, redirect_server_with, spawn_velvet_server,
    spawn_velvet_server_with_accounts_of,
};
use velvet_core::{ListKey, NewTask, TaskId, TaskPatch, TaskStatus, VelvetError};

const ROUTE: &str = "/v1/client/get-child-version/00000000-0000-0000-0000-000000000000";

fn url(s: &str) -> ServerUrl {
    ServerUrl::parse(s).unwrap()
}

/// `key`'s session configuration with `server` as the base.
fn cfg(key: &Account, server: &str) -> SyncConfig {
    SyncConfig::session(
        &url(server),
        &key.session,
        key.client_id,
        &key.key,
        key.format,
        false,
    )
}

/// [`probe`] of `key`'s session route with `server` as the base.
async fn probe_at(key: &Account, server: &str) -> ServerProbe {
    probe(&session_url(&url(server), &key.session), key.client_id).await
}

/// Two servers; the second holds the first one's account without its data
/// (a server the account moves to, before the upload). Returns the servers,
/// the account on the first and the same account on the second.
async fn two_servers() -> Option<(VelvetServer, VelvetServer, Account, Account)> {
    let a = spawn_velvet_server()?;
    let key = Account::new(&a).await;
    let x = spawn_velvet_server_with_accounts_of(&a)?;
    let moved = key.moved_to(&x);
    Some((a, x, key, moved))
}

async fn device() -> Engine {
    Engine::open_in_memory(EngineConfig { tz: chrono_tz::UTC })
        .await
        .unwrap()
}

async fn add(e: &Engine, title: &str) {
    add_with(e, title, "").await;
}

async fn add_with(e: &Engine, title: &str, details: &str) {
    e.exec(Command::AddTask(NewTask {
        list: ListKey::MyTasks,
        parent: None,
        title: title.into(),
        details: details.into(),
        when: None,
        deadline: None,
        starred: false,
        repeat: None,
        nag: None,
        priority: None,
        tags: vec![],
    }))
    .await
    .unwrap();
}

fn titles(e: &Engine) -> BTreeSet<String> {
    e.snapshot()
        .tasks
        .values()
        .filter(|t| t.status != TaskStatus::Deleted)
        .map(|t| t.title.clone())
        .collect()
}

fn page(status: &str, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

// ---- probe ----

#[tokio::test]
async fn probe_has_data_and_no_data() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let key = Account::new(&srv).await;
    assert_eq!(probe_at(&key, &base).await, ServerProbe::NoData);
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(probe_at(&key, &base).await, ServerProbe::HasData);
}

#[tokio::test]
async fn probe_unreachable() {
    let p = probe(&url("http://127.0.0.1:1"), Uuid::new_v4()).await;
    assert_eq!(p, ServerProbe::Unreachable);
}

#[tokio::test]
async fn probe_html_200_is_not_a_sync_server() {
    let base = http_server(|_| page("200 OK", "text/html", "<html>hello</html>"));
    let p = probe(&url(&base), Uuid::new_v4()).await;
    assert_eq!(p, ServerProbe::NotASyncServer);
}

/// Review focus 3: a site that 404s everywhere looks like a server without
/// the account. Accepted; the words for NoData don't claim a sync server.
#[tokio::test]
async fn probe_404_page_is_no_data() {
    let base = http_server(|_| page("404 Not Found", "text/html", "<html>nope</html>"));
    let p = probe(&url(&base), Uuid::new_v4()).await;
    assert_eq!(p, ServerProbe::NoData);
}

/// 0.7.1 answers `410` for the nil parent once early versions are dropped.
#[tokio::test]
async fn probe_410_is_has_data() {
    let base = http_server(|_| page("410 Gone", "text/plain", ""));
    let p = probe(&url(&base), Uuid::new_v4()).await;
    assert_eq!(p, ServerProbe::HasData);
}

#[tokio::test]
async fn probe_refused() {
    let base = http_server(|_| page("403 Forbidden", "text/plain", "unknown x-client-id"));
    let p = probe(&url(&base), Uuid::new_v4()).await;
    assert_eq!(p, ServerProbe::Refused);
}

#[tokio::test]
async fn same_account_on_a_second_url_keeps_data() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let other = base.replace("127.0.0.1", "localhost");
    let key = Account::new(&srv).await;
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(probe_at(&key, &other).await, ServerProbe::HasData);
    add(&a, "two").await;
    a.sync(cfg(&key, &other)).await.unwrap();
    let b = device().await;
    b.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
    assert_eq!(titles(&b).len(), 2);
}

// ---- servers without the account ----

/// A synced device with a local edit, pointed at a server without the
/// account. Unguarded, 0.7.1 would accept the upload chained to a parent it
/// never saw, and no Velvet device could join the account there afterwards
/// (`410` for the nil parent). The guard stops it before anything uploads.
#[tokio::test]
async fn guard_stops_sync_to_a_server_without_the_account() {
    let Some((srv, empty, key, moved)) = two_servers().await else {
        return;
    };
    let base = srv.url.clone();
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    add(&a, "two").await;
    let err = a.sync(cfg(&moved, &empty.url)).await.unwrap_err();
    assert!(matches!(&err, VelvetError::UnknownAccount(_)), "{err:?}");
    assert_eq!(probe_at(&moved, &empty.url).await, ServerProbe::NoData);
    // The device keeps its data, and the edit still reaches its own server.
    assert_eq!(titles(&a).len(), 2);
    a.sync(cfg(&key, &base)).await.unwrap();
    let b = device().await;
    b.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
}

#[tokio::test]
async fn guard_allows_first_sync() {
    let Some(empty) = spawn_velvet_server() else {
        return;
    };
    let key = Account::new(&empty).await;
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &empty.url)).await.unwrap();
    // A later sync, with a non-nil parent, passes the check too.
    add(&a, "two").await;
    a.sync(cfg(&key, &empty.url)).await.unwrap();
    let b = device().await;
    b.sync(cfg(&key, &empty.url)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
    assert_eq!(titles(&b).len(), 2);
}

/// The same without a local edit: a plain sync uploads nothing, which is why
/// [`Engine::upload_to_server`] exists.
#[tokio::test]
async fn sync_without_local_changes_uploads_nothing() {
    let Some((srv, empty, key, moved)) = two_servers().await else {
        return;
    };
    let base = srv.url.clone();
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    // And doesn't say that it synced.
    let err = a.sync(cfg(&moved, &empty.url)).await.unwrap_err();
    assert!(matches!(&err, VelvetError::UnknownAccount(_)), "{err:?}");
    assert_eq!(probe_at(&moved, &empty.url).await, ServerProbe::NoData);
    assert_eq!(titles(&a).len(), 1);
}

#[tokio::test]
async fn upload_to_empty_server() {
    let Some((srv, empty, key, moved)) = two_servers().await else {
        return;
    };
    let base = srv.url.clone();
    let a = device().await;
    add(&a, "one").await;
    add(&a, "two").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    // No local changes: everything is uploaded all the same.
    a.upload_to_server(cfg(&moved, &empty.url)).await.unwrap();
    assert_eq!(probe_at(&moved, &empty.url).await, ServerProbe::HasData);
    assert_eq!(titles(&a).len(), 2);
    let b = device().await;
    b.sync(cfg(&moved, &empty.url)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
}

#[tokio::test]
async fn other_device_after_upload() {
    let Some((srv, empty, key, moved)) = two_servers().await else {
        return;
    };
    assert_eq!(moved.client_id, key.client_id, "the same account");
    let base = srv.url.clone();
    let (a, b) = (device().await, device().await);
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    b.sync(cfg(&key, &base)).await.unwrap();
    add(&a, "only on the new server").await;
    a.upload_to_server(cfg(&moved, &empty.url)).await.unwrap();

    let err = b.sync(cfg(&moved, &empty.url)).await.unwrap_err();
    assert!(matches!(&err, VelvetError::HistoryMismatch(_)), "{err:?}");
    b.join(
        cfg(&moved, &empty.url),
        Some(key.client_id),
        Some(JoinMode::KeepRemote),
    )
    .await
    .unwrap();
    assert_eq!(titles(&b), titles(&a));
    // And it keeps syncing there.
    add(&b, "from b").await;
    b.sync(cfg(&moved, &empty.url)).await.unwrap();
    a.sync(cfg(&moved, &empty.url)).await.unwrap();
    assert!(titles(&a).contains("from b"));
}

/// An upload to a server that holds the account's data is refused before
/// anything is rebuilt: the other device's tasks and this replica survive.
#[tokio::test]
async fn upload_refuses_a_server_with_data() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let key = Account::new(&srv).await;
    let (a, b) = (device().await, device().await);
    add(&a, "from a").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    add(&b, "from b").await;
    b.join(cfg(&key, &base), None, Some(JoinMode::Merge))
        .await
        .unwrap();
    b.sync(cfg(&key, &base)).await.unwrap();
    add(&b, "local only").await;
    let before = titles(&b);
    let err = b.upload_to_server(cfg(&key, &base)).await.unwrap_err();
    assert!(
        matches!(&err, VelvetError::InvalidInput(m) if m.contains("use join instead")),
        "{err:?}"
    );
    // Nothing was rebuilt: same tasks, and the unsynced one still syncs.
    assert_eq!(titles(&b), before);
    // The server still has everyone's tasks.
    b.sync(cfg(&key, &base)).await.unwrap();
    a.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(titles(&a), titles(&b));
    assert!(
        ["from a", "from b", "local only"]
            .iter()
            .all(|t| titles(&a).contains(*t))
    );
}

// ---- server moves ----

/// TaskChampion's `reqwest` follows a `308` and re-sends POST bodies.
#[tokio::test]
async fn sync_follows_308() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let old = redirect_server(&base);
    let key = Account::new(&srv).await;
    let a = device().await;
    add(&a, "through the redirect").await;
    a.sync(cfg(&key, &old)).await.unwrap();
    add(&a, "second version").await;
    a.sync(cfg(&key, &old)).await.unwrap();
    let b = device().await;
    b.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
    assert_eq!(titles(&b).len(), 2);
}

async fn account_with_data(srv: &VelvetServer) -> Account {
    let key = Account::new(srv).await;
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &srv.url)).await.unwrap();
    key
}

#[tokio::test]
async fn check_moved_finds_new_base() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let key = account_with_data(&srv).await;
    let old = redirect_server(&base);
    let moved = check_moved_session(&url(&old), &key.session, key.client_id)
        .await
        .unwrap();
    assert_eq!(moved, Some(url(&base)));
}

/// Review focus 1: only a `301`/`308` to the same route, keeping the scheme,
/// at a base that has the account, counts.
#[tokio::test]
async fn check_moved_rejects() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let key = account_with_data(&srv).await;
    let b = base.trim_end_matches('/').to_string();
    let moved = |old: String, a: &Account| {
        let (session, id) = (a.session.clone(), a.client_id);
        async move { check_moved_session(&url(&old), &session, id).await.unwrap() }
    };
    let to = b.clone();
    let old = redirect_server_with(302, move |p| format!("{to}{p}"));
    assert_eq!(moved(old, &key).await, None);

    let to = b.clone();
    let old = redirect_server_with(308, move |_| format!("{to}/login"));
    assert_eq!(moved(old, &key).await, None);

    let to = b.clone();
    let old = redirect_server_with(308, move |p| format!("{to}{p}?next=1"));
    assert_eq!(moved(old, &key).await, None);

    // The token must move too: the route without it isn't the move.
    let to = b.clone();
    let old = redirect_server_with(308, move |_| format!("{to}{ROUTE}"));
    assert_eq!(moved(old, &key).await, None);

    // The new base doesn't have the account's data.
    let old = redirect_server(&base);
    assert_eq!(moved(old, &Account::new(&srv).await).await, None);
    // (https -> http is unit-tested in `sync.rs`.)
}

#[tokio::test]
async fn check_moved_on_a_normal_server_is_none() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let key = account_with_data(&srv).await;
    assert_eq!(
        check_moved_session(&url(&base), &key.session, key.client_id)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn check_moved_unreachable_is_none() {
    let session = velvet_core::sync::Session::new("a".repeat(43)).unwrap();
    let r = check_moved_session(&url("http://127.0.0.1:1"), &session, Uuid::new_v4()).await;
    assert_eq!(r, Ok(None));
}

// ---- an upload that didn't finish ----

fn kind(r: &Result<velvet_core::sync::SyncOutcome, VelvetError>) -> &'static str {
    match r {
        Ok(_) => "ok",
        Err(e) => e.kind(),
    }
}

fn id_of(e: &Engine, title: &str) -> TaskId {
    let all = e.snapshot();
    let mut found = all.tasks.values().filter(|t| t.title == title);
    found.next().unwrap_or_else(|| panic!("no {title}")).id
}

async fn delete(e: &Engine, title: &str) {
    let id = id_of(e, title);
    e.exec(Command::DeleteTask { id }).await.unwrap();
}

async fn retitle(e: &Engine, title: &str, to: &str) {
    let patch = TaskPatch {
        title: Some(to.into()),
        ..Default::default()
    };
    let id = id_of(e, title);
    e.exec(Command::UpdateTask { id, patch }).await.unwrap();
}

/// Every task with its title and status, deleted ones included.
fn tasks(e: &Engine) -> BTreeMap<Uuid, (String, String)> {
    let all = e.snapshot();
    let all = all.tasks.values();
    all.map(|t| (t.id.0, (t.title.clone(), format!("{:?}", t.status))))
        .collect()
}

async fn open(dir: &tempfile::TempDir) -> Engine {
    let cfg = || EngineConfig { tz: chrono_tz::UTC };
    // The last engine's thread closes the database shortly after its handle.
    loop {
        match Engine::open_sqlite(dir.path().to_path_buf(), cfg()).await {
            Ok(e) => return e,
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(50)).await,
        }
    }
}

/// How an upload ends: the route, what happens to it, and how many requests to
/// it get through first.
type Stop = (&'static str, Fault, usize);

/// Nothing arrived; the first version did but not its answer; the first of
/// several did; so did the second, but not its answer.
const STOPS: [Stop; 4] = [
    ("add-version", Fault::Refuse, 0),
    ("add-version", Fault::LoseReply, 0),
    ("add-version", Fault::Refuse, 1),
    ("add-version", Fault::LoseReply, 1),
];

/// A device (SQLite) with tasks of the account `old`, or that never synced,
/// whose upload to the empty account `new` stopped. Both are on `srv`; the
/// device reaches `new` through `proxy`.
struct Stopped {
    srv: VelvetServer,
    proxy: FaultProxy,
    old: Account,
    new: Account,
    d: Engine,
    dir: tempfile::TempDir,
    /// The account `d` last synced with.
    last: Option<Uuid>,
}

impl Stopped {
    /// With enough tasks for four versions.
    async fn new(stop: Stop, synced: bool) -> Option<Stopped> {
        let srv = spawn_velvet_server()?;
        let (old, new) = (Account::new(&srv).await, Account::new(&srv).await);
        let proxy = fault_proxy(&srv.url);
        let dir = tempfile::tempdir().unwrap();
        let d = open(&dir).await;
        for t in ["one", "two", "three", "trash"] {
            add(&d, t).await;
        }
        for n in 0..30 {
            add_with(&d, &format!("big {n}"), &"x".repeat(100_000)).await;
        }
        if synced {
            d.sync(old.config(false)).await.unwrap();
        }
        // Not sent anywhere yet.
        add(&d, "offline").await;
        delete(&d, "trash").await;
        let s = Stopped {
            last: synced.then_some(old.client_id),
            srv,
            proxy,
            old,
            new,
            d,
            dir,
        };
        let before = tasks(&s.d);
        s.proxy.fail_after(stop.0, stop.1, stop.2);
        let r = s.join(None).await;
        assert!(r.is_err(), "the upload must fail: {r:?}");
        s.proxy.heal();
        assert_eq!(tasks(&s.d), before);
        Some(s)
    }

    fn to_new(&self) -> SyncConfig {
        cfg(&self.new, &self.proxy.url)
    }

    async fn join(
        &self,
        mode: Option<JoinMode>,
    ) -> Result<velvet_core::sync::SyncOutcome, VelvetError> {
        self.d.join(self.to_new(), self.last, mode).await
    }

    async fn restart(self) -> Stopped {
        let Stopped { d, dir, .. } = self;
        drop(d);
        let d = open(&dir).await;
        Stopped { d, dir, ..self }
    }

    /// The upload goes on without a question, and the account has it all.
    async fn goes_on(&self, why: &str) {
        let check = self.d.check_join(self.to_new(), self.last).await.unwrap();
        assert!(!check.ask && check.same_account, "{why}: {check:?}");
        let r = self.join(None).await;
        assert_eq!(kind(&r), "ok", "{why}: {r:?}");
        self.is_complete(why).await;
    }

    async fn is_complete(&self, why: &str) {
        let fresh = device().await;
        fresh.join(self.to_new(), None, None).await.unwrap();
        assert_eq!(tasks(&fresh), tasks(&self.d), "{why}");
        // From here on it is an account like any other.
        add(&fresh, "from the new one").await;
        fresh.sync(self.to_new()).await.unwrap();
        self.d.sync(self.to_new()).await.unwrap();
        assert_eq!(tasks(&fresh), tasks(&self.d), "{why}");
    }
}

/// From every way to try again, after a restart too, with changes made since.
#[tokio::test]
async fn an_unfinished_upload_goes_on() {
    for (n, stop) in STOPS.into_iter().enumerate() {
        for synced in [true, false] {
            let why = format!("{stop:?}, synced: {synced}");
            let Some(mut s) = Stopped::new(stop, synced).await else {
                return;
            };
            if n % 2 == 1 {
                s = s.restart().await;
            }
            add(&s.d, "added since").await;
            retitle(&s.d, "one", "one, later").await;
            delete(&s.d, "two").await;
            match (n + usize::from(synced)) % 3 {
                0 => {
                    s.d.upload_to_server(s.to_new()).await.expect(&why);
                    s.is_complete(&why).await;
                }
                1 if n > 0 => s.goes_on(&why).await,
                1 => {
                    s.join(None).await.expect(&why);
                    s.is_complete(&why).await;
                }
                _ => {
                    s.d.rejoin(s.to_new()).await.expect(&why);
                    s.is_complete(&why).await;
                }
            }
            assert_eq!(titles(&s.d).len(), 35, "{why}");
            assert!(titles(&s.d).contains("one, later"), "{why}");
        }
    }
}

/// It stops again and again, each time a little further on.
#[tokio::test]
async fn an_upload_that_stops_often_ends() {
    let Some(mut s) = Stopped::new(STOPS[1], true).await else {
        return;
    };
    for n in 0..3 {
        add(&s.d, &format!("try {n}")).await;
        s.proxy.fail("add-version", Fault::LoseReply);
        assert!(s.join(None).await.is_err(), "{n}");
        s.proxy.heal();
        s = s.restart().await;
    }
    s.goes_on("at last").await;
}

/// The device is what it was: its old account gets what wasn't sent, and what
/// others did there since is kept. The upload can still go on after that.
#[tokio::test]
async fn back_to_the_old_account_after_an_unfinished_upload() {
    for stop in STOPS {
        let why = format!("{stop:?}");
        let Some(s) = Stopped::new(stop, true).await else {
            return;
        };
        let other = device().await;
        other.join(s.old.config(false), None, None).await.unwrap();
        retitle(&other, "one", "one, elsewhere").await;
        delete(&other, "two").await;
        other.sync(s.old.config(false)).await.unwrap();

        let s = s.restart().await;
        // Even without the word that it is its own.
        s.d.sync(s.old.config(false)).await.expect(&why);
        other.sync(s.old.config(false)).await.unwrap();
        assert_eq!(tasks(&other), tasks(&s.d), "{why}");
        let now = titles(&s.d);
        assert!(now.contains("one, elsewhere") && now.contains("offline"));
        assert!(!now.contains("two") && !now.contains("trash"), "{why}");
        if stop != STOPS[0] {
            s.goes_on(&why).await;
        } else {
            s.join(None).await.expect(&why);
            s.is_complete(&why).await;
        }
        assert!(titles(&s.d).contains("one, elsewhere"), "{why}");
        assert!(!titles(&s.d).contains("two"), "{why}");
    }
}

/// Another device takes what arrived and goes on from there.
#[tokio::test]
async fn another_device_joins_an_unfinished_upload() {
    for stop in &STOPS[1..] {
        for synced in [true, false] {
            let why = format!("{stop:?}, synced: {synced}");
            let Some(s) = Stopped::new(*stop, synced).await else {
                return;
            };
            let c = device().await;
            c.join(s.to_new(), None, None).await.unwrap();
            // Whichever arrived.
            let some: Vec<String> = titles(&c).into_iter().take(2).collect();
            retitle(&c, &some[0], "changed by c").await;
            delete(&c, &some[1]).await;
            add(&c, "from c").await;
            c.sync(s.to_new()).await.unwrap();
            add(&s.d, "added since").await;

            let s = s.restart().await;
            s.goes_on(&why).await;
            let now = titles(&s.d);
            assert!(now.contains("changed by c") && now.contains("from c"));
            assert!(!now.contains(&some[0]) && !now.contains(&some[1]));
            c.sync(s.to_new()).await.unwrap();
            assert_eq!(tasks(&c), tasks(&s.d), "{why}");
        }
    }
}

/// Nothing arrived, and then another device filled the account: with other
/// tasks, or with the same ones and more. That is a question, as ever.
#[tokio::test]
async fn another_devices_upload_isnt_taken_for_this_ones() {
    for same_tasks in [false, true] {
        let Some(s) = Stopped::new(STOPS[0], true).await else {
            return;
        };
        let other = device().await;
        if same_tasks {
            other.join(s.old.config(false), None, None).await.unwrap();
        }
        add(&other, "not this device's").await;
        let last = same_tasks.then_some(s.old.client_id);
        other.join(s.to_new(), last, None).await.unwrap();
        let there = tasks(&other);

        let s = s.restart().await;
        let before = tasks(&s.d);
        let check = s.d.check_join(s.to_new(), s.last).await.unwrap();
        assert!(check.ask && !check.same_account, "{same_tasks}: {check:?}");
        let e = s.join(None).await.unwrap_err();
        assert!(is_choose_join(&e), "{e:?}");
        let e = s.d.upload_to_server(s.to_new()).await.unwrap_err();
        assert!(e.to_string().contains("use join instead"), "{e:?}");
        if !same_tasks {
            let e = s.d.rejoin(s.to_new()).await.unwrap_err();
            assert!(is_other_tasks(&e), "{e:?}");
        }
        assert_eq!(tasks(&s.d), before);
        other.sync(s.to_new()).await.unwrap();
        assert_eq!(tasks(&other), there);
        // The answer merges them, and nothing is there twice.
        let all: BTreeSet<_> = titles(&s.d).union(&titles(&other)).cloned().collect();
        s.join(Some(JoinMode::Merge)).await.unwrap();
        other.sync(s.to_new()).await.unwrap();
        assert_eq!((titles(&s.d), titles(&other)), (all.clone(), all));
    }
}

/// The part that arrived is gone again.
#[tokio::test]
async fn the_server_is_emptied_during_an_upload() {
    for stop in &STOPS[1..3] {
        let Some(mut s) = Stopped::new(*stop, true).await else {
            return;
        };
        s.srv.restore(&[]);
        s.join(None).await.unwrap();
        s.is_complete(&format!("{stop:?}")).await;
    }
}

/// After the person signed in to a third account instead, the device's tasks
/// are that one's: the first account is another one then.
#[tokio::test]
async fn a_third_account_ends_an_unfinished_upload() {
    for synced in [true, false] {
        let Some(mut s) = Stopped::new(STOPS[1], synced).await else {
            return;
        };
        let third = Account::new(&s.srv).await;
        let other = device().await;
        add(&other, "of the third").await;
        other.sync(third.config(false)).await.unwrap();
        let to = || third.config(false);
        assert!(s.d.check_join(to(), s.last).await.unwrap().ask);
        let e = s.d.join(to(), s.last, None).await.unwrap_err();
        assert!(is_choose_join(&e), "{e:?}");
        s.d.join(to(), s.last, Some(JoinMode::Merge)).await.unwrap();
        s.last = Some(third.client_id);
        let check = s.d.check_join(s.to_new(), s.last).await.unwrap();
        assert!(check.ask, "synced: {synced}, {check:?}");
        assert!(is_choose_join(&s.join(None).await.unwrap_err()));
        other.sync(to()).await.unwrap();
        assert_eq!(titles(&other), titles(&s.d));
    }
}

/// A sign-up elsewhere left its settings in the account, and no task.
#[tokio::test]
async fn an_upload_to_an_account_with_only_settings_goes_on() {
    for synced in [true, false] {
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let (old, new) = (Account::new(&srv).await, Account::new(&srv).await);
        let web = device().await;
        let name = "Inbox".to_string();
        let list = ListKey::MyTasks;
        let rename = Command::RenameList { list, name };
        web.exec(rename).await.unwrap();
        web.sync(new.config(false)).await.unwrap();
        let proxy = fault_proxy(&srv.url);
        let dir = tempfile::tempdir().unwrap();
        let d = open(&dir).await;
        add(&d, "one").await;
        if synced {
            d.sync(old.config(false)).await.unwrap();
        }
        let last = synced.then_some(old.client_id);
        let to = || cfg(&new, &proxy.url);
        proxy.fail("add-version", Fault::LoseReply);
        assert!(d.join(to(), last, None).await.is_err());
        proxy.heal();
        add(&d, "two").await;
        add(&web, "of the web").await;
        web.sync(new.config(false)).await.unwrap();
        let check = d.check_join(to(), last).await.unwrap();
        assert!(!check.ask && check.same_account, "{synced}: {check:?}");
        d.join(to(), last, None).await.unwrap();
        web.sync(new.config(false)).await.unwrap();
        assert_eq!(tasks(&web), tasks(&d));
        assert_eq!(titles(&d).len(), 3);
        assert_eq!(d.snapshot().meta.my_tasks_name.as_deref(), Some("Inbox"));
        assert_eq!(web.snapshot().meta, d.snapshot().meta);
    }
}

/// `velvet add` in another process while the app uploads, and both upload.
#[tokio::test]
async fn two_processes_upload() {
    let Some(s) = Stopped::new(STOPS[1], true).await else {
        return;
    };
    let second = open(&s.dir).await;
    add(&second, "from the second").await;
    assert!(!second.check_join(s.to_new(), s.last).await.unwrap().ask);
    let one = s.d.join(s.to_new(), s.last, None);
    let two = second.join(s.to_new(), s.last, None);
    let (one, two) = futures::join!(one, two);
    // One may be refused while the other writes; it can try again.
    assert!(one.is_ok() || two.is_ok(), "{one:?} {two:?}");
    for e in [&s.d, &second] {
        e.join(s.to_new(), s.last, None).await.unwrap();
    }
    assert!(titles(&s.d).contains("from the second"));
    s.is_complete("two processes").await;
}

/// A refused upload (the probe isn't "no data") changes nothing, and each
/// probe answer keeps its own kind.
#[tokio::test]
async fn upload_probe_answers_keep_their_kind() {
    let key = PlainClient::new("http://127.0.0.1:1");
    let cfg = |server: &str| SyncConfig {
        url: server.to_string(),
        ..key.config(false)
    };
    let d = device().await;
    add(&d, "one").await;
    let r = d.upload_to_server(cfg("http://127.0.0.1:1")).await;
    assert_eq!(kind(&r), "sync_unreachable", "{r:?}");
    let refused = http_server(|_| page("403 Forbidden", "text/plain", "no"));
    let r = d.upload_to_server(cfg(&refused)).await;
    assert_eq!(kind(&r), "sync_rejected", "{r:?}");
    let html = http_server(|_| page("200 OK", "text/html", "<html>hi</html>"));
    let r = d.upload_to_server(cfg(&html)).await;
    assert!(
        matches!(&r, Err(VelvetError::InvalidInput(m)) if m.contains("not a sync server")),
        "{r:?}"
    );
    assert_eq!(titles(&d).len(), 1);
}
