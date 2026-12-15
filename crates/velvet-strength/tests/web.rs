#![cfg(target_arch = "wasm32")]

use velvet_strength::strength;
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

fn err_kind(e: JsError) -> String {
    let v: JsValue = e.into();
    let msg = js_sys::Reflect::get(&v, &"message".into())
        .unwrap()
        .as_string()
        .unwrap();
    let j: serde_json::Value = serde_json::from_str(&msg).expect("error message is JSON");
    j["kind"].as_str().unwrap().to_string()
}

fn json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).expect("JSON")
}

/// The score of `password` as JSON (`JsError` has no `Debug`, so no `expect`).
fn score(password: &str, inputs: &str) -> serde_json::Value {
    match strength(password.into(), inputs.into()) {
        Ok(s) => json(&s),
        Err(_) => panic!("strength({password:?}) failed"),
    }
}

#[wasm_bindgen_test]
fn strength_scores() {
    let v = score("password1", "[]");
    assert!(v["score"].as_u64().unwrap() < 3, "{v}");
    assert!(v["warning"].is_string(), "{v}");
    let v = score("vX9#qL2!mZ7$wR4@tK8%", "[]");
    assert!(v["score"].as_u64().unwrap() >= 3, "{v}");
    // The inputs count against the password.
    let v = score(
        "rosalindfranklin",
        r#"["rosalind.franklin@example.test","rosalind.franklin"]"#,
    );
    assert!(v["score"].as_u64().unwrap() < 3, "{v}");
    let Err(e) = strength("x".into(), "nope".into()) else {
        panic!("bad inputs are refused");
    };
    assert_eq!(err_kind(e), "invalid_input");
}
