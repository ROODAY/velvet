#![cfg(target_arch = "wasm32")]

use std::cell::Cell;
use std::rc::Rc;
use velvet_wasm::VelvetWasm;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

const TODAY: &str = "2026-12-03";
/// Noon on that day in Los Angeles.
const NOW: f64 = 1_796_328_000_000.0;
const SERVER: &str = "http://127.0.0.1:1";

fn db() -> String {
    format!("velvet-wasm-test-{}", js_sys::Math::random())
}

async fn open(name: &str) -> VelvetWasm {
    VelvetWasm::open(name.to_string(), "America/Los_Angeles".into())
        .await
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
    let out = p.exec(add("buy milk")).await.expect("exec");
    assert!(out.contains("Task"), "{out}");
    let v = p
        .list_view("\"MyTasks\"".into(), TODAY.into(), NOW)
        .expect("view");
    assert!(v.contains("buy milk"), "{v}");
    let id = serde_json::from_str::<serde_json::Value>(&out).unwrap()["Task"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        p.task(id, TODAY.into(), NOW)
            .expect("task")
            .contains("buy milk")
    );
    assert_eq!(
        p.task(
            "00000000-0000-0000-0000-000000000000".into(),
            TODAY.into(),
            NOW
        )
        .expect("task"),
        "null"
    );
}

#[wasm_bindgen_test]
async fn errors_are_json_with_kind() {
    let p = open(&db()).await;
    let e = p.exec(add("")).await.expect_err("empty title fails");
    assert_eq!(err_kind(e), "invalid_input");
    let e = p
        .lists("not-a-date".into(), NOW)
        .expect_err("bad date fails");
    assert_eq!(err_kind(e), "invalid_input");
    let Err(e) = VelvetWasm::open(db(), "Not/AZone".into()).await else {
        panic!("bad tz");
    };
    assert_eq!(err_kind(e), "invalid_input");
}

#[wasm_bindgen_test]
async fn on_change_fires() {
    let p = open(&db()).await;
    let seen = Rc::new(Cell::new(0u32));
    let s = seen.clone();
    let cb = Closure::<dyn Fn(f64)>::new(move |_rev| s.set(s.get() + 1));
    p.on_change(cb.as_ref().unchecked_ref::<js_sys::Function>().clone());
    p.exec(add("a")).await.expect("exec");
    sleep(50).await;
    assert!(seen.get() >= 1);
    // Replacing the callback stops the old one.
    let before = seen.get();
    let s2 = Rc::new(Cell::new(0u32));
    let s2c = s2.clone();
    let cb2 = Closure::<dyn Fn(f64)>::new(move |_rev| s2c.set(s2c.get() + 1));
    p.on_change(cb2.as_ref().unchecked_ref::<js_sys::Function>().clone());
    p.exec(add("b")).await.expect("exec");
    sleep(50).await;
    assert_eq!(seen.get(), before);
    assert!(s2.get() >= 1);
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
    p.exec(add("one")).await.expect("exec");
    sleep(50).await;
    p.exec(add("two")).await.expect("exec");
    sleep(50).await;
    assert!(calls.get() >= 2, "{}", calls.get());
    drop(cb);
}

#[wasm_bindgen_test]
async fn reopen_persists() {
    let name = db();
    {
        let p = open(&name).await;
        p.exec(add("persist me")).await.expect("exec");
    }
    sleep(50).await;
    let p = open(&name).await;
    let v = p
        .list_view("\"MyTasks\"".into(), TODAY.into(), NOW)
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
    let out = p.exec(cmd).await.expect("exec");
    let id = serde_json::from_str::<serde_json::Value>(&out).unwrap()["Task"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        p.task(id.clone(), TODAY.into(), NOW)
            .ok()
            .unwrap()
            .contains("2026-12-05")
    );
    let patch = serde_json::json!({"UpdateTask": {"id": id, "patch": {"when": null}}}).to_string();
    p.exec(patch).await.expect("patch");
    let t: serde_json::Value =
        serde_json::from_str(&p.task(id, TODAY.into(), NOW).ok().unwrap()).unwrap();
    assert!(t["when"].is_null(), "{t}");
    assert_eq!(t["title"], "dated");
}

#[wasm_bindgen_test]
fn check_repeat_applies_the_save_rules() {
    let rule = r#"{"freq":"Daily","interval":1,"weekdays":[],"monthly":null,"end":"Never"}"#;
    let when = r#"{"AllDay":"2026-12-03"}"#;
    assert!(VelvetWasm::check_repeat(rule.into(), when.into(), None).is_ok());
    // A deadline, or no date, makes the core refuse.
    assert!(VelvetWasm::check_repeat(rule.into(), when.into(), Some("2026-12-04".into())).is_err());
    assert!(VelvetWasm::check_repeat(rule.into(), "null".into(), None).is_err());
}

#[wasm_bindgen_test]
fn normalize_server_trims_and_validates() {
    assert_eq!(
        VelvetWasm::normalize_server(" https://a.b/ ".into()).expect("valid"),
        "https://a.b"
    );
    let e = VelvetWasm::normalize_server("nope".into()).expect_err("invalid");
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
    let raw = VelvetWasm::new_key();
    assert_eq!(raw.len(), 43, "{raw}");
    let words = VelvetWasm::key_words(raw.clone()).expect("words");
    assert_eq!(words.split(' ').count(), 24, "{words}");

    // 24 words with capitals, commas and a newline.
    let list: Vec<&str> = words.split(' ').collect();
    let messy = format!(
        "{},\n{}",
        list[..12].join(", ").to_uppercase(),
        list[12..].join(" ")
    );
    let v = json(&VelvetWasm::parse_key(messy).expect("words parse"));
    assert_eq!(v, serde_json::json!({"key": raw}));

    // The raw key with a trailing `=`.
    let v = json(&VelvetWasm::parse_key(format!("{raw}=")).expect("raw parses"));
    assert_eq!(v, serde_json::json!({"key": raw}));

    // A pairing code is refused, and the message says why.
    let e = VelvetWasm::parse_key(format!("velvettasks://pair?server=x&grant=g&key={raw}"))
        .expect_err("pair code refused");
    let msg = err_message(e);
    assert!(msg.contains("pairing code"), "{msg}");
    assert!(!msg.contains(&raw), "{msg}");

    let e = VelvetWasm::key_words("garbage".into()).expect_err("bad raw");
    assert_eq!(err_kind(e), "invalid_input");
}

#[wasm_bindgen_test]
fn pair_code_round_trip() {
    let raw = VelvetWasm::new_key();
    let server = "https://tasks.example.com/sync";
    let link = VelvetWasm::pair_link(server.into(), "grant_1".into(), raw.clone()).expect("link");
    assert!(link.starts_with("velvettasks://pair?"), "{link}");
    let v = json(&VelvetWasm::parse_pair_code(link.clone()).expect("parse"));
    assert_eq!(
        v,
        serde_json::json!({"kind": "pair", "server": server, "grant": "grant_1", "key": raw})
    );
    // Upper case scheme and kind are accepted.
    let upper = link.replacen("velvettasks://pair", "VELVETTASKS://PAIR", 1);
    let v = json(&VelvetWasm::parse_pair_code(upper).expect("upper"));
    assert_eq!(v["kind"], "pair");

    // Any other kind of link is an invalid code.
    let join = "velvettasks://join?server=https%3A%2F%2Fold.example.com&key=x".to_string();
    let e = VelvetWasm::parse_pair_code(join.clone()).expect_err("join");
    assert_eq!(err_kind(e), "invalid_input");
    let e = VelvetWasm::parse_pair_code(join).expect_err("join");
    assert_eq!(err_message(e), "invalid pairing code: unknown kind of link");

    let e = VelvetWasm::parse_pair_code("nope".into()).expect_err("bad");
    assert_eq!(err_kind(e), "invalid_input");
    let e = VelvetWasm::pair_link("nope".into(), "g".into(), raw).expect_err("bad server");
    assert_eq!(err_kind(e), "invalid_input");
}

#[wasm_bindgen_test]
fn taskwarrior_settings_are_the_cores() {
    let key = VelvetWasm::new_key();
    let token = "t0kAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let v = json(
        &VelvetWasm::taskwarrior_settings(
            "https://x.test/sync".into(),
            token.into(),
            "c1".into(),
            key.clone(),
        )
        .expect("settings"),
    );
    assert_eq!(
        v,
        serde_json::json!({
            "server_url": format!("https://x.test/sync/s/{token}/"),
            "client_id": "c1",
            "encryption_secret": key,
        })
    );
    let e = VelvetWasm::taskwarrior_settings(
        "https://x.test/sync".into(),
        "short".into(),
        "c1".into(),
        key,
    )
    .expect_err("bad token");
    assert_eq!(err_kind(e), "invalid_input");
}

fn session_cfg(token: &str) -> String {
    serde_json::json!({
        "server": SERVER,
        "token": token,
        "client_id": "6f1c2d3e-4b5a-4c6d-8e7f-0123456789ab",
        "key": VelvetWasm::new_key(),
        "key_format": 2,
    })
    .to_string()
}

#[wasm_bindgen_test]
async fn join_surfaces_validate_inputs() {
    let p = open(&db()).await;
    let cfg = || session_cfg(&"t".repeat(43));
    let e = p
        .check_join_session(cfg(), Some("not-a-uuid".into()))
        .await
        .expect_err("bad uuid");
    assert_eq!(err_kind(e), "invalid_input");
    let e = p
        .join_session(cfg(), None, Some("Replace".into()))
        .await
        .expect_err("bad mode");
    assert_eq!(err_kind(e), "invalid_input");
    let bad_server = cfg().replace(SERVER, "ftp://x");
    let e = p
        .sync_session(bad_server.clone())
        .await
        .expect_err("bad server");
    assert_eq!(err_kind(e), "invalid_input");
    let e = p.upload_session(bad_server).await.expect_err("bad server");
    assert_eq!(err_kind(e), "invalid_input");
}

#[wasm_bindgen_test]
async fn session_config_rejects_a_bad_token() {
    let p = open(&db()).await;
    let bad = "not-a-token-secret";
    let e = p
        .sync_session(session_cfg(bad))
        .await
        .expect_err("bad token");
    let v: JsValue = e.into();
    let msg = js_sys::Reflect::get(&v, &"message".into())
        .unwrap()
        .as_string()
        .unwrap();
    assert_eq!(json(&msg)["kind"], "invalid_input");
    assert!(!msg.contains(bad), "{msg}");
    let e = VelvetWasm::probe_session(session_cfg(bad))
        .await
        .expect_err("bad token");
    assert_eq!(err_kind(e), "invalid_input");
    // Malformed JSON, or a field of the wrong type, names no value.
    let secret_key = "k".repeat(43);
    let cfg = serde_json::json!({
        "server": SERVER, "token": "t".repeat(43), "client_id": "x",
        "key": secret_key, "key_format": "two",
    })
    .to_string();
    let e = p.check_join_session(cfg, None).await.expect_err("bad cfg");
    let msg = err_message(e);
    assert!(!msg.contains(&secret_key) && !msg.contains("two"), "{msg}");
    // A good config gets as far as the network (nothing listens there).
    let good = session_cfg(&"t".repeat(43));
    let out = VelvetWasm::probe_session(good).await.expect("probe");
    assert_eq!(out, "unreachable");
}

/// Every expiry form gets past parsing: the call then fails on the token,
/// which is checked after the expiry and before any request.
#[wasm_bindgen_test]
async fn create_token_parses_the_expiry_forms() {
    let call = |expiry: &str| {
        VelvetWasm::create_token(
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
        let e = call(expiry).await.expect_err("bad token");
        let msg = err_message(e);
        assert!(msg.contains("session token"), "{expiry}: {msg}");
    }
    for bogus in [r#"{"bogus":1}"#, r#""forever""#, r#"{"days":"x"}"#] {
        let e = call(bogus).await.expect_err("bad expiry");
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
        let v: JsValue = call(bad).await.expect_err("bad date").into();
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

#[wasm_bindgen_test]
async fn tags_are_listed_and_renamed() {
    assert_eq!(
        VelvetWasm::check_tag(" #errand".into()).ok().unwrap(),
        "errand"
    );
    let refused = VelvetWasm::check_tag("two words".into()).err().unwrap();
    assert_eq!(err_kind(refused), "invalid_input");

    let p = open(&db()).await;
    let task = serde_json::json!({"AddTask": {
        "list": "MyTasks", "parent": null, "title": "buy milk", "details": "",
        "when": null, "deadline": null, "starred": false, "repeat": null,
        "priority": "H", "tags": ["errand", "shop"]
    }})
    .to_string();
    p.exec(task).await.expect("add");
    let rename = |merge: bool| {
        serde_json::json!({"RenameTag": {"tag": "errand", "name": "shop", "merge": merge}})
            .to_string()
    };
    let refused = p.exec(rename(false)).await.err().unwrap();
    assert_eq!(err_kind(refused), "duplicate_tag_name");
    p.exec(rename(true)).await.expect("merge");
    let tags: serde_json::Value = serde_json::from_str(&p.tags().ok().unwrap()).unwrap();
    let want = serde_json::json!([{"name": "shop", "open_count": 1, "total_count": 1}]);
    assert_eq!(tags, want);
}
