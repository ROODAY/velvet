#![cfg(target_arch = "wasm32")]

use prio_wasm::PrioWasm;
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

const TODAY: &str = "2026-12-03";
const SERVER: &str = "http://127.0.0.1:1";

fn db() -> String {
    format!("prio-wasm-test-{}", js_sys::Math::random())
}

async fn open(name: &str) -> PrioWasm {
    PrioWasm::open(name.to_string(), "America/Los_Angeles".into())
        .await
        .ok()
        .expect("open")
}

fn add(title: &str) -> String {
    serde_json::json!({"AddTask": {
        "list": "MyTasks", "parent": null, "title": title, "details": "",
        "when": null, "deadline": null, "starred": false, "repeat": null
    }})
    .to_string()
}

async fn sleep(ms: u32) {
    let p = js_sys::Promise::new(&mut |resolve, _| {
        let f = js_sys::Function::new_with_args("r,ms", "setTimeout(r, ms)");
        f.call2(&JsValue::NULL, &resolve, &JsValue::from(ms))
            .unwrap();
    });
    JsFuture::from(p).await.unwrap();
}

fn err_kind(e: JsError) -> String {
    let v: JsValue = e.into();
    let msg = js_sys::Reflect::get(&v, &"message".into())
        .unwrap()
        .as_string()
        .unwrap();
    let j: serde_json::Value = serde_json::from_str(&msg).expect("error message is JSON");
    j["kind"].as_str().unwrap().to_string()
}

#[wasm_bindgen_test]
async fn open_add_view_roundtrip() {
    let p = open(&db()).await;
    let out = p.exec(add("buy milk")).await.ok().expect("exec");
    assert!(out.contains("Task"), "{out}");
    let v = p
        .list_view("\"MyTasks\"".into(), TODAY.into())
        .ok()
        .expect("view");
    assert!(v.contains("buy milk"), "{v}");
    let id = serde_json::from_str::<serde_json::Value>(&out).unwrap()["Task"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(p.task(id).ok().expect("task").contains("buy milk"));
    assert_eq!(
        p.task("00000000-0000-0000-0000-000000000000".into())
            .ok()
            .expect("task"),
        "null"
    );
}

#[wasm_bindgen_test]
async fn errors_are_json_with_kind() {
    let p = open(&db()).await;
    let e = p.exec(add("")).await.err().expect("empty title fails");
    assert_eq!(err_kind(e), "invalid_input");
    let e = p.lists("not-a-date".into()).err().expect("bad date fails");
    assert_eq!(err_kind(e), "invalid_input");
    let e = PrioWasm::open(db(), "Not/AZone".into())
        .await
        .err()
        .expect("bad tz");
    assert_eq!(err_kind(e), "invalid_input");
}

#[wasm_bindgen_test]
async fn on_change_fires() {
    let p = open(&db()).await;
    let seen = Rc::new(Cell::new(0u32));
    let s = seen.clone();
    let cb = Closure::<dyn Fn(f64)>::new(move |_rev| s.set(s.get() + 1));
    p.on_change(cb.as_ref().unchecked_ref::<js_sys::Function>().clone());
    p.exec(add("a")).await.ok().expect("exec");
    sleep(50).await;
    assert!(seen.get() >= 1);
    // Replacing the callback stops the old one.
    let before = seen.get();
    let s2 = Rc::new(Cell::new(0u32));
    let s2c = s2.clone();
    let cb2 = Closure::<dyn Fn(f64)>::new(move |_rev| s2c.set(s2c.get() + 1));
    p.on_change(cb2.as_ref().unchecked_ref::<js_sys::Function>().clone());
    p.exec(add("b")).await.ok().expect("exec");
    sleep(50).await;
    assert_eq!(seen.get(), before);
    assert!(s2.get() >= 1);
}

#[wasm_bindgen_test]
fn check_key_rejects_garbage_and_hides_secret() {
    let e = PrioWasm::check_key("garbage".into())
        .err()
        .expect("garbage rejected");
    assert_eq!(err_kind(e), "invalid_input");
    let key = PrioWasm::generate_key("https://sync.example.com".into());
    assert!(key.starts_with("prio1:"), "{key}");
    let out = PrioWasm::check_key(key.clone()).ok().expect("valid key");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["url"], "https://sync.example.com");
    assert_eq!(v.as_object().unwrap().len(), 1);
    assert!(!out.contains(key.trim_start_matches("prio1:")));
}

#[wasm_bindgen_test]
fn key_client_id_is_a_uuid_and_rejects_garbage() {
    let key = PrioWasm::generate_key("https://sync.example.com".into());
    let id = PrioWasm::key_client_id(key).ok().expect("id");
    assert_eq!(id.len(), 36, "{id}");
    let e = PrioWasm::key_client_id("garbage".into())
        .err()
        .expect("err");
    assert_eq!(err_kind(e), "invalid_input");
}

#[wasm_bindgen_test]
async fn join_surfaces_validate_inputs() {
    let p = open(&db()).await;
    let key = PrioWasm::generate_key("http://127.0.0.1:1".into());
    let e = p
        .check_join(SERVER.into(), key.clone(), Some("not-a-uuid".into()))
        .await
        .err()
        .expect("bad uuid");
    assert_eq!(err_kind(e), "invalid_input");
    let e = p
        .join(SERVER.into(), key.clone(), None, Some("Replace".into()))
        .await
        .err()
        .expect("bad mode");
    assert_eq!(err_kind(e), "invalid_input");
    let e = p
        .join(SERVER.into(), "garbage".into(), None, None)
        .await
        .err()
        .expect("bad key");
    assert_eq!(err_kind(e), "invalid_input");
    let e = p
        .join("not a url".into(), key.clone(), None, None)
        .await
        .err()
        .expect("bad server");
    assert_eq!(err_kind(e), "invalid_input");
    let e = p
        .sync("ftp://x".into(), key.clone())
        .await
        .err()
        .expect("bad server");
    assert_eq!(err_kind(e), "invalid_input");
    let e = p
        .upload_to_server("not a url".into(), key.clone())
        .await
        .err()
        .expect("bad server");
    assert_eq!(err_kind(e), "invalid_input");
}

#[wasm_bindgen_test]
async fn on_change_listener_exception_does_not_stop_notifications() {
    let p = open(&db()).await;
    let calls = Rc::new(Cell::new(0u32));
    let c = calls.clone();
    let cb = Closure::<dyn FnMut(f64)>::new(move |_| {
        c.set(c.get() + 1);
        wasm_bindgen::throw_str("listener failed");
    });
    p.on_change(cb.as_ref().unchecked_ref::<js_sys::Function>().clone());
    p.exec(add("one")).await.ok().expect("exec");
    sleep(50).await;
    p.exec(add("two")).await.ok().expect("exec");
    sleep(50).await;
    assert!(calls.get() >= 2, "{}", calls.get());
    drop(cb);
}

#[wasm_bindgen_test]
async fn reopen_persists() {
    let name = db();
    {
        let p = open(&name).await;
        p.exec(add("persist me")).await.ok().expect("exec");
    }
    sleep(50).await;
    let p = open(&name).await;
    let v = p
        .list_view("\"MyTasks\"".into(), TODAY.into())
        .ok()
        .expect("view");
    assert!(v.contains("persist me"), "{v}");
}

#[wasm_bindgen_test]
async fn patch_null_clears_the_date() {
    let p = open(&db()).await;
    let cmd = serde_json::json!({"AddTask": {
        "list": "MyTasks", "parent": null, "title": "dated", "details": "",
        "when": {"AllDay": "2026-12-05"}, "deadline": null, "starred": false, "repeat": null
    }})
    .to_string();
    let out = p.exec(cmd).await.ok().expect("exec");
    let id = serde_json::from_str::<serde_json::Value>(&out).unwrap()["Task"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(p.task(id.clone()).ok().unwrap().contains("2026-12-05"));
    let patch = serde_json::json!({"UpdateTask": {"id": id, "patch": {"when": null}}}).to_string();
    p.exec(patch).await.ok().expect("patch");
    let t: serde_json::Value = serde_json::from_str(&p.task(id).ok().unwrap()).unwrap();
    assert!(t["when"].is_null(), "{t}");
    assert_eq!(t["title"], "dated");
}

#[wasm_bindgen_test]
fn check_repeat_applies_the_save_rules() {
    let rule = r#"{"freq":"Daily","interval":1,"weekdays":[],"monthly":null,"end":"Never"}"#;
    let when = r#"{"AllDay":"2026-12-03"}"#;
    assert!(PrioWasm::check_repeat(rule.into(), when.into(), None).is_ok());
    // A deadline, or no date, makes the core refuse.
    assert!(PrioWasm::check_repeat(rule.into(), when.into(), Some("2026-12-04".into())).is_err());
    assert!(PrioWasm::check_repeat(rule.into(), "null".into(), None).is_err());
}

#[wasm_bindgen_test]
fn normalize_server_trims_and_validates() {
    assert_eq!(
        PrioWasm::normalize_server(" https://a.b/ ".into())
            .ok()
            .expect("valid"),
        "https://a.b"
    );
    let e = PrioWasm::normalize_server("nope".into())
        .err()
        .expect("invalid");
    assert_eq!(err_kind(e), "invalid_input");
}

#[wasm_bindgen_test]
async fn probe_server_reports_unreachable() {
    let key = PrioWasm::generate_key(SERVER.into());
    let id = PrioWasm::key_client_id(key).ok().expect("id");
    let out = PrioWasm::probe_server(SERVER.into(), id.clone())
        .await
        .ok()
        .expect("probe");
    assert_eq!(out, "unreachable");
    let e = PrioWasm::probe_server("nope".into(), id)
        .await
        .err()
        .expect("bad server");
    assert_eq!(err_kind(e), "invalid_input");
    let e = PrioWasm::probe_server(SERVER.into(), "x".into())
        .await
        .err()
        .expect("bad id");
    assert_eq!(err_kind(e), "invalid_input");
}
