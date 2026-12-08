//! Google OAuth for the sales CRM's per-rep mail and calendar access (lane E).
//!
//! This is a second consent, separate from the portal's Google sign-in (which asks only for
//! identity): offline access to exactly [`SCOPES`]. [`HttpGoogleOAuth`] talks to Google;
//! [`FakeGoogleOAuth`] stands in for it in tests and on a dev server.
//!
//! Tokens never appear in `Debug` output, errors or logs: [`Tokens`] has a redacted `Debug`, and
//! [`OAuthError`] carries only a fixed category.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;

/// Google's authorization endpoint.
pub const AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
/// Google's token endpoint.
pub const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
/// Google's revocation endpoint.
pub const REVOKE_ENDPOINT: &str = "https://oauth2.googleapis.com/revoke";

/// Send mail, read mail, manage calendar events: the three scopes asked, and no others.
pub const SCOPES: [&str; 3] = [
    "https://www.googleapis.com/auth/gmail.send",
    "https://www.googleapis.com/auth/gmail.readonly",
    "https://www.googleapis.com/auth/calendar.events",
];

const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// What Google gave for a code or a refresh. `Debug` is redacted.
#[derive(Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access_token: String,
    /// Present on the first exchange (offline access with `prompt=consent`); usually absent on a
    /// refresh.
    pub refresh_token: Option<String>,
    /// Seconds the access token lives.
    pub expires_in: i64,
    /// The scopes actually granted (a person may untick some on the consent screen).
    pub scopes: Vec<String>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens")
            .field("access_token", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("expires_in", &self.expires_in)
            .field("scopes", &self.scopes)
            .finish()
    }
}

impl Tokens {
    /// Every scope of [`SCOPES`] was granted.
    pub fn has_all_scopes(&self) -> bool {
        SCOPES.iter().all(|s| self.scopes.iter().any(|g| g == s))
    }
}

/// Why Google refused. No variant carries a token, a code or a response body.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OAuthError {
    /// The code or refresh token is no good any more (revoked, expired, password changed).
    #[error("google refused the grant")]
    InvalidGrant,
    #[error("google oauth is not configured")]
    NotConfigured,
    /// Network trouble or a 5xx: worth trying again later.
    #[error("google unavailable: {0}")]
    Unavailable(String),
    #[error("google rejected the request: {0}")]
    Rejected(String),
}

#[async_trait]
pub trait GoogleOAuth: Send + Sync {
    /// The consent page for one attempt: offline access, a fresh consent (so a refresh token
    /// is always given), exactly [`SCOPES`], the person's own address as the account hint.
    fn consent_url(&self, state: &str, login_hint: &str, redirect: &str) -> String;
    async fn exchange(&self, code: &str, redirect: &str) -> Result<Tokens, OAuthError>;
    async fn refresh(&self, refresh_token: &str) -> Result<Tokens, OAuthError>;
    /// Revoke a refresh (or access) token. Revoking one Google no longer knows is Ok.
    async fn revoke(&self, token: &str) -> Result<(), OAuthError>;
}

/// The consent URL, shared by the real client and the fake.
pub fn consent_url(client_id: &str, state: &str, login_hint: &str, redirect: &str) -> String {
    let mut url = url::Url::parse(AUTH_ENDPOINT).expect("constant url");
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect)
        .append_pair("scope", &SCOPES.join(" "))
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("include_granted_scopes", "false")
        .append_pair("login_hint", login_hint)
        .append_pair("state", state);
    url.into()
}

/// Google's token endpoint answer.
#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Deserialize)]
struct ErrorResponse {
    #[serde(default)]
    error: Option<String>,
}

/// Turn a token endpoint answer into [`Tokens`] or an [`OAuthError`].
pub fn parse_token_response(status: u16, body: &[u8]) -> Result<Tokens, OAuthError> {
    if (200..300).contains(&status) {
        let t: TokenResponse = serde_json::from_slice(body)
            .map_err(|_| OAuthError::Rejected("unreadable token answer".into()))?;
        return Ok(Tokens {
            access_token: t.access_token,
            refresh_token: t.refresh_token,
            expires_in: t.expires_in.unwrap_or(3600),
            scopes: t
                .scope
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_string)
                .collect(),
        });
    }
    if status >= 500 || status == 429 {
        return Err(OAuthError::Unavailable(format!("status {status}")));
    }
    let code = serde_json::from_slice::<ErrorResponse>(body)
        .ok()
        .and_then(|e| e.error)
        .unwrap_or_default();
    if code == "invalid_grant" {
        Err(OAuthError::InvalidGrant)
    } else {
        Err(OAuthError::Rejected(format!("status {status}")))
    }
}

/// The real client.
pub struct HttpGoogleOAuth {
    http: reqwest::Client,
    client_id: String,
    client_secret: String,
}

impl HttpGoogleOAuth {
    pub fn new(client_id: String, client_secret: String) -> Result<Self, OAuthError> {
        if client_id.is_empty() || client_secret.is_empty() {
            return Err(OAuthError::NotConfigured);
        }
        let http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| OAuthError::NotConfigured)?;
        Ok(Self {
            http,
            client_id,
            client_secret,
        })
    }

    async fn token_call(&self, form: &[(&str, &str)]) -> Result<Tokens, OAuthError> {
        let res = self
            .http
            .post(TOKEN_ENDPOINT)
            .form(form)
            .send()
            .await
            .map_err(|_| OAuthError::Unavailable("network".into()))?;
        let status = res.status().as_u16();
        let body = res
            .bytes()
            .await
            .map_err(|_| OAuthError::Unavailable("network".into()))?;
        if body.len() > MAX_RESPONSE_BYTES {
            return Err(OAuthError::Rejected("answer too large".into()));
        }
        parse_token_response(status, &body)
    }
}

#[async_trait]
impl GoogleOAuth for HttpGoogleOAuth {
    fn consent_url(&self, state: &str, login_hint: &str, redirect: &str) -> String {
        consent_url(&self.client_id, state, login_hint, redirect)
    }

    async fn exchange(&self, code: &str, redirect: &str) -> Result<Tokens, OAuthError> {
        self.token_call(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", &self.client_id),
            ("client_secret", &self.client_secret),
            ("redirect_uri", redirect),
        ])
        .await
    }

    async fn refresh(&self, refresh_token: &str) -> Result<Tokens, OAuthError> {
        self.token_call(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &self.client_id),
            ("client_secret", &self.client_secret),
        ])
        .await
    }

    async fn revoke(&self, token: &str) -> Result<(), OAuthError> {
        let res = self
            .http
            .post(REVOKE_ENDPOINT)
            .form(&[("token", token)])
            .send()
            .await
            .map_err(|_| OAuthError::Unavailable("network".into()))?;
        let status = res.status().as_u16();
        // 400 invalid_token: Google no longer knows it, which is what revoking wanted.
        if (200..300).contains(&status) || status == 400 {
            Ok(())
        } else {
            Err(OAuthError::Unavailable(format!("status {status}")))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The fake
// ---------------------------------------------------------------------------------------------

/// The client id the fake puts in its consent URLs.
pub const FAKE_CLIENT_ID: &str = "fake-client.apps.googleusercontent.com";

/// The fake's tokens name the Google account they belong to, so the fake mailbox and calendar
/// know whose they are: `fake-access.<email>.<n>`, `fake-refresh.<email>`.
pub fn fake_token_email(token: &str) -> Option<&str> {
    if let Some(rest) = token.strip_prefix("fake-access.") {
        let (email, n) = rest.rsplit_once('.')?;
        return (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then_some(email);
    }
    token.strip_prefix("fake-refresh.")
}

#[derive(Default)]
struct FakeState {
    issued: u64,
    /// Refresh tokens Google no longer accepts (revoked, or refused on purpose).
    dead_grants: HashSet<String>,
    revoked: Vec<String>,
    /// Scopes granted on the next exchange (default: all of [`SCOPES`]).
    next_scopes: Option<Vec<String>>,
    exchanges: Vec<String>,
    refreshes: usize,
}

/// Scripted stand-in for Google. A code is the email of the Google account that consents
/// (`"bad"` is refused); tokens are named after it (see [`fake_token_email`]).
#[derive(Default)]
pub struct FakeGoogleOAuth {
    state: Mutex<FakeState>,
}

impl FakeGoogleOAuth {
    pub fn new() -> Self {
        Self::default()
    }

    /// Google refuses this account's grant from now on (password changed, access removed).
    pub fn kill_grant(&self, email: &str) {
        self.state
            .lock()
            .unwrap()
            .dead_grants
            .insert(format!("fake-refresh.{email}"));
    }

    /// The next consent grants only `scopes`.
    pub fn grant_only(&self, scopes: &[&str]) {
        self.state.lock().unwrap().next_scopes =
            Some(scopes.iter().map(|s| s.to_string()).collect());
    }

    /// Every token revoked so far.
    pub fn revoked(&self) -> Vec<String> {
        self.state.lock().unwrap().revoked.clone()
    }

    /// Codes exchanged so far.
    pub fn exchanges(&self) -> Vec<String> {
        self.state.lock().unwrap().exchanges.clone()
    }

    /// How many refreshes were asked.
    pub fn refreshes(&self) -> usize {
        self.state.lock().unwrap().refreshes
    }

    fn access_for(s: &mut FakeState, email: &str) -> String {
        s.issued += 1;
        format!("fake-access.{email}.{}", s.issued)
    }
}

#[async_trait]
impl GoogleOAuth for FakeGoogleOAuth {
    fn consent_url(&self, state: &str, login_hint: &str, redirect: &str) -> String {
        consent_url(FAKE_CLIENT_ID, state, login_hint, redirect)
    }

    async fn exchange(&self, code: &str, _redirect: &str) -> Result<Tokens, OAuthError> {
        let mut s = self.state.lock().unwrap();
        s.exchanges.push(code.to_string());
        if code == "bad" || code.is_empty() {
            return Err(OAuthError::InvalidGrant);
        }
        let refresh = format!("fake-refresh.{code}");
        s.dead_grants.remove(&refresh);
        s.revoked.retain(|r| r != &refresh);
        let scopes = s
            .next_scopes
            .take()
            .unwrap_or_else(|| SCOPES.iter().map(|x| x.to_string()).collect());
        Ok(Tokens {
            access_token: Self::access_for(&mut s, code),
            refresh_token: Some(refresh),
            expires_in: 3600,
            scopes,
        })
    }

    async fn refresh(&self, refresh_token: &str) -> Result<Tokens, OAuthError> {
        let mut s = self.state.lock().unwrap();
        s.refreshes += 1;
        if s.dead_grants.contains(refresh_token) || s.revoked.iter().any(|r| r == refresh_token)
        {
            return Err(OAuthError::InvalidGrant);
        }
        let Some(email) = fake_token_email(refresh_token).map(str::to_string) else {
            return Err(OAuthError::InvalidGrant);
        };
        Ok(Tokens {
            access_token: Self::access_for(&mut s, &email),
            refresh_token: None,
            expires_in: 3600,
            scopes: SCOPES.iter().map(|x| x.to_string()).collect(),
        })
    }

    async fn revoke(&self, token: &str) -> Result<(), OAuthError> {
        self.state.lock().unwrap().revoked.push(token.to_string());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(url: &str) -> Vec<(String, String)> {
        url::Url::parse(url)
            .unwrap()
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    #[test]
    fn consent_url_asks_offline_access_for_exactly_three_scopes() {
        let url = consent_url("cid", "st", "asha@xperie.nz", "https://p/cb");
        assert!(url.starts_with(AUTH_ENDPOINT));
        let q = query(&url);
        let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("scope"), Some(SCOPES.join(" ").as_str()));
        assert_eq!(get("access_type"), Some("offline"));
        assert_eq!(get("prompt"), Some("consent"));
        assert_eq!(get("include_granted_scopes"), Some("false"));
        assert_eq!(get("login_hint"), Some("asha@xperie.nz"));
        assert_eq!(get("state"), Some("st"));
        assert_eq!(get("redirect_uri"), Some("https://p/cb"));
        assert_eq!(get("client_id"), Some("cid"));
    }

    #[test]
    fn token_answers_parse_and_invalid_grant_is_recognised() {
        let ok = br#"{"access_token":"a","refresh_token":"r","expires_in":3599,"scope":"x y"}"#;
        let t = parse_token_response(200, ok).unwrap();
        assert_eq!(t.refresh_token.as_deref(), Some("r"));
        assert_eq!(t.scopes, vec!["x", "y"]);
        assert!(!t.has_all_scopes());
        assert_eq!(
            parse_token_response(400, br#"{"error":"invalid_grant"}"#),
            Err(OAuthError::InvalidGrant)
        );
        assert!(matches!(
            parse_token_response(503, b""),
            Err(OAuthError::Unavailable(_))
        ));
        assert!(matches!(
            parse_token_response(401, br#"{"error":"invalid_client"}"#),
            Err(OAuthError::Rejected(_))
        ));
    }

    #[test]
    fn tokens_debug_is_redacted() {
        let t = parse_token_response(
            200,
            br#"{"access_token":"secret-a","refresh_token":"secret-r"}"#,
        )
        .unwrap();
        let shown = format!("{t:?}");
        assert!(!shown.contains("secret"), "{shown}");
    }

    #[test]
    fn fake_tokens_name_their_account() {
        assert_eq!(fake_token_email("fake-access.a@b.c.12"), Some("a@b.c"));
        assert_eq!(fake_token_email("fake-refresh.a@b.c"), Some("a@b.c"));
        assert_eq!(fake_token_email("other"), None);
    }

    #[tokio::test]
    async fn the_fake_refuses_a_killed_grant() {
        let f = FakeGoogleOAuth::new();
        let t = f.exchange("a@b.c", "r").await.unwrap();
        let rt = t.refresh_token.unwrap();
        assert!(f.refresh(&rt).await.is_ok());
        f.kill_grant("a@b.c");
        assert_eq!(f.refresh(&rt).await, Err(OAuthError::InvalidGrant));
    }
}
