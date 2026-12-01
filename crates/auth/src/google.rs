//! Google Workspace sign-in (OpenID Connect authorization-code flow with PKCE) for staff.
//!
//! Layout:
//! - [`IdTokenVerifier`] is the seam. An implementation exchanges the authorization code and
//!   returns the claims of an ID token whose **signature it has verified**. The real one
//!   ([`GoogleVerifier`]) talks to Google; tests inject a fake.
//! - [`validate_claims`] is the single place that decides whether verified claims are
//!   acceptable (issuer, audience, expiry against the injected clock, nonce, `hd`, verified
//!   email). It runs on whatever the verifier returned, so the policy is the same for the real
//!   and the fake verifier.
//! - [`OAuthState`] is the short-lived, HMAC-signed cookie that binds the `state`, `nonce`,
//!   PKCE verifier and `return_to` of one sign-in attempt to the browser that started it.
//! - [`sanitize_return_to`] reduces `return_to` to a same-origin path.
//!
//! JWT handling uses `jsonwebtoken` (RS256 only; the algorithm is pinned, `alg: none` and HMAC
//! tokens are rejected, and only RSA JWKs are ever turned into keys) rather than the larger
//! `openidconnect` crate: the surface we need is small and every check is explicit and tested
//! here. `jsonwebtoken` is built with its pure-Rust crypto backend.
//!
//! Nothing in this module logs. Errors never carry tokens, codes or response bodies.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use jsonwebtoken::jwk::{AlgorithmParameters, JwkSet};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};

use crate::{RandomError, random_bytes};

/// Google's authorization endpoint.
pub const AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
/// Google's token endpoint.
pub const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
/// Google's signing keys (JWKS).
pub const JWKS_ENDPOINT: &str = "https://www.googleapis.com/oauth2/v3/certs";
/// The only accepted `iss`.
pub const ISSUER: &str = "https://accounts.google.com";
/// Google documents this bare form as an equally valid issuer for ID tokens. Exactly these two
/// values are accepted, compared exactly (no trailing slash, no case folding).
pub const ISSUER_ALT: &str = "accounts.google.com";

/// Name of the short-lived OAuth state cookie.
pub const STATE_COOKIE: &str = "xp_google_oauth";
/// The state cookie is only needed by the Google routes.
pub const STATE_COOKIE_PATH: &str = "/api/auth/google";
/// Lifetime of one sign-in attempt (10 minutes).
pub const STATE_MAX_AGE_SECS: i64 = 600;

const MAX_RETURN_TO_CHARS: usize = 512;
const STATE_MAC_LABEL: &[u8] = b"xp-google-oauth-v1";

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// Why a code could not be turned into verified claims. Deliberately coarse and free of any
/// secret; callers must not show the reason to the user (every failure is `not_invited`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GoogleError {
    #[error("google sign-in is not configured")]
    NotConfigured,
    #[error("authorization code exchange failed")]
    Exchange,
    #[error("id token rejected")]
    Token,
    #[error("signing keys unavailable")]
    Keys,
}

/// Why verified claims were not acceptable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ClaimError {
    #[error("no workspace domain configured")]
    NotConfigured,
    #[error("wrong issuer")]
    Issuer,
    #[error("wrong audience")]
    Audience,
    #[error("token expired")]
    Expired,
    #[error("nonce mismatch")]
    Nonce,
    #[error("hosted domain mismatch")]
    HostedDomain,
    #[error("email missing or not verified")]
    Email,
    #[error("subject missing")]
    Subject,
    /// The verified email is not at one of the Workspace domains (Plan 8 H6).
    #[error("email domain mismatch")]
    EmailDomain,
    /// Issued (`iat`) or valid from (`nbf`) more than [`CLOCK_SKEW_SECS`] in the future, or no
    /// `iat` (Plan 8 H6).
    #[error("token not yet valid")]
    NotYetValid,
}

/// How far a token's `iat`/`nbf` may lie ahead of the injected clock (clock skew).
pub const CLOCK_SKEW_SECS: i64 = 5 * 60;

// ---------------------------------------------------------------------------------------------
// Claims
// ---------------------------------------------------------------------------------------------

/// The ID-token claims this application looks at. Authenticity (signature) is the verifier's
/// job; [`validate_claims`] checks the values.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IdClaims {
    #[serde(default)]
    pub iss: String,
    /// `aud` is a string or an array in JWTs; both parse to a list.
    #[serde(default, deserialize_with = "de_audience")]
    pub aud: Vec<String>,
    /// Authorized party (only relevant when `aud` has several entries).
    #[serde(default)]
    pub azp: Option<String>,
    #[serde(default)]
    pub exp: i64,
    /// Issued at (seconds). Google always sets it; a token without one is refused.
    #[serde(default)]
    pub iat: Option<i64>,
    /// Not before (seconds), when present.
    #[serde(default)]
    pub nbf: Option<i64>,
    #[serde(default)]
    pub nonce: Option<String>,
    #[serde(default)]
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default, deserialize_with = "de_lenient_bool")]
    pub email_verified: bool,
    /// Hosted domain: set by Google, inside the signed token, for Workspace accounts.
    #[serde(default)]
    pub hd: Option<String>,
}

fn de_audience<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Aud {
        One(String),
        Many(Vec<String>),
    }
    Ok(match Aud::deserialize(d)? {
        Aud::One(s) => vec![s],
        Aud::Many(v) => v,
    })
}

/// `email_verified` is a boolean in current tokens; some historic ones used the string `"true"`.
fn de_lenient_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum B {
        Bool(bool),
        Str(String),
    }
    Ok(match B::deserialize(d)? {
        B::Bool(b) => b,
        B::Str(s) => s == "true",
    })
}

/// What the callback expects of the token.
#[derive(Debug, Clone, Copy)]
pub struct Expected<'a> {
    pub client_id: &'a str,
    pub workspace_domain: &'a str,
    pub nonce: &'a str,
}

/// A verified Workspace identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedIdentity {
    /// Google's stable account id; the only identity key.
    pub sub: String,
    /// Trimmed, lower-cased, verified email.
    pub email: String,
}

fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Accept `claims` only if they are for this client, issued by Google, unexpired at `now` and
/// not issued in the future (`iat`, `nbf`, within [`CLOCK_SKEW_SECS`]), bound to
/// `expected.nonce`, from the Workspace domain (`hd`), with a verified email at a Workspace
/// domain.
///
/// `now` comes from the injected clock (ruling R8); there is no leeway.
pub fn validate_claims(
    claims: &IdClaims,
    expected: &Expected<'_>,
    now: DateTime<Utc>,
) -> Result<VerifiedIdentity, ClaimError> {
    if parse_domains(expected.workspace_domain).is_empty() || expected.client_id.is_empty() {
        return Err(ClaimError::NotConfigured);
    }
    if claims.iss != ISSUER && claims.iss != ISSUER_ALT {
        return Err(ClaimError::Issuer);
    }
    let audience_ok = match claims.aud.as_slice() {
        [] => false,
        [only] => only == expected.client_id,
        many => {
            many.iter().any(|a| a == expected.client_id)
                && claims.azp.as_deref() == Some(expected.client_id)
        }
    };
    if !audience_ok {
        return Err(ClaimError::Audience);
    }
    if claims.exp <= now.timestamp() {
        return Err(ClaimError::Expired);
    }
    let latest_start = now.timestamp() + CLOCK_SKEW_SECS;
    match claims.iat {
        Some(iat) if iat <= latest_start => {}
        _ => return Err(ClaimError::NotYetValid),
    }
    if claims.nbf.is_some_and(|nbf| nbf > latest_start) {
        return Err(ClaimError::NotYetValid);
    }
    match claims.nonce.as_deref() {
        Some(n) if !expected.nonce.is_empty() && ct_eq(n, expected.nonce) => {}
        _ => return Err(ClaimError::Nonce),
    }
    match claims.hd.as_deref() {
        Some(hd) if domain_listed(expected.workspace_domain, hd) => {}
        _ => return Err(ClaimError::HostedDomain),
    }
    if !claims.email_verified {
        return Err(ClaimError::Email);
    }
    let email = claims
        .email
        .as_deref()
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .ok_or(ClaimError::Email)?;
    // The address itself must be at a Workspace domain too, not only the account (`hd`): a
    // Workspace account can carry a verified alias at another domain.
    match email.rsplit_once('@') {
        Some((local, domain))
            if !local.is_empty() && domain_listed(expected.workspace_domain, domain) => {}
        _ => return Err(ClaimError::EmailDomain),
    }
    if claims.sub.trim().is_empty() {
        return Err(ClaimError::Subject);
    }
    Ok(VerifiedIdentity {
        sub: claims.sub.clone(),
        email,
    })
}

// ---------------------------------------------------------------------------------------------
// The verifier seam
// ---------------------------------------------------------------------------------------------

/// Turns an authorization code into ID-token claims.
///
/// Implementations must verify the token's signature (and may check more); the caller then
/// applies [`validate_claims`]. `pkce_verifier` is the PKCE code verifier whose S256 challenge
/// was sent in the authorization request.
#[async_trait]
pub trait IdTokenVerifier: Send + Sync {
    async fn verify_code(&self, code: &str, pkce_verifier: &str) -> Result<IdClaims, GoogleError>;
}

/// The verifier used when Google sign-in is not configured: every attempt fails.
pub struct UnconfiguredVerifier;

#[async_trait]
impl IdTokenVerifier for UnconfiguredVerifier {
    async fn verify_code(&self, _: &str, _: &str) -> Result<IdClaims, GoogleError> {
        Err(GoogleError::NotConfigured)
    }
}

/// Endpoints and credentials of the real verifier.
#[derive(Clone)]
pub struct GoogleVerifierConfig {
    pub client_id: String,
    pub client_secret: String,
    /// Must equal the `redirect_uri` of the authorization request.
    pub redirect_uri: String,
    pub token_endpoint: String,
    pub jwks_endpoint: String,
}

impl GoogleVerifierConfig {
    /// Google's production endpoints.
    pub fn google(client_id: String, client_secret: String, redirect_uri: String) -> Self {
        Self {
            client_id,
            client_secret,
            redirect_uri,
            token_endpoint: TOKEN_ENDPOINT.into(),
            jwks_endpoint: JWKS_ENDPOINT.into(),
        }
    }
}

impl std::fmt::Debug for GoogleVerifierConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleVerifierConfig")
            .field("client_id", &self.client_id)
            .field("client_secret", &"<redacted>")
            .field("redirect_uri", &self.redirect_uri)
            .field("token_endpoint", &self.token_endpoint)
            .field("jwks_endpoint", &self.jwks_endpoint)
            .finish()
    }
}

/// How long fetched signing keys are used before they are fetched again.
const JWKS_MAX_AGE: Duration = Duration::from_secs(60 * 60);
/// An unknown `kid` triggers a refetch (key rotation) at most this often.
const JWKS_MIN_REFETCH: Duration = Duration::from_secs(60);
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
/// Larger responses are not Google's.
const MAX_RESPONSE_BYTES: usize = 256 * 1024;

struct JwksCache {
    keys: Option<JwkSet>,
    fetched_at: Option<Instant>,
}

/// The real verifier: exchanges the code at Google's token endpoint over HTTPS and verifies the
/// returned ID token's RS256 signature against Google's JWKS (cached, refetched on expiry or
/// on an unknown `kid`).
pub struct GoogleVerifier {
    http: reqwest::Client,
    cfg: GoogleVerifierConfig,
    jwks: Mutex<JwksCache>,
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: String,
}

impl GoogleVerifier {
    pub fn new(cfg: GoogleVerifierConfig) -> Result<Self, GoogleError> {
        let http = reqwest::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| GoogleError::NotConfigured)?;
        Ok(Self {
            http,
            cfg,
            jwks: Mutex::new(JwksCache {
                keys: None,
                fetched_at: None,
            }),
        })
    }

    async fn get_body(
        &self,
        req: reqwest::RequestBuilder,
        err: GoogleError,
    ) -> Result<Vec<u8>, GoogleError> {
        let res = req.send().await.map_err(|_| err)?;
        if !res.status().is_success() {
            return Err(err);
        }
        let bytes = res.bytes().await.map_err(|_| err)?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(err);
        }
        Ok(bytes.to_vec())
    }

    async fn exchange(&self, code: &str, pkce_verifier: &str) -> Result<String, GoogleError> {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", self.cfg.client_id.as_str()),
            ("client_secret", self.cfg.client_secret.as_str()),
            ("redirect_uri", self.cfg.redirect_uri.as_str()),
            ("code_verifier", pkce_verifier),
        ];
        let body = self
            .get_body(
                self.http.post(&self.cfg.token_endpoint).form(&form),
                GoogleError::Exchange,
            )
            .await?;
        let parsed: TokenResponse =
            serde_json::from_slice(&body).map_err(|_| GoogleError::Exchange)?;
        Ok(parsed.id_token)
    }

    async fn fetch_jwks(&self) -> Result<JwkSet, GoogleError> {
        let body = self
            .get_body(self.http.get(&self.cfg.jwks_endpoint), GoogleError::Keys)
            .await?;
        parse_jwks(&body)
    }

    /// The RSA verification key for `kid`, from the cache or after a (rate-limited) refetch.
    async fn key_for(&self, kid: &str) -> Result<DecodingKey, GoogleError> {
        if let Some(key) = self.cached_key(kid, false)? {
            return Ok(key);
        }
        let fresh = self.fetch_jwks().await?;
        {
            let mut cache = self.jwks.lock().map_err(|_| GoogleError::Keys)?;
            cache.keys = Some(fresh);
            cache.fetched_at = Some(Instant::now());
        }
        self.cached_key(kid, true)?.ok_or(GoogleError::Keys)
    }

    /// `Ok(None)` means "go and fetch" (nothing cached, cache too old, or unknown `kid` and
    /// the cache is old enough to be refetched). `after_fetch` skips the refetch conditions.
    fn cached_key(&self, kid: &str, after_fetch: bool) -> Result<Option<DecodingKey>, GoogleError> {
        let cache = self.jwks.lock().map_err(|_| GoogleError::Keys)?;
        let (Some(keys), Some(at)) = (cache.keys.as_ref(), cache.fetched_at) else {
            return Ok(None);
        };
        let age = at.elapsed();
        if !after_fetch && age > JWKS_MAX_AGE {
            return Ok(None);
        }
        match keys.find(kid) {
            Some(jwk) => match &jwk.algorithm {
                AlgorithmParameters::RSA(p) => DecodingKey::from_rsa_components(&p.n, &p.e)
                    .map(Some)
                    .map_err(|_| GoogleError::Keys),
                // Never build a non-RSA key (e.g. an HMAC "octet" key) for an RS256 token.
                _ => Err(GoogleError::Keys),
            },
            None if after_fetch || age < JWKS_MIN_REFETCH => Err(GoogleError::Keys),
            None => Ok(None),
        }
    }
}

/// Read a JWKS document leniently (Plan 8 H6): a key this library cannot parse (a new key type
/// or algorithm Google may publish next to its RSA keys) is skipped instead of failing the whole
/// set, so sign-in keeps working. Only the keys that parse are kept; a document without a
/// `keys` array is an error.
pub fn parse_jwks(body: &[u8]) -> Result<JwkSet, GoogleError> {
    #[derive(Deserialize)]
    struct Raw {
        keys: Vec<serde_json::Value>,
    }
    let raw: Raw = serde_json::from_slice(body).map_err(|_| GoogleError::Keys)?;
    let keys = raw
        .keys
        .into_iter()
        .filter_map(|k| serde_json::from_value(k).ok())
        .collect();
    Ok(JwkSet { keys })
}

#[async_trait]
impl IdTokenVerifier for GoogleVerifier {
    async fn verify_code(&self, code: &str, pkce_verifier: &str) -> Result<IdClaims, GoogleError> {
        let id_token = self.exchange(code, pkce_verifier).await?;
        let header = jsonwebtoken::decode_header(&id_token).map_err(|_| GoogleError::Token)?;
        if header.alg != Algorithm::RS256 {
            return Err(GoogleError::Token);
        }
        let kid = header.kid.ok_or(GoogleError::Token)?;
        let key = self.key_for(&kid).await?;

        // Signature only: iss/aud/exp/nonce/hd are checked by `validate_claims` against the
        // injected clock, in one place.
        let mut validation = Validation::new(Algorithm::RS256);
        validation.validate_exp = false;
        validation.validate_nbf = false;
        validation.validate_aud = false;
        validation.required_spec_claims = HashSet::new();
        validation.leeway = 0;
        let data = jsonwebtoken::decode::<IdClaims>(&id_token, &key, &validation)
            .map_err(|_| GoogleError::Token)?;
        Ok(data.claims)
    }
}

// ---------------------------------------------------------------------------------------------
// Authorization request, PKCE, state cookie
// ---------------------------------------------------------------------------------------------

/// A PKCE pair (RFC 7636, method S256).
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn generate() -> Result<Pkce, RandomError> {
        let verifier = random_token()?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        Ok(Pkce {
            verifier,
            challenge,
        })
    }
}

/// 32 random bytes, base64url (43 characters): state, nonce and PKCE verifier.
pub fn random_token() -> Result<String, RandomError> {
    Ok(URL_SAFE_NO_PAD.encode(random_bytes::<32>()?))
}

/// The studio's Workspace domains from a setting such as `xperie.nz, xplorazzi.com`: lower case,
/// without a leading `@`, empty entries dropped.
pub fn parse_domains(list: &str) -> Vec<String> {
    list.split([',', ';', ' '])
        .map(|d| d.trim().trim_start_matches('@').to_lowercase())
        .filter(|d| !d.is_empty())
        .collect()
}

/// Whether `domain` is exactly one of the listed domains (case-insensitive; a sub-domain or a
/// longer name that merely starts or ends with one is not).
pub fn domain_listed(list: &str, domain: &str) -> bool {
    let domain = domain.trim().to_lowercase();
    !domain.is_empty() && parse_domains(list).contains(&domain)
}

/// The authorization-endpoint URL for one attempt. Google's `hd` hint names one domain; with
/// several, it is `*` (any Workspace account), and the callback still accepts only the listed ones.
pub fn authorization_url(
    client_id: &str,
    redirect_uri: &str,
    workspace_domain: &str,
    state: &str,
    nonce: &str,
    pkce_challenge: &str,
) -> Result<String, GoogleError> {
    let mut url = url::Url::parse(AUTH_ENDPOINT).map_err(|_| GoogleError::NotConfigured)?;
    let domains = parse_domains(workspace_domain);
    let hint = match domains.as_slice() {
        [only] => only.as_str(),
        _ => "*",
    };
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("scope", "openid email")
        .append_pair("state", state)
        .append_pair("nonce", nonce)
        .append_pair("code_challenge", pkce_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("hd", hint)
        .append_pair("prompt", "select_account");
    Ok(url.into())
}

/// The state of one sign-in attempt, kept in a signed cookie so the callback can check it came
/// back to the browser that started it. `Debug` is redacted (it holds the PKCE verifier).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthState {
    pub state: String,
    pub nonce: String,
    pub pkce_verifier: String,
    pub return_to: String,
    /// Unix seconds after which the attempt is dead.
    pub expires_at: i64,
}

impl std::fmt::Debug for OAuthState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OAuthState(<redacted>)")
    }
}

fn state_mac(key: &[u8], payload_b64: &str) -> Result<Hmac<Sha256>, GoogleError> {
    let mut mac =
        <Hmac<Sha256> as Mac>::new_from_slice(key).map_err(|_| GoogleError::NotConfigured)?;
    mac.update(STATE_MAC_LABEL);
    mac.update(&[0]);
    mac.update(payload_b64.as_bytes());
    Ok(mac)
}

impl OAuthState {
    /// A fresh attempt valid for [`STATE_MAX_AGE_SECS`] from `now`.
    pub fn new(
        return_to: String,
        pkce_verifier: String,
        now: DateTime<Utc>,
    ) -> Result<OAuthState, RandomError> {
        Ok(OAuthState {
            state: random_token()?,
            nonce: random_token()?,
            pkce_verifier,
            return_to,
            expires_at: now.timestamp() + STATE_MAX_AGE_SECS,
        })
    }

    /// The cookie value: `base64url(json).base64url(hmac)`.
    pub fn seal(&self, key: &[u8]) -> Result<String, GoogleError> {
        let json = serde_json::to_vec(self).map_err(|_| GoogleError::NotConfigured)?;
        let payload = URL_SAFE_NO_PAD.encode(json);
        let tag = state_mac(key, &payload)?.finalize().into_bytes();
        Ok(format!("{payload}.{}", URL_SAFE_NO_PAD.encode(tag)))
    }

    /// Verify the signature (constant time), then the expiry at `now`; `None` for anything else.
    pub fn open(cookie: &str, key: &[u8], now: DateTime<Utc>) -> Option<OAuthState> {
        let (payload, tag) = cookie.split_once('.')?;
        let tag = URL_SAFE_NO_PAD.decode(tag).ok()?;
        state_mac(key, payload).ok()?.verify_slice(&tag).ok()?;
        let json = URL_SAFE_NO_PAD.decode(payload).ok()?;
        let state: OAuthState = serde_json::from_slice(&json).ok()?;
        (state.expires_at > now.timestamp()).then_some(state)
    }

    /// Does the `state` query parameter equal this attempt's state? (Constant time.)
    pub fn matches_state(&self, param: &str) -> bool {
        ct_eq(&self.state, param)
    }
}

/// Reduce `return_to` to a same-origin relative path, else `/`.
///
/// Accepted: starts with a single `/`, at most 512 characters, only printable ASCII, no
/// backslash. Anything else (absolute URLs, `//host`, control characters, backslashes,
/// non-ASCII) becomes `/`.
pub fn sanitize_return_to(raw: Option<&str>) -> String {
    let Some(path) = raw else {
        return "/".into();
    };
    let ok = path.starts_with('/')
        && !path.starts_with("//")
        && path.len() <= MAX_RETURN_TO_CHARS
        && path.chars().all(|c| c.is_ascii_graphic() && c != '\\');
    if ok { path.to_string() } else { "/".into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const KEY: &[u8] = b"state-key-state-key-state-key-00";

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
    }

    #[test]
    fn return_to_rules() {
        for ok in ["/", "/projects/1", "/a?b=c#d", "/%2F%2Fevil"] {
            assert_eq!(sanitize_return_to(Some(ok)), ok);
        }
        for bad in [
            "",
            "evil",
            "//evil.example",
            "///x",
            "/\\x",
            "\\\\x",
            "/a b",
            "/a\nb",
            "/a\0b",
            "/é",
            "https://evil.example",
            "javascript:alert(1)",
        ] {
            assert_eq!(sanitize_return_to(Some(bad)), "/", "{bad:?}");
        }
        assert_eq!(sanitize_return_to(None), "/");
        assert_eq!(
            sanitize_return_to(Some(&format!("/{}", "a".repeat(600)))),
            "/"
        );
    }

    #[test]
    fn state_cookie_round_trip_and_tamper() {
        let s = OAuthState::new("/x".into(), "verifier".into(), now()).unwrap();
        let cookie = s.seal(KEY).unwrap();
        assert_eq!(OAuthState::open(&cookie, KEY, now()).unwrap(), s);
        // Wrong key, truncated, modified payload, swapped tag.
        assert!(OAuthState::open(&cookie, b"another-key-another-key-another-0", now()).is_none());
        assert!(OAuthState::open(&cookie[..cookie.len() - 2], KEY, now()).is_none());
        let (p, t) = cookie.split_once('.').unwrap();
        let other = OAuthState::new("/y".into(), "v".into(), now())
            .unwrap()
            .seal(KEY)
            .unwrap();
        let (p2, t2) = other.split_once('.').unwrap();
        assert!(OAuthState::open(&format!("{p2}.{t}"), KEY, now()).is_none());
        assert!(OAuthState::open(&format!("{p}.{t2}"), KEY, now()).is_none());
        assert!(OAuthState::open("nodot", KEY, now()).is_none());
        // Expiry is against the supplied clock.
        let later = now() + chrono::Duration::seconds(STATE_MAX_AGE_SECS);
        assert!(OAuthState::open(&cookie, KEY, later).is_none());
        assert!(OAuthState::open(&cookie, KEY, later - chrono::Duration::seconds(1)).is_some());
        assert_eq!(format!("{s:?}"), "OAuthState(<redacted>)");
    }

    #[test]
    fn pkce_challenge_is_s256_of_verifier() {
        let p = Pkce::generate().unwrap();
        assert_eq!(p.verifier.len(), 43);
        assert_eq!(
            p.challenge,
            URL_SAFE_NO_PAD.encode(Sha256::digest(p.verifier.as_bytes()))
        );
        assert_ne!(Pkce::generate().unwrap().verifier, p.verifier);
    }

    #[test]
    fn claims_parse_aud_string_or_array_and_lenient_bool() {
        let c: IdClaims = serde_json::from_str(
            r#"{"iss":"i","aud":"a","exp":5,"sub":"s","email_verified":"true"}"#,
        )
        .unwrap();
        assert_eq!(c.aud, vec!["a"]);
        assert!(c.email_verified);
        let c: IdClaims =
            serde_json::from_str(r#"{"aud":["a","b"],"email_verified":false}"#).unwrap();
        assert_eq!(c.aud, vec!["a", "b"]);
        assert!(!c.email_verified);
        let c: IdClaims = serde_json::from_str("{}").unwrap();
        assert!(!c.email_verified && c.aud.is_empty() && c.hd.is_none());
    }

    fn good_claims() -> IdClaims {
        IdClaims {
            iss: ISSUER.into(),
            aud: vec!["cid".into()],
            azp: None,
            exp: now().timestamp() + 60,
            iat: Some(now().timestamp() - 5),
            nbf: None,
            nonce: Some("n".into()),
            sub: "s".into(),
            email: Some(" Meera@Xperie.NZ ".into()),
            email_verified: true,
            hd: Some("Xperie.nz".into()),
        }
    }

    fn check(c: &IdClaims) -> Result<VerifiedIdentity, ClaimError> {
        validate_claims(
            c,
            &Expected {
                client_id: "cid",
                workspace_domain: "xperie.nz",
                nonce: "n",
            },
            now(),
        )
    }

    #[test]
    fn workspace_domains_are_a_comma_separated_list() {
        assert_eq!(parse_domains("xperie.nz"), vec!["xperie.nz"]);
        assert_eq!(
            parse_domains(" Xperie.NZ , @xplorazzi.com,, "),
            vec!["xperie.nz", "xplorazzi.com"]
        );
        assert!(parse_domains("  ").is_empty());
        assert!(domain_listed("xperie.nz, xplorazzi.com", "XPLORAZZI.com"));
        assert!(!domain_listed(
            "xperie.nz, xplorazzi.com",
            "xplorazzi.com.evil.io"
        ));
        assert!(!domain_listed("xperie.nz, xplorazzi.com", "sub.xperie.nz"));
        assert!(!domain_listed("", "xperie.nz"));
    }

    #[test]
    fn several_workspace_domains_each_sign_in_and_nothing_else_does() {
        let both = "xperie.nz, xplorazzi.com";
        let with = |hd: Option<&str>, email: &str| {
            let mut c = good_claims();
            c.hd = hd.map(str::to_string);
            c.email = Some(email.into());
            validate_claims(
                &c,
                &Expected {
                    client_id: "cid",
                    workspace_domain: both,
                    nonce: "n",
                },
                now(),
            )
        };
        assert!(with(Some("xperie.nz"), "a@xperie.nz").is_ok());
        assert!(with(Some("Xplorazzi.com"), "b@xplorazzi.com").is_ok());
        assert_eq!(
            with(Some("gmail.com"), "c@gmail.com"),
            Err(ClaimError::HostedDomain)
        );
        assert_eq!(
            with(Some("xperie.nz.evil.io"), "d@xperie.nz.evil.io"),
            Err(ClaimError::HostedDomain)
        );
        assert_eq!(with(None, "e@xperie.nz"), Err(ClaimError::HostedDomain));
    }

    #[test]
    fn google_email_domain_must_match() {
        // A Workspace account (hd matches) with a verified address at another domain.
        for email in [
            "meera@gmail.com",
            "meera@xperie.nz.evil.io",
            "meera@sub.xperie.nz",
            "@xperie.nz",
            "meera",
        ] {
            let mut c = good_claims();
            c.email = Some(email.into());
            assert_eq!(check(&c), Err(ClaimError::EmailDomain), "{email}");
        }
        let mut c = good_claims();
        c.email = Some("Meera@XPERIE.nz".into());
        assert!(check(&c).is_ok());
    }

    #[test]
    fn google_iat_in_future_refused() {
        let skew = CLOCK_SKEW_SECS;
        let mut c = good_claims();
        c.iat = Some(now().timestamp() + skew);
        assert!(check(&c).is_ok(), "within the allowed skew");
        c.iat = Some(now().timestamp() + skew + 1);
        assert_eq!(check(&c), Err(ClaimError::NotYetValid));
        c.iat = None;
        assert_eq!(check(&c), Err(ClaimError::NotYetValid));
        let mut c = good_claims();
        c.nbf = Some(now().timestamp() + skew + 1);
        assert_eq!(check(&c), Err(ClaimError::NotYetValid));
        c.nbf = Some(now().timestamp());
        assert!(check(&c).is_ok());
    }

    #[test]
    fn jwks_with_unknown_key_type_still_works() {
        // A future key type, and keys whose fields this library cannot read at all (a
        // non-string kid, key_ops not a list): before H6 any of these failed the whole set.
        let body = br#"{"keys": [
            {"kty": "ML-DSA", "kid": "pq-1", "alg": "ML-DSA-65", "pub": "AAAA"},
            {"kty": "RSA", "alg": "RS256", "use": "sig", "kid": "kid-a", "n": "sXch", "e": "AQAB"},
            {"kty": "EC", "kid": 7, "crv": "P-256", "x": "AA", "y": "AA"},
            {"kty": "RSA", "kid": "kid-b", "key_ops": "verify", "n": "sXch", "e": "AQAB"}
        ]}"#;
        assert!(
            serde_json::from_slice::<JwkSet>(body).is_err(),
            "the whole-set parse fails on these"
        );
        let set = parse_jwks(body).unwrap();
        let kids: Vec<_> = set.keys.iter().map(|k| k.common.key_id.clone()).collect();
        assert_eq!(
            kids,
            vec![Some("pq-1".to_string()), Some("kid-a".to_string())],
            "unreadable keys are skipped"
        );
        assert!(matches!(
            set.find("kid-a").map(|k| &k.algorithm),
            Some(AlgorithmParameters::RSA(_))
        ));
        assert!(parse_jwks(b"{}").is_err());
        assert!(parse_jwks(b"not json").is_err());
    }

    #[test]
    fn the_google_domain_hint_is_one_domain_or_any_workspace() {
        let hint = |domains: &str| {
            let url = authorization_url("cid", "https://x/cb", domains, "s", "n", "c").unwrap();
            url::Url::parse(&url)
                .unwrap()
                .query_pairs()
                .find(|(k, _)| k == "hd")
                .map(|(_, v)| v.into_owned())
        };
        assert_eq!(hint("xperie.nz").as_deref(), Some("xperie.nz"));
        assert_eq!(hint("xperie.nz, xplorazzi.com").as_deref(), Some("*"));
    }

    #[test]
    fn validate_claims_each_rule() {
        let ok = check(&good_claims()).unwrap();
        assert_eq!(ok.email, "meera@xperie.nz");

        // Google documents exactly two issuers; both are accepted, nothing similar is.
        let mut c = good_claims();
        c.iss = "accounts.google.com".into();
        assert!(check(&c).is_ok());
        for bad in [
            "https://accounts.google.com/",
            "ACCOUNTS.GOOGLE.COM",
            "evil.example",
            "",
        ] {
            let mut c = good_claims();
            c.iss = bad.into();
            assert_eq!(check(&c), Err(ClaimError::Issuer), "{bad:?}");
        }
        let mut c = good_claims();
        c.aud = vec!["x".into()];
        assert_eq!(check(&c), Err(ClaimError::Audience));
        let mut c = good_claims();
        c.aud = vec!["x".into(), "cid".into()];
        assert_eq!(check(&c), Err(ClaimError::Audience));
        c.azp = Some("cid".into());
        assert!(check(&c).is_ok(), "multi-audience needs azp == client id");
        let mut c = good_claims();
        c.exp = now().timestamp();
        assert_eq!(check(&c), Err(ClaimError::Expired));
        let mut c = good_claims();
        c.nonce = Some("other".into());
        assert_eq!(check(&c), Err(ClaimError::Nonce));
        c.nonce = None;
        assert_eq!(check(&c), Err(ClaimError::Nonce));
        let mut c = good_claims();
        c.hd = None;
        assert_eq!(check(&c), Err(ClaimError::HostedDomain));
        c.hd = Some("gmail.com".into());
        assert_eq!(check(&c), Err(ClaimError::HostedDomain));
        let mut c = good_claims();
        c.email_verified = false;
        assert_eq!(check(&c), Err(ClaimError::Email));
        let mut c = good_claims();
        c.email = None;
        assert_eq!(check(&c), Err(ClaimError::Email));
        let mut c = good_claims();
        c.sub = " ".into();
        assert_eq!(check(&c), Err(ClaimError::Subject));

        // Unconfigured domain / client id never validates.
        let r = validate_claims(
            &good_claims(),
            &Expected {
                client_id: "cid",
                workspace_domain: "",
                nonce: "n",
            },
            now(),
        );
        assert_eq!(r, Err(ClaimError::NotConfigured));
        // An empty expected nonce never matches (even an empty claim).
        let mut c = good_claims();
        c.nonce = Some(String::new());
        let r = validate_claims(
            &c,
            &Expected {
                client_id: "cid",
                workspace_domain: "xperie.nz",
                nonce: "",
            },
            now(),
        );
        assert_eq!(r, Err(ClaimError::Nonce));
    }

    #[test]
    fn verifier_config_debug_hides_secret() {
        let c = GoogleVerifierConfig::google("id".into(), "super-secret".into(), "r".into());
        assert!(!format!("{c:?}").contains("super-secret"));
    }
}
