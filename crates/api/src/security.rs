//! Request-level hardening (Plan 8 H6).
//!
//! - [`layer`] (outermost, inside the request log):
//!   - **cross-site guard:** a state-changing request (any method but GET, HEAD and OPTIONS)
//!     under `/api/` is refused with `403 {"error":"cross_site"}` when the browser says it came
//!     from another site: a `Sec-Fetch-Site` other than `same-origin` or `none`, or, without
//!     that header, an `Origin` other than `APP_ORIGIN` (`Origin: null` included). This covers
//!     the body-less POSTs (preview start and exit, resend, sign-out) that a JSON content type
//!     cannot protect. A request with neither header is not from a browser (the web server's own
//!     server-side calls, scripts) and cannot carry a victim's cookies, so it passes.
//!     `/api/test/*` (debug builds only) is exempt.
//!   - **no-store:** every `/api/` response without a `Cache-Control` gets `no-store`, so no
//!     browser or proxy keeps personal data.
//! - [`json_strings`] (inside the request timeout): a JSON request body with a NUL or another
//!   C0 control character (other than tab, line feed and carriage return) in any string or key
//!   is refused with `422 {"error":"bad_characters"}` before any handler runs. Postgres cannot
//!   store NUL in text, which used to surface as a `500`.

use axum::{
    Json,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

use crate::AppState;

/// The largest JSON body read by [`json_strings`]; the same as axum's default `Json` limit, so
/// no route sees a different ceiling.
pub const JSON_BODY_LIMIT: usize = 2 * 1024 * 1024;

fn is_safe_method(m: &Method) -> bool {
    m == Method::GET || m == Method::HEAD || m == Method::OPTIONS
}

fn exempt(path: &str) -> bool {
    path.starts_with("/api/test/") || path == "/api/auth/google/callback"
}

fn same_origin(origin: &str, app_origin: &str) -> bool {
    origin
        .trim()
        .trim_end_matches('/')
        .eq_ignore_ascii_case(app_origin.trim().trim_end_matches('/'))
}

/// Whether the browser's own headers say this request came from another site.
pub fn is_cross_site(headers: &HeaderMap, app_origin: &str) -> bool {
    let header = |name: &str| headers.get(name).map(|v| v.to_str().unwrap_or("\u{0}"));
    match header("sec-fetch-site") {
        Some(site) => !matches!(site.trim(), "same-origin" | "none"),
        None => match header(header::ORIGIN.as_str()) {
            Some(origin) => !same_origin(origin, app_origin),
            None => false,
        },
    }
}

fn refuse(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({ "error": code }))).into_response()
}

/// The cross-site guard and the `no-store` default. See the module documentation.
pub async fn layer(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    if api
        && !is_safe_method(req.method())
        && !exempt(req.uri().path())
        && is_cross_site(req.headers(), &state.config.app_origin)
    {
        return with_no_store(refuse(StatusCode::FORBIDDEN, "cross_site"));
    }
    let res = next.run(req).await;
    if api { with_no_store(res) } else { res }
}

fn with_no_store(mut res: Response) -> Response {
    if !res.headers().contains_key(header::CACHE_CONTROL) {
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|m| {
            let m = m.trim().to_ascii_lowercase();
            m == "application/json" || (m.starts_with("application/") && m.ends_with("+json"))
        })
        .unwrap_or(false)
}

/// A character Postgres text or the app should never receive: NUL and the other C0 controls,
/// except tab, line feed and carriage return.
pub fn is_bad_char(c: char) -> bool {
    c < '\u{20}' && !matches!(c, '\t' | '\n' | '\r')
}

/// Whether any string or object key in `v` holds a [`is_bad_char`] character.
pub fn has_bad_strings(v: &Value) -> bool {
    match v {
        Value::String(s) => s.chars().any(is_bad_char),
        Value::Array(items) => items.iter().any(has_bad_strings),
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| k.chars().any(is_bad_char) || has_bad_strings(v)),
        _ => false,
    }
}

/// Refuse JSON bodies with control characters in any string. See the module documentation.
pub async fn json_strings(req: Request, next: Next) -> Response {
    if is_safe_method(req.method()) || !is_json(req.headers()) {
        return next.run(req).await;
    }
    let (parts, body) = req.into_parts();
    let Ok(bytes) = to_bytes(body, JSON_BODY_LIMIT).await else {
        return refuse(StatusCode::PAYLOAD_TOO_LARGE, "too_large");
    };
    // Malformed JSON is the handler's to answer (`400`), as before.
    if let Ok(value) = serde_json::from_slice::<Value>(&bytes)
        && has_bad_strings(&value)
    {
        return refuse(StatusCode::UNPROCESSABLE_ENTITY, "bad_characters");
    }
    next.run(Request::from_parts(parts, Body::from(bytes)))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_static(v));
        }
        h
    }

    const APP: &str = "https://portal.example.com";

    #[test]
    fn fetch_metadata_decides_first() {
        assert!(!is_cross_site(
            &headers(&[("sec-fetch-site", "same-origin")]),
            APP
        ));
        assert!(!is_cross_site(&headers(&[("sec-fetch-site", "none")]), APP));
        for site in ["same-site", "cross-site", "bogus"] {
            let mut h = headers(&[("origin", "https://portal.example.com")]);
            h.insert("sec-fetch-site", HeaderValue::from_str(site).unwrap());
            assert!(is_cross_site(&h, APP), "{site}");
        }
    }

    #[test]
    fn origin_decides_without_fetch_metadata() {
        assert!(!is_cross_site(
            &headers(&[("origin", "https://Portal.example.com/")]),
            APP
        ));
        assert!(is_cross_site(
            &headers(&[("origin", "https://evil.example")]),
            APP
        ));
        assert!(is_cross_site(&headers(&[("origin", "null")]), APP));
        assert!(!is_cross_site(&HeaderMap::new(), APP));
    }

    #[test]
    fn control_characters_anywhere() {
        assert!(has_bad_strings(&json!({"a": "x\u{0}y"})));
        assert!(has_bad_strings(&json!({"a": ["ok", {"b": "\u{1b}"}]})));
        assert!(has_bad_strings(&json!({"k\u{0}": 1})));
        assert!(!has_bad_strings(
            &json!({"a": "line\nnext\ttab\r\n", "n": 1, "z": null})
        ));
    }
}
