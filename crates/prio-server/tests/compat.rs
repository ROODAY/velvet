//! prio-server opens a data directory a stock `taskchampion-sync-server`
//! 0.7.1 wrote, and syncs on from it. Skipped locally when the stock binary
//! isn't installed (`$TASKCHAMPION_SYNC_SERVER`, `PATH` or `~/.cargo/bin`);
//! required under `CI`.

mod common;

use common::{StockServer, TestServer};
use prio_core::engine::{Command, Engine, EngineConfig};
use prio_core::test_support::{PlainClient, today};
use prio_core::views::list_view;
use prio_core::{ListKey, NewTask};
use tempfile::TempDir;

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
    }
}

fn titles(e: &Engine) -> Vec<String> {
    let mut titles: Vec<String> = list_view(&e.snapshot(), &ListKey::MyTasks, today())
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

    // 2. prio-server takes it over, the client id an account's with Allow
    // Taskwarrior on (as `admin create-user --client-id` makes it).
    let prio = TestServer::start_in(dir.path(), |_| {}).await;
    let owner = prio.account(account.client_id).await;
    assert!(prio.db.set_allow_taskwarrior(owner.id, true).await.unwrap());
    let mut cfg = account.config(false);
    cfg.url = prio.base.clone();

    // 3. A second device joins through prio-server and sees the stock data;
    // its change reaches the first device.
    let b = engine().await;
    b.sync(cfg.clone()).await.unwrap();
    assert_eq!(titles(&b), ["from stock"]);
    b.exec(Command::AddTask(new_task("from prio")))
        .await
        .unwrap();
    b.sync(cfg.clone()).await.unwrap();
    a.sync(cfg).await.unwrap();
    assert_eq!(titles(&a), ["from prio", "from stock"]);
}
