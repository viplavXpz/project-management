//! Google mail and calendar (lane E): the token key, the three Google clients, token sealing and
//! [`access_token`].
//!
//! Environment (read here, never in `config.rs`):
//! - `SALES_TOKEN_KEY`: 32 bytes, base64. Seals every Google token at rest (AES-256-GCM). Without
//!   it Connect Google is unavailable ("Email is not set up yet").
//! - The portal's `GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET` are reused, read from `Config`.
//! - `SALES_GOOGLE_FAKE=1` (debug and test-endpoints builds only; ignored in a release build):
//!   every Google service is the fake, for browser tests.
//!
//! Tokens never appear in logs, errors or answers: they are opened only to be handed to a Google
//! client, and every error here is a fixed category.

use std::sync::{Arc, OnceLock};

use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::Duration;
use db::sales::google::connections;
use domain::ids::{StudioId, UserId};
use providers::gcal::{Calendar, FakeCalendar, HttpCalendar};
use providers::gmail::{FakeMailbox, HttpGmail, Mailbox};
use providers::google_oauth::{FakeGoogleOAuth, GoogleOAuth, HttpGoogleOAuth, OAuthError};
use sqlx::PgConnection;

use crate::{AppState, Config};

/// The environment variable holding the token key.
pub const KEY_VAR: &str = "SALES_TOKEN_KEY";
/// Refresh an access token this close to its expiry.
pub const REFRESH_MARGIN_SECS: i64 = 120;
/// The mailbox check refreshes a token this close to its expiry: the job may run for 6 minutes
/// (its lease), and a token that ran out part way marked a working connection "needs reconnect"
/// (round 4, 6.1).
pub const CHECK_REFRESH_MARGIN_SECS: i64 = 6 * 60;
/// The key `fake()` uses (tests and the dev server only).
pub const FAKE_KEY: [u8; 32] = *b"fake-sales-token-key-not-secret!";

const NONCE_LEN: usize = 12;

// ---------------------------------------------------------------------------------------------
// Sealing
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("sealed token could not be opened")]
pub struct CryptoError;

/// AES-256-GCM with a fresh random 12-byte nonce, prefixed to the ciphertext.
pub fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let cipher = Aes256Gcm::new(key.into());
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let mut out = nonce.to_vec();
    out.extend(
        cipher
            .encrypt(&nonce, plain)
            .expect("AES-GCM encryption of an in-memory buffer cannot fail"),
    );
    out
}

/// Open what [`seal`] made. A wrong key or a changed byte fails.
pub fn open(key: &[u8; 32], sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if sealed.len() < NONCE_LEN + 16 {
        return Err(CryptoError);
    }
    let (nonce, body) = sealed.split_at(NONCE_LEN);
    Aes256Gcm::new(key.into())
        .decrypt(Nonce::from_slice(nonce), body)
        .map_err(|_| CryptoError)
}

/// A `SALES_TOKEN_KEY` value: base64 of exactly 32 bytes.
pub fn parse_key(text: &str) -> Option<[u8; 32]> {
    STANDARD.decode(text.trim()).ok()?.try_into().ok()
}

// ---------------------------------------------------------------------------------------------
// Dependencies
// ---------------------------------------------------------------------------------------------

/// The token key. `Debug` never shows it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TokenKey(pub [u8; 32]);

impl std::fmt::Debug for TokenKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TokenKey(<redacted>)")
    }
}

/// The fakes behind a [`GoogleDeps::fake`] (tests script and read them).
#[derive(Clone)]
pub struct GoogleFakes {
    pub oauth: Arc<FakeGoogleOAuth>,
    pub mail: Arc<FakeMailbox>,
    pub calendar: Arc<FakeCalendar>,
}

#[derive(Clone)]
pub struct GoogleDeps {
    /// `None`: email is not set up on this server.
    pub key: Option<TokenKey>,
    /// A fixed OAuth client (fakes); `None` builds the real one from `Config`.
    pub oauth: Option<Arc<dyn GoogleOAuth>>,
    pub mail: Arc<dyn Mailbox>,
    pub calendar: Arc<dyn Calendar>,
    /// Set when every service is a fake.
    pub fakes: Option<GoogleFakes>,
    real_oauth: Arc<OnceLock<Option<Arc<dyn GoogleOAuth>>>>,
}

impl GoogleDeps {
    pub fn from_env() -> Self {
        #[cfg(any(debug_assertions, feature = "test-endpoints"))]
        if std::env::var("SALES_GOOGLE_FAKE").is_ok_and(|v| v.trim() == "1") {
            return Self::fake();
        }
        let key = std::env::var(KEY_VAR)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .and_then(|v| {
                let key = parse_key(&v);
                if key.is_none() {
                    tracing::error!("{KEY_VAR} is not base64 of 32 bytes; email is not set up");
                }
                key
            })
            .map(TokenKey);
        let mail: Arc<dyn Mailbox> = match HttpGmail::new() {
            Ok(m) => Arc::new(m),
            Err(_) => Arc::new(FakeMailbox::new()),
        };
        let calendar: Arc<dyn Calendar> = match HttpCalendar::new() {
            Ok(c) => Arc::new(c),
            Err(_) => Arc::new(FakeCalendar::new()),
        };
        GoogleDeps {
            key,
            oauth: None,
            mail,
            calendar,
            fakes: None,
            real_oauth: Arc::default(),
        }
    }

    /// Fakes for every Google service, with [`FAKE_KEY`].
    pub fn fake() -> Self {
        Self::with_fakes(
            Some(FAKE_KEY),
            Arc::new(FakeGoogleOAuth::new()),
            Arc::new(FakeMailbox::new()),
            Arc::new(FakeCalendar::new()),
        )
    }

    /// The given fakes (tests keep their own handles to script and inspect them).
    pub fn with_fakes(
        key: Option<[u8; 32]>,
        oauth: Arc<FakeGoogleOAuth>,
        mail: Arc<FakeMailbox>,
        calendar: Arc<FakeCalendar>,
    ) -> Self {
        GoogleDeps {
            key: key.map(TokenKey),
            oauth: Some(oauth.clone()),
            mail: mail.clone(),
            calendar: calendar.clone(),
            fakes: Some(GoogleFakes {
                oauth,
                mail,
                calendar,
            }),
            real_oauth: Arc::default(),
        }
    }

    /// The OAuth client: the fixed one, else the real one when the portal's Google client id and
    /// secret are set.
    pub fn oauth_client(&self, config: &Config) -> Option<Arc<dyn GoogleOAuth>> {
        if let Some(o) = &self.oauth {
            return Some(o.clone());
        }
        self.real_oauth
            .get_or_init(|| {
                HttpGoogleOAuth::new(
                    config.google_client_id.clone(),
                    config.google_client_secret.clone(),
                )
                .ok()
                .map(|c| Arc::new(c) as Arc<dyn GoogleOAuth>)
            })
            .clone()
    }

    /// Email and meetings can be set up: a key and an OAuth client.
    pub fn is_set_up(&self, config: &Config) -> bool {
        self.key.is_some() && self.oauth_client(config).is_some()
    }
}

/// Where Google sends the rep back after consent.
pub fn redirect_uri(config: &Config) -> String {
    format!(
        "{}/api/sales/google/callback",
        config.app_origin.trim_end_matches('/')
    )
}

// ---------------------------------------------------------------------------------------------
// Access tokens
// ---------------------------------------------------------------------------------------------

/// Whose context a token lookup runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ctx {
    /// A request by the rep themself.
    User(UserId),
    /// A background job of this studio.
    System(StudioId),
}

#[derive(Debug, thiserror::Error)]
pub enum GoogleAuthError {
    #[error("email is not set up")]
    NotSetUp,
    #[error("google is not connected")]
    NotConnected,
    #[error("google must be connected again")]
    NeedsReconnect,
    #[error("google unavailable: {0}")]
    Unavailable(String),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl GoogleAuthError {
    /// The code a refused send or booking answers with.
    pub fn code(&self) -> &'static str {
        match self {
            GoogleAuthError::NotSetUp => "not_set_up",
            GoogleAuthError::NotConnected => "not_connected",
            GoogleAuthError::NeedsReconnect => "needs_reconnect",
            GoogleAuthError::Unavailable(_) => "google_unavailable",
            GoogleAuthError::Db(_) => "internal_error",
        }
    }
}

/// Run `f` in its own transaction in `ctx`.
pub async fn in_ctx<T, E, F>(state: &AppState, ctx: Ctx, f: F) -> Result<T, E>
where
    F: AsyncFnOnce(&mut PgConnection) -> Result<T, E>,
    E: From<sqlx::Error>,
{
    match ctx {
        Ctx::User(u) => db::tx::with_user(&state.db, u, f).await,
        Ctx::System(s) => db::sales::with_system(&state.db, s, f).await,
    }
}

/// Google no longer accepts `user`'s grant: mark the connection (committed at once, whatever
/// the caller then does). `reason` is a fixed category.
pub async fn mark_needs_reconnect(
    state: &AppState,
    ctx: Ctx,
    user: UserId,
    reason: &str,
) -> Result<(), sqlx::Error> {
    let now = state.clock.now();
    in_ctx(state, ctx, async |c| {
        connections::mark_needs_reconnect(c, user, reason, now).await
    })
    .await
}

/// A live access token for `user`: the stored one while it has more than two minutes left,
/// else a refreshed one (kept sealed). Google refusing the refresh marks the connection
/// `needs_reconnect` and answers [`GoogleAuthError::NeedsReconnect`]. A job never gets a token
/// of someone who no longer uses sales (deactivated, or their sales role taken): to it, they
/// are not connected.
pub async fn access_token(
    state: &AppState,
    ctx: Ctx,
    user: UserId,
) -> Result<String, GoogleAuthError> {
    token_for(state, ctx, user, Some(REFRESH_MARGIN_SECS)).await
}

/// [`access_token`], refreshing when fewer than `margin_secs` are left (the mailbox check:
/// [`CHECK_REFRESH_MARGIN_SECS`]).
pub async fn access_token_with_margin(
    state: &AppState,
    ctx: Ctx,
    user: UserId,
    margin_secs: i64,
) -> Result<String, GoogleAuthError> {
    token_for(state, ctx, user, Some(margin_secs)).await
}

/// A newly refreshed access token, whatever the stored one says: Gmail refused the stored one
/// part way through a check (round 4, 6.1). Only Google refusing the refresh itself
/// (`invalid_grant`) marks the connection `needs_reconnect`.
pub async fn refreshed_token(
    state: &AppState,
    ctx: Ctx,
    user: UserId,
) -> Result<String, GoogleAuthError> {
    token_for(state, ctx, user, None).await
}

/// The stored token while it has more than `margin_secs` left (`None`: always refresh).
async fn token_for(
    state: &AppState,
    ctx: Ctx,
    user: UserId,
    margin_secs: Option<i64>,
) -> Result<String, GoogleAuthError> {
    let deps = &state.sales.google;
    let Some(TokenKey(key)) = deps.key else {
        return Err(GoogleAuthError::NotSetUp);
    };
    let Some(oauth) = deps.oauth_client(&state.config) else {
        return Err(GoogleAuthError::NotSetUp);
    };
    let now = state.clock.now();
    let row = in_ctx(state, ctx, async |c| {
        if matches!(ctx, Ctx::System(_)) && !connections::uses_sales(c, user).await? {
            return Ok::<_, sqlx::Error>(None);
        }
        connections::get(c, user).await
    })
    .await?;
    let Some(row) = row else {
        return Err(GoogleAuthError::NotConnected);
    };
    if !row.is_connected() {
        return Err(GoogleAuthError::NeedsReconnect);
    }
    if let (Some(margin), Some(enc), Some(exp)) =
        (margin_secs, &row.access_token_enc, row.access_expires_at)
        && exp > now + Duration::seconds(margin)
        && let Ok(plain) = open(&key, enc)
        && let Ok(token) = String::from_utf8(plain)
    {
        return Ok(token);
    }
    let refresh = match open(&key, &row.refresh_token_enc).map(String::from_utf8) {
        Ok(Ok(t)) => t,
        _ => {
            // Sealed under another key (the key changed): only a new consent helps.
            mark_needs_reconnect(state, ctx, user, "key_changed").await?;
            return Err(GoogleAuthError::NeedsReconnect);
        }
    };
    match oauth.refresh(&refresh).await {
        Ok(tokens) => {
            let sealed = seal(&key, tokens.access_token.as_bytes());
            let expires = now + Duration::seconds(tokens.expires_in.max(60));
            in_ctx(state, ctx, async |c| {
                connections::set_access(c, user, &sealed, expires).await
            })
            .await?;
            Ok(tokens.access_token)
        }
        Err(OAuthError::InvalidGrant) => {
            mark_needs_reconnect(state, ctx, user, "revoked").await?;
            Err(GoogleAuthError::NeedsReconnect)
        }
        Err(e) => Err(GoogleAuthError::Unavailable(e.to_string())),
    }
}

// ---------------------------------------------------------------------------------------------
// Browser tests (test-endpoints builds only)
// ---------------------------------------------------------------------------------------------

/// `POST /api/dev/sales/google` (feature `test-endpoints`, fakes only): `{ "set_email":
/// { person_id, email } }` gives a person an address (`""`: none); `{ "deliver": { mailbox, from, subject,
/// body } }` puts a message in a rep's fake mailbox and checks that mailbox at once.
#[cfg(feature = "test-endpoints")]
pub fn dev_routes() -> axum::Router<AppState> {
    axum::Router::new().route("/api/dev/sales/google", axum::routing::post(dev))
}

#[cfg(feature = "test-endpoints")]
#[derive(serde::Deserialize)]
struct DevBody {
    set_email: Option<DevEmail>,
    deliver: Option<DevDeliver>,
    /// Answer what the fake mailbox of this address has sent: each mail's subject and the names
    /// of its files (the e2e checks a template's PDF went).
    sent_from: Option<String>,
}

#[cfg(feature = "test-endpoints")]
#[derive(serde::Deserialize)]
struct DevEmail {
    person_id: uuid::Uuid,
    email: String,
}

#[cfg(feature = "test-endpoints")]
#[derive(serde::Deserialize)]
struct DevDeliver {
    mailbox: String,
    from: String,
    subject: String,
    body: String,
}

#[cfg(feature = "test-endpoints")]
async fn dev(
    axum::extract::State(state): axum::extract::State<AppState>,
    axum::Json(body): axum::Json<DevBody>,
) -> Result<axum::Json<serde_json::Value>, crate::error::ApiError> {
    use crate::error::ApiError;
    let studio: Option<uuid::Uuid> = sqlx::query_scalar("select app.auth_single_studio_id()")
        .fetch_one(&state.db)
        .await?;
    let studio = StudioId(studio.ok_or(ApiError::NotFound)?);
    if let Some(e) = body.set_email {
        db::sales::with_system(&state.db, studio, async |c| {
            // `""` takes the address away (a lead with no email).
            sqlx::query("update app.sales_people set email = $2 where id = $1")
                .bind(e.person_id)
                .bind(Some(e.email.trim()).filter(|x| !x.is_empty()))
                .execute(c)
                .await
        })
        .await?;
    }
    if let Some(d) = body.deliver {
        let Some(fakes) = &state.sales.google.fakes else {
            return Err(ApiError::NotFound);
        };
        let now = state.clock.now();
        fakes.mail.deliver(
            &d.mailbox,
            providers::gmail::InMail {
                from_addr: d.from.to_lowercase(),
                to: vec![d.mailbox.to_lowercase()],
                subject: d.subject.clone(),
                snippet: d.body.chars().take(100).collect(),
                body_text: d.body.clone(),
                at: now,
                ..providers::gmail::InMail::default()
            },
        );
        let user: Option<uuid::Uuid> = db::sales::with_system(&state.db, studio, async |c| {
            sqlx::query_scalar(
                "select user_id from app.sales_google_connections where lower(email) = lower($1)",
            )
            .bind(&d.mailbox)
            .fetch_optional(c)
            .await
        })
        .await?;
        if let Some(u) = user {
            crate::sales_jobs::google::check_rep(&state, studio, UserId(u))
                .await
                .map_err(|_| ApiError::Internal("mailbox check"))?;
        }
    }
    if let Some(from) = body.sent_from {
        let Some(fakes) = &state.sales.google.fakes else {
            return Err(ApiError::NotFound);
        };
        let sent: Vec<serde_json::Value> = fakes
            .mail
            .sent()
            .into_iter()
            .filter(|(mailbox, _)| mailbox.eq_ignore_ascii_case(&from))
            .map(|(_, m)| {
                serde_json::json!({
                    "subject": m.subject,
                    "to": m.to,
                    "files": m.attachments.iter().map(|a| &a.file_name).collect::<Vec<_>>(),
                })
            })
            .collect();
        return Ok(axum::Json(serde_json::json!({ "sent": sent })));
    }
    Ok(axum::Json(serde_json::json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7; 32];

    #[test]
    fn seal_then_open_round_trips() {
        let sealed = seal(&KEY, b"1//refresh-token");
        assert_eq!(open(&KEY, &sealed).unwrap(), b"1//refresh-token");
    }

    #[test]
    fn open_with_a_wrong_key_fails() {
        let sealed = seal(&KEY, b"secret");
        assert_eq!(open(&[8; 32], &sealed), Err(CryptoError));
    }

    #[test]
    fn two_seals_of_the_same_text_differ() {
        let (a, b) = (seal(&KEY, b"same"), seal(&KEY, b"same"));
        assert_ne!(a, b);
        assert!(!a.windows(4).any(|w| w == b"same"));
    }

    #[test]
    fn a_tampered_blob_fails() {
        let mut sealed = seal(&KEY, b"secret");
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        assert_eq!(open(&KEY, &sealed), Err(CryptoError));
        sealed[last] ^= 1;
        sealed[0] ^= 1;
        assert_eq!(open(&KEY, &sealed), Err(CryptoError));
        assert_eq!(open(&KEY, &sealed[..10]), Err(CryptoError));
    }

    #[test]
    fn a_key_is_base64_of_32_bytes() {
        assert_eq!(parse_key(&STANDARD.encode([1u8; 32])), Some([1u8; 32]));
        assert_eq!(parse_key(&STANDARD.encode([1u8; 16])), None);
        assert_eq!(parse_key("not base64!"), None);
    }

    #[test]
    fn the_key_never_shows_in_debug() {
        assert_eq!(format!("{:?}", TokenKey(KEY)), "TokenKey(<redacted>)");
    }
}
