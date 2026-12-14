//! The password strength meter for the web app: velvet-core's
//! `strength::check` (zxcvbn), in its own wasm module so it loads only when a
//! password screen asks for a score. Errors are thrown as `JsError` whose
//! message is `{"kind", "message"}`, as velvet-wasm's are.
#![cfg(target_arch = "wasm32")]

use velvet_core::VelvetError;
use wasm_bindgen::prelude::*;

/// `Strength` JSON of `password`; `inputs_json` is a string array of words
/// it shouldn't lean on (the email and its local part).
#[wasm_bindgen]
pub fn strength(password: String, inputs_json: String) -> Result<String, JsError> {
    let inputs: Vec<String> = serde_json::from_str(&inputs_json).map_err(|e| {
        js_err(VelvetError::InvalidInput(format!(
            "bad strength inputs: {e}"
        )))
    })?;
    let inputs: Vec<&str> = inputs.iter().map(String::as_str).collect();
    serde_json::to_string(&velvet_core::strength::check(&password, &inputs))
        .map_err(|e| js_err(VelvetError::Corrupt(e.to_string())))
}

fn js_err(e: VelvetError) -> JsError {
    JsError::new(&serde_json::json!({"kind": e.kind(), "message": e.to_string()}).to_string())
}
