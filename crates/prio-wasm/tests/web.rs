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

fn json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).expect("JSON")
}

fn err_message(e: JsError) -> String {
    let v: JsValue = e.into();
    let msg = js_sys::Reflect::get(&v, &"message".into())
        .unwrap()
        .as_string()
        .unwrap();
    json(&msg)["message"].as_str().unwrap().to_string()
}

#[wasm_bindgen_test]
fn parse_key_forms() {
    let raw = PrioWasm::new_key();
    assert_eq!(raw.len(), 43, "{raw}");
    let words = PrioWasm::key_words(raw.clone()).ok().expect("words");
    assert_eq!(words.split(' ').count(), 24, "{words}");

    // 24 words with capitals, commas and a newline.
    let list: Vec<&str> = words.split(' ').collect();
    let messy = format!(
        "{},\n{}",
        list[..12].join(", ").to_uppercase(),
        list[12..].join(" ")
    );
    let v = json(&PrioWasm::parse_key(messy).ok().expect("words parse"));
    assert_eq!(v["key"], raw.as_str());
    assert!(v["legacy_client_id"].is_null(), "{v}");

    // The raw key with a trailing `=`.
    let v = json(
        &PrioWasm::parse_key(format!("{raw}="))
            .ok()
            .expect("raw parses"),
    );
    assert_eq!(v["key"], raw.as_str());

    // A `prio1:` key gives its client id.
    let legacy = PrioWasm::generate_key("https://sync.example.com".into());
    let id = PrioWasm::key_client_id(legacy.clone()).ok().expect("id");
    let v = json(&PrioWasm::parse_key(legacy).ok().expect("prio1 parses"));
    assert_eq!(v["legacy_client_id"], id.as_str());
    assert_eq!(v["key"].as_str().unwrap().len(), 43);

    // A pairing code is refused, and the message says why.
    let e = PrioWasm::parse_key(format!("prio://pair?server=x&grant=g&key={raw}"))
        .err()
        .expect("pair code refused");
    let msg = err_message(e);
    assert!(msg.contains("pairing code"), "{msg}");
    assert!(!msg.contains(&raw), "{msg}");

    let e = PrioWasm::key_words("garbage".into())
        .err()
        .expect("bad raw");
    assert_eq!(err_kind(e), "invalid_input");
}

#[wasm_bindgen_test]
fn pair_code_round_trip() {
    let raw = PrioWasm::new_key();
    let server = "https://tasks.example.com/sync";
    let link = PrioWasm::pair_link(server.into(), "grant_1".into(), raw.clone())
        .ok()
        .expect("link");
    assert!(link.starts_with("prio://pair?"), "{link}");
    let v = json(&PrioWasm::parse_pair_code(link.clone()).ok().expect("parse"));
    assert_eq!(
        v,
        serde_json::json!({"kind": "pair", "server": server, "grant": "grant_1", "key": raw})
    );
    // Upper case scheme and kind are accepted.
    let upper = link.replacen("prio://pair", "PRIO://PAIR", 1);
    let v = json(&PrioWasm::parse_pair_code(upper).ok().expect("upper"));
    assert_eq!(v["kind"], "pair");

    // A legacy join link gives the account's client id and the raw key.
    let legacy = PrioWasm::generate_key("https://old.example.com".into());
    let id = PrioWasm::key_client_id(legacy.clone()).ok().expect("id");
    let raw_legacy = json(&PrioWasm::parse_key(legacy.clone()).ok().unwrap())["key"].clone();
    let v = json(
        &PrioWasm::parse_pair_code(format!("prio://join?key={legacy}"))
            .ok()
            .expect("join"),
    );
    assert_eq!(
        v,
        serde_json::json!({"kind": "join", "server": null, "key": raw_legacy, "client_id": id})
    );

    let e = PrioWasm::parse_pair_code("nope".into()).err().expect("bad");
    assert_eq!(err_kind(e), "invalid_input");
    let e = PrioWasm::pair_link("nope".into(), "g".into(), raw)
        .err()
        .expect("bad server");
    assert_eq!(err_kind(e), "invalid_input");
}

#[wasm_bindgen_test]
fn strength_scores() {
    let v = json(
        &PrioWasm::strength("password1".into(), "[]".into())
            .ok()
            .expect("weak"),
    );
    assert!(v["score"].as_u64().unwrap() < 3, "{v}");
    assert!(v["warning"].is_string(), "{v}");
    let v = json(
        &PrioWasm::strength("vX9#qL2!mZ7$wR4@tK8%".into(), "[]".into())
            .ok()
            .expect("strong"),
    );
    assert!(v["score"].as_u64().unwrap() >= 3, "{v}");
    // The inputs count against the password.
    let inputs = r#"["rosalind.franklin@example.test","rosalind.franklin"]"#;
    let v = json(
        &PrioWasm::strength("rosalindfranklin".into(), inputs.into())
            .ok()
            .unwrap(),
    );
    assert!(v["score"].as_u64().unwrap() < 3, "{v}");
    let e = PrioWasm::strength("x".into(), "nope".into())
        .err()
        .expect("bad inputs");
    assert_eq!(err_kind(e), "invalid_input");
}

fn session_cfg(token: &str) -> String {
    serde_json::json!({
        "server": SERVER,
        "token": token,
        "client_id": "6f1c2d3e-4b5a-4c6d-8e7f-0123456789ab",
        "key": PrioWasm::new_key(),
        "key_format": 2,
    })
    .to_string()
}

#[wasm_bindgen_test]
async fn session_config_rejects_a_bad_token() {
    let p = open(&db()).await;
    let bad = "not-a-token-secret";
    let e = p
        .sync_session(session_cfg(bad))
        .await
        .err()
        .expect("bad token");
    let v: JsValue = e.into();
    let msg = js_sys::Reflect::get(&v, &"message".into())
        .unwrap()
        .as_string()
        .unwrap();
    assert_eq!(json(&msg)["kind"], "invalid_input");
    assert!(!msg.contains(bad), "{msg}");
    let e = PrioWasm::probe_session(session_cfg(bad))
        .await
        .err()
        .expect("bad token");
    assert_eq!(err_kind(e), "invalid_input");
    // Malformed JSON, or a field of the wrong type, names no value.
    let secret_key = "k".repeat(43);
    let cfg = serde_json::json!({
        "server": SERVER, "token": "t".repeat(43), "client_id": "x",
        "key": secret_key, "key_format": "two",
    })
    .to_string();
    let e = p
        .check_join_session(cfg, None)
        .await
        .err()
        .expect("bad cfg");
    let msg = err_message(e);
    assert!(!msg.contains(&secret_key) && !msg.contains("two"), "{msg}");
    // A good config gets as far as the network (nothing listens there).
    let good = session_cfg(&"t".repeat(43));
    let out = PrioWasm::probe_session(good).await.ok().expect("probe");
    assert_eq!(out, "unreachable");
}

/// Every expiry form gets past parsing: the call then fails on the token,
/// which is checked after the expiry and before any request.
#[wasm_bindgen_test]
async fn create_token_parses_the_expiry_forms() {
    let call = |expiry: &str| {
        PrioWasm::create_token(
            SERVER.into(),
            "not-a-token".into(),
            "agent".into(),
            r#"["sync"]"#.into(),
            expiry.into(),
        )
    };
    for expiry in [
        r#""never""#,
        r#"{"days":30}"#,
        r#"{"at_ms":1900000000000}"#,
        r#"{"date":"2999-01-31","tz":"America/Los_Angeles"}"#,
    ] {
        let e = call(expiry).await.err().expect("bad token");
        let msg = err_message(e);
        assert!(msg.contains("session token"), "{expiry}: {msg}");
    }
    for bogus in [r#"{"bogus":1}"#, r#""forever""#, r#"{"days":"x"}"#] {
        let e = call(bogus).await.err().expect("bad expiry");
        let v: JsValue = e.into();
        let msg = js_sys::Reflect::get(&v, &"message".into())
            .unwrap()
            .as_string()
            .unwrap();
        assert_eq!(json(&msg)["kind"], "invalid_input", "{bogus}");
        assert!(
            json(&msg)["message"].as_str().unwrap().contains("expiry"),
            "{bogus}: {msg}"
        );
    }
    // A date: a bad zone, a past day and a bad date are refused before the token is read.
    for (bad, says) in [
        (
            r#"{"date":"2999-01-31","tz":"Mars/Olympus"}"#,
            "unknown time zone",
        ),
        (r#"{"date":"2000-01-31","tz":"UTC"}"#, "before today"),
        (r#"{"date":"31/01/2999","tz":"UTC"}"#, "YYYY-MM-DD"),
    ] {
        let v: JsValue = call(bad).await.err().expect("bad date").into();
        let msg = js_sys::Reflect::get(&v, &"message".into())
            .unwrap()
            .as_string()
            .unwrap();
        assert_eq!(json(&msg)["kind"], "invalid_input", "{bad}");
        assert!(
            json(&msg)["message"].as_str().unwrap().contains(says),
            "{bad}: {msg}"
        );
    }
}
