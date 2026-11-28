//! Minimal cookie reading and `Set-Cookie` construction.
//!
//! Every cookie this API sets is `HttpOnly; SameSite=Lax`, and `Secure` iff `APP_ORIGIN` is
//! https (ruling R10).

use axum::http::{HeaderMap, HeaderValue, header};

use crate::error::ApiError;

/// The value of cookie `name` from the request's `Cookie` headers (first match).
pub fn get(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            (k.trim() == name).then(|| v.trim().to_string())
        })
}

/// A `Set-Cookie` value. `max_age_secs = 0` clears the cookie.
pub fn set(
    name: &str,
    value: &str,
    path: &str,
    max_age_secs: i64,
    secure: bool,
) -> Result<HeaderValue, ApiError> {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{name}={value}; Path={path}; Max-Age={max_age_secs}; HttpOnly; SameSite=Lax{secure}"
    ))
    .map_err(|_| ApiError::Internal("invalid cookie"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_among_several_cookies() {
        let mut h = HeaderMap::new();
        h.append(
            header::COOKIE,
            HeaderValue::from_static("a=1; xp_session=tok"),
        );
        h.append(header::COOKIE, HeaderValue::from_static("b=2"));
        assert_eq!(get(&h, "xp_session").as_deref(), Some("tok"));
        assert_eq!(get(&h, "b").as_deref(), Some("2"));
        assert_eq!(get(&h, "xp"), None);
    }

    #[test]
    fn secure_only_when_asked() {
        let v = set("n", "v", "/", 60, false).unwrap();
        assert_eq!(v, "n=v; Path=/; Max-Age=60; HttpOnly; SameSite=Lax");
        let v = set("n", "v", "/", 60, true).unwrap();
        assert_eq!(v, "n=v; Path=/; Max-Age=60; HttpOnly; SameSite=Lax; Secure");
    }
}
