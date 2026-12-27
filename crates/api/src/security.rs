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
//!     `/api/test/*` (debug builds only) is exempt, and so are Plan 7's provider posts
//!     ([`provider_post`]: webhooks by signature, one-click unsubscribe by token).
//!   - **exports by GET** (gate S-5): the CSV history export and the personal-data export are
//!     GETs that write the audit log (and spend an allowance), so they are refused the same way
//!     when `Sec-Fetch-Site` is `cross-site` or `same-site` ([`is_writing_get`]). A link or
//!     image on another site cannot start one with the victim's cookies.
//!   - **no-store:** every `/api/` response without a `Cache-Control` gets `no-store`, so no
//!     browser or proxy keeps personal data.
//! - [`json_strings`] (inside the request timeout): a JSON request body with a NUL or another
//!   C0 control character (other than tab, line feed and carriage return) in any string or key
//!   is refused with `422 {"error":"bad_characters"}` before any handler runs. Postgres cannot
//!   store NUL in text, which used to surface as a `500`. The same answer, for every method,
//!   when the percent-decoded path or query holds any C0 control character (gate S-6): no
//!   path or filter value needs one.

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
    path.starts_with("/api/test/") || path == "/api/auth/google/callback" || provider_post(path)
}

/// Plan 7's endpoints that providers and mail programs post to: the SES (SNS) and WhatsApp
/// webhooks, checked by signature, and one-click unsubscribe (RFC 8058), checked by its token;
/// and Apollo's numbers (15 Dec 2026), checked by the single-use token in the address.
/// None reads a cookie, so the cross-site guard protects nothing there, and a webmail page or
/// a provider cannot change its headers or body: they skip the guard and the JSON-string check
/// (the webhook strips control characters from what it keeps, `notify::webhooks::meta`).
pub fn provider_post(path: &str) -> bool {
    path.starts_with("/api/hooks/")
        || path == "/api/notify/unsubscribe"
        || path.starts_with("/api/sales/apollo/numbers/")
}

/// A GET that writes (an audit entry, an allowance): the CSV history export and the
/// personal-data export (gate S-5), and the three sales CSV exports, which audit every download
/// (round 4, 9.5). A HEAD runs the same handler (axum answers it from the GET route and drops
/// the body), so it writes too and gets the same guard (round 5, 9.3). An Apollo list's preview
/// remembers each ask, and fails a reading whose job died (round 6, 5.5).
pub fn is_writing_get(method: &Method, path: &str) -> bool {
    (method == Method::GET || method == Method::HEAD)
        && ((path.starts_with("/api/projects/") && path.ends_with("/history/export.csv"))
            || (path.starts_with("/api/admin/people/") && path.ends_with("/data-export"))
            || is_import_preview(path)
            || matches!(
                path,
                "/api/sales/people/export"
                    | "/api/sales/companies/export"
                    | "/api/sales/numbers.csv"
            ))
}

/// `/api/sales/imports/{token}/preview`: one segment between the two.
fn is_import_preview(path: &str) -> bool {
    path.strip_prefix("/api/sales/imports/")
        .and_then(|rest| rest.strip_suffix("/preview"))
        .is_some_and(|token| !token.is_empty() && !token.contains('/'))
}

/// Whether `Sec-Fetch-Site` says another site (or a sibling subdomain) started the request.
fn fetched_from_another_site(headers: &HeaderMap) -> bool {
    headers
        .get("sec-fetch-site")
        .map(|v| {
            matches!(
                v.to_str().map(str::trim),
                Ok("cross-site" | "same-site") | Err(_)
            )
        })
        .unwrap_or(false)
}

/// Whether the percent-decoded `text` (a path or a query) holds a C0 control character.
pub fn decodes_to_control(text: &str) -> bool {
    let b = text.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let mut i = 0;
    while i < b.len() {
        let byte = if b[i] == b'%' && i + 2 < b.len() {
            match (hex(b[i + 1]), hex(b[i + 2])) {
                (Some(h), Some(l)) => {
                    i += 2;
                    (h * 16 + l) as u8
                }
                _ => b[i],
            }
        } else {
            b[i]
        };
        if byte < 0x20 {
            return true;
        }
        i += 1;
    }
    false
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
    if is_writing_get(req.method(), req.uri().path()) && fetched_from_another_site(req.headers()) {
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

/// Every error of the API is JSON (PERM-6, FUZZ-6): the extractors of axum (`Query`, `Path`,
/// `Json` without the handler's own mapping) answer plain text, which the web client cannot read
/// as an error code. A plain-text `4xx` becomes `400 {"error":"invalid_request"}` (naming the
/// field when serde does); `401`, `403`, `404`, `405`, `408`, `413`, `415` and `429` keep their
/// status (XSEC-13), each with its code, and their headers (`Allow`, `Retry-After`).
pub async fn json_errors(req: Request, next: Next) -> Response {
    let res = next.run(req).await;
    let status = res.status();
    let plain = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/plain"));
    if !plain || !(status.is_client_error()) {
        return res;
    }
    let (parts, body) = res.into_parts();
    let text = to_bytes(body, 8 * 1024)
        .await
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let code = match status {
        StatusCode::UNAUTHORIZED => "signed_out",
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::NOT_FOUND => "not_found",
        StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
        StatusCode::REQUEST_TIMEOUT => "timeout",
        StatusCode::PAYLOAD_TOO_LARGE => "too_large",
        StatusCode::UNSUPPORTED_MEDIA_TYPE => "unsupported_media_type",
        StatusCode::TOO_MANY_REQUESTS => "rate_limited",
        _ => {
            return crate::error::ApiError::from_serde_message(&text).into_response();
        }
    };
    let mut out = refuse(status, code);
    for (name, value) in &parts.headers {
        if *name != header::CONTENT_TYPE && *name != header::CONTENT_LENGTH {
            out.headers_mut().append(name.clone(), value.clone());
        }
    }
    out
}

/// Refuse JSON bodies with control characters in any string. See the module documentation.
pub async fn json_strings(req: Request, next: Next) -> Response {
    if decodes_to_control(req.uri().path()) || req.uri().query().is_some_and(decodes_to_control) {
        return refuse(StatusCode::UNPROCESSABLE_ENTITY, "bad_characters");
    }
    if is_safe_method(req.method()) || !is_json(req.headers()) || provider_post(req.uri().path()) {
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
    fn decoded_controls_in_path_or_query() {
        for bad in ["/a%00b", "x=%1b", "%0A", "%09", "a%1F", "%00"] {
            assert!(decodes_to_control(bad), "{bad}");
        }
        for ok in [
            "/api/me",
            "x=a%20b%2Fc",
            "%",
            "%2",
            "%zz",
            "100%",
            "%7F",
            "a+b",
        ] {
            assert!(!decodes_to_control(ok), "{ok}");
        }
    }

    #[test]
    fn writing_gets() {
        assert!(is_writing_get(
            &Method::GET,
            "/api/projects/x/history/export.csv"
        ));
        assert!(is_writing_get(
            &Method::GET,
            "/api/admin/people/x/data-export"
        ));
        for sales in [
            "/api/sales/people/export",
            "/api/sales/companies/export",
            "/api/sales/numbers.csv",
        ] {
            assert!(is_writing_get(&Method::GET, sales), "{sales}");
        }
        assert!(!is_writing_get(&Method::GET, "/api/sales/people"));
        assert!(!is_writing_get(&Method::GET, "/api/projects/x/history"));
        // Round 6, 5.5: an Apollo list's preview remembers the ask.
        assert!(is_writing_get(
            &Method::GET,
            "/api/sales/imports/0190a0b1-0000-7000-8000-000000000000/preview"
        ));
        assert!(is_writing_get(
            &Method::HEAD,
            "/api/sales/imports/t9/preview"
        ));
        assert!(!is_writing_get(&Method::GET, "/api/sales/imports//preview"));
        assert!(!is_writing_get(
            &Method::GET,
            "/api/sales/imports/a/b/preview"
        ));
        assert!(!is_writing_get(&Method::GET, "/api/sales/imports/t9"));
        assert!(is_writing_get(
            &Method::HEAD,
            "/api/admin/people/x/data-export"
        ));
        assert!(is_writing_get(&Method::HEAD, "/api/sales/numbers.csv"));
        assert!(!is_writing_get(&Method::HEAD, "/api/sales/people"));
        assert!(!is_writing_get(
            &Method::OPTIONS,
            "/api/sales/people/export"
        ));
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

    /// XSEC-13: a plain-text refusal keeps its status and headers; only the rest is a bad request.
    #[tokio::test]
    async fn plain_text_refusals_keep_their_status() {
        use tower::ServiceExt;
        for (status, want, code) in [
            (401, 401, "signed_out"),
            (403, 403, "forbidden"),
            (404, 404, "not_found"),
            (405, 405, "method_not_allowed"),
            (408, 408, "timeout"),
            (413, 413, "too_large"),
            (415, 415, "unsupported_media_type"),
            (429, 429, "rate_limited"),
            (422, 400, "invalid_request"),
        ] {
            let app = axum::Router::new()
                .route(
                    "/",
                    axum::routing::get(move || async move {
                        let status = StatusCode::from_u16(status).unwrap();
                        (status, [(header::RETRY_AFTER, "7")], "plain words")
                    }),
                )
                .layer(axum::middleware::from_fn(json_errors));
            let req = Request::get("/").body(axum::body::Body::empty()).unwrap();
            let res = app.oneshot(req).await.unwrap();
            assert_eq!(res.status().as_u16(), want, "{status}");
            if want == status {
                assert_eq!(res.headers()[header::RETRY_AFTER], "7");
            }
            let body = to_bytes(res.into_body(), 1024).await.unwrap();
            let v: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(v["error"], code);
        }
    }
}
