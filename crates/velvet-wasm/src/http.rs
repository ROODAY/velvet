//! [`FetchHttp`]: the account API's transport over the worker's `fetch`.

use std::future::Future;
use std::pin::Pin;
use velvet_core::VelvetError;
use velvet_core::account::{Http, HttpRequest, HttpResponse};
use velvet_core::sync::redact;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortSignal, Headers, Request, RequestCache, RequestInit, RequestRedirect, Response,
};

/// [`Http`] over the global `fetch` of the worker this runs in (a
/// SharedWorker or a DedicatedWorker). Redirects aren't followed: a redirect
/// is an `opaqueredirect` response, whose status is 0, so the core reports
/// `http_0`. Nothing is cached. A request with no full answer within
/// [`TIMEOUT_SECS`] (the native client's total timeout) is aborted.
#[derive(Debug, Clone, Copy, Default)]
pub struct FetchHttp;

/// How long a request may take, body included, before it is aborted.
const TIMEOUT_SECS: u32 = 60;

/// A failure to get an answer, with every session URL redacted.
fn unreachable(e: JsValue) -> VelvetError {
    // `AbortSignal.timeout` rejects with a DOMException named "TimeoutError".
    let name = js_sys::Reflect::get(&e, &"name".into())
        .ok()
        .and_then(|n| n.as_string());
    if name.as_deref() == Some("TimeoutError") {
        return VelvetError::SyncUnreachable(format!(
            "the server didn't answer within {TIMEOUT_SECS} seconds"
        ));
    }
    let msg = e
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| e.as_string())
        .unwrap_or_else(|| "the request failed".to_string());
    VelvetError::SyncUnreachable(redact(&msg))
}

async fn fetch(req: HttpRequest) -> Result<HttpResponse, VelvetError> {
    let init = RequestInit::new();
    init.set_method(req.method);
    init.set_redirect(RequestRedirect::Manual);
    init.set_cache(RequestCache::NoStore);
    // The signal also aborts reading the body.
    init.set_signal(Some(&AbortSignal::timeout_with_u32(TIMEOUT_SECS * 1000)));
    let headers = Headers::new().map_err(unreachable)?;
    if let Some(token) = &req.bearer {
        headers
            .set("Authorization", &format!("Bearer {token}"))
            .map_err(unreachable)?;
    }
    if let Some(body) = &req.body {
        headers
            .set("Content-Type", "application/json")
            .map_err(unreachable)?;
        init.set_body(&js_sys::Uint8Array::from(body.as_slice()));
    }
    init.set_headers_headers(&headers);
    let request = Request::new_with_str_and_init(&req.url, &init).map_err(unreachable)?;
    // `fetch` is looked up on the global by name, so this also runs on a
    // page's `window` (the wasm tests), though velvet-wasm runs in a worker.
    let global: web_sys::WorkerGlobalScope = js_sys::global().unchecked_into();
    let resp: Response = JsFuture::from(global.fetch_with_request(&request))
        .await
        .map_err(unreachable)?
        .unchecked_into();
    let retry_after = resp
        .headers()
        .get("Retry-After")
        .ok()
        .flatten()
        .and_then(|v| v.trim().parse().ok());
    let buf = JsFuture::from(resp.array_buffer().map_err(unreachable)?)
        .await
        .map_err(unreachable)?;
    Ok(HttpResponse {
        status: resp.status(),
        body: js_sys::Uint8Array::new(&buf).to_vec(),
        retry_after,
    })
}

// `Http` is an `#[async_trait(?Send)]` trait; this is that macro's expansion,
// written out so velvet-wasm needs no `async-trait` dependency.
impl Http for FetchHttp {
    fn call<'life0, 'async_trait>(
        &'life0 self,
        req: HttpRequest,
    ) -> Pin<Box<dyn Future<Output = velvet_core::Result<HttpResponse>> + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(fetch(req))
    }
}
