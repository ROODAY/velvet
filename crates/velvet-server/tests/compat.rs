//! velvet-server opens a data directory a stock `taskchampion-sync-server`
//! 0.7.1 wrote, as is: its client ids are orphans (no account owns them),
//! and their data is intact. Skipped locally when the stock binary
//! isn't installed (`$TASKCHAMPION_SYNC_SERVER`, `PATH` or `~/.cargo/bin`);
//! required under `CI`.

mod common;

use common::{StockServer, TestServer, WEB_URL};
use tempfile::TempDir;
use velvet_core::engine::{Command, Engine, EngineConfig};
use velvet_core::test_support::{PlainClient, today};
use velvet_core::views::list_view;
use velvet_core::{ListKey, NewTask};
use velvet_server::Config;

fn new_task(title: &str) -> NewTask {
    NewTask {
        list: ListKey::MyTasks,
        parent: None,
        title: title.into(),
        details: String::new(),
        when: None,
        deadline: None,
        starred: false,
        repeat: None,
        nag: None,
        priority: None,
        tags: vec![],
    }
}

fn titles(e: &Engine) -> Vec<String> {
    let mut titles: Vec<String> = list_view(
        &e.snapshot(),
        &ListKey::MyTasks,
        today(),
        velvet_core::test_support::now(),
    )
    .unwrap()
    .open
    .iter()
    .map(|n| n.task.title.clone())
    .collect();
    titles.sort();
    titles
}

async fn engine() -> Engine {
    Engine::open_in_memory(EngineConfig { tz: chrono_tz::UTC })
        .await
        .unwrap()
}

#[tokio::test]
async fn opens_a_stock_0_7_1_data_directory() {
    let dir = TempDir::new().unwrap();
    let a = engine().await;

    // 1. The stock server writes the data directory.
    let Some(stock) = StockServer::start(dir.path()).await else {
        return;
    };
    let account = PlainClient::new(&stock.url);
    a.exec(Command::AddTask(new_task("from stock")))
        .await
        .unwrap();
    a.sync(account.config(false)).await.unwrap();
    drop(stock);

    // 2. velvet-server opens it. No account owns the stock client id: the
    // operator's `orphans` lists it.
    let velvet = TestServer::start_in(dir.path(), |_| {}).await;
    let mut cfg = Config::new(dir.path().to_path_buf());
    cfg.web_url = WEB_URL.to_string();
    let orphans = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        velvet_server::admin::run(&["orphans".to_string()], &cfg, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    })
    .await
    .unwrap();
    assert_eq!(
        orphans,
        format!("{}\n1 orphaned client id\n", account.client_id)
    );

    // Its data is intact: given to an account here in the database (no
    // command does that since 0.5), a session syncs on from it.
    let owner = velvet.account(account.client_id).await;
    let (_, token) = velvet.session(&owner).await;
    let mut cfg = account.config(false);
    cfg.url = velvet.s(&token);

    // 3. A second device joins through velvet-server and sees the stock data;
    // its change reaches the first device.
    let b = engine().await;
    b.sync(cfg.clone()).await.unwrap();
    assert_eq!(titles(&b), ["from stock"]);
    b.exec(Command::AddTask(new_task("from velvet")))
        .await
        .unwrap();
    b.sync(cfg.clone()).await.unwrap();
    a.sync(cfg).await.unwrap();
    assert_eq!(titles(&a), ["from stock", "from velvet"]);
}
