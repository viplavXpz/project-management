//! Runtime configuration from the environment.
//!
//! Every value is trimmed, and a value that is empty after trimming counts as unset (so a
//! half-filled `.env` line such as `SES_REGION=` behaves exactly like a missing one).
//!
//! The studio's time zone is not configurable: studio dates ("today", end-of-day access
//! expiry, plan days) are India Standard Time by design (`domain::clock::studio_tz`).

use std::{collections::HashMap, env};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("missing environment variable {0}")]
    Missing(&'static str),
    #[error("invalid value for {0}: {1}")]
    Invalid(&'static str, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailProvider {
    Capture,
    Ses,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhatsAppProvider {
    Fake,
    Meta,
}

/// `STORAGE_PROVIDER`: the S3 API (Backblaze B2, or the local Garage container in dev), or
/// an in-memory store that forgets everything on restart (local origins only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageProvider {
    S3,
    Memory,
}

/// `LOG_FORMAT`: human-readable lines (default) or one JSON object per line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Text,
    Json,
}

impl LogFormat {
    pub fn from_env() -> Result<LogFormat, ConfigError> {
        Self::from_lookup(|k| env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<LogFormat, ConfigError> {
        match clean(get("LOG_FORMAT")).as_deref() {
            None | Some("text") => Ok(LogFormat::Text),
            Some("json") => Ok(LogFormat::Json),
            Some(other) => Err(ConfigError::Invalid("LOG_FORMAT", other.into())),
        }
    }
}

/// Trimmed; empty means unset.
fn clean(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The session cookie's name on an https origin (Plan 8 H6).
pub const HOST_SESSION_COOKIE: &str = "__Host-xp_session";

/// Runtime configuration. `Debug` redacts the secrets (`otp_hmac_secret`,
/// `google_client_secret`, `whatsapp_token`, `storage_secret_access_key`) and the database
/// URLs (which embed passwords).
#[derive(Clone)]
pub struct Config {
    /// Runtime connection (role `xp_app`, subject to RLS).
    pub app_database_url: String,
    /// Owner connection used only to run migrations.
    pub migrator_database_url: String,
    /// The public origin, `scheme://host[:port]`, without a trailing slash.
    pub app_origin: String,
    pub session_cookie_name: String,
    pub otp_hmac_secret: String,
    pub google_client_id: String,
    pub google_client_secret: String,
    pub google_workspace_domain: String,
    pub email_provider: EmailProvider,
    pub ses_region: String,
    pub ses_from: String,
    pub ses_otp_configuration_set: String,
    pub whatsapp_provider: WhatsAppProvider,
    pub whatsapp_phone_number_id: String,
    pub whatsapp_token: String,
    pub whatsapp_otp_template: String,
    /// Approved WhatsApp utility template for invitations (params: inviter name, sign-in link).
    pub whatsapp_invite_template: String,
    /// The approved client invitation that names the project and what is wanted first
    /// (`WHATSAPP_PROJECT_INVITE_TEMPLATE`, e.g. `xp_project_invitation`:
    /// `domain::notify::templates::PROJECT_INVITATION`). Empty: client invitations use
    /// `whatsapp_invite_template` with the same direct link.
    pub whatsapp_project_invite_template: String,
    /// Language code of the approved OTP template (e.g. `en`, `en_US`).
    pub whatsapp_otp_template_language: String,
    /// Language code of the approved invitation template (`WHATSAPP_INVITE_LANGUAGE`; defaults
    /// to the OTP template's language).
    pub whatsapp_invite_template_language: String,
    /// Graph API version for the WhatsApp Cloud API (e.g. `v23.0`).
    pub whatsapp_api_version: String,
    /// Trust the rightmost `X-Forwarded-For` entry as the client IP (set when the API runs
    /// behind the Caddy reverse proxy; never when it is reachable directly).
    pub trust_proxy: bool,
    /// `ALLOW_FAKE_PROVIDERS=1`: permit the capture/fake providers on a public https origin.
    pub allow_fake_providers: bool,
    /// Size of the runtime `xp_app` connection pool (`DB_POOL_SIZE`, 1..=100, default 10).
    pub db_pool_size: u32,
    /// Whole-request time limit (`REQUEST_TIMEOUT_SECS`, 1..=300, default 30). On a public
    /// origin it and `SHUTDOWN_GRACE_SECS` together are at most [`STOP_BUDGET_SECS`].
    pub request_timeout_secs: u64,
    /// After the last request on shutdown, how long background sends may still run
    /// (`SHUTDOWN_GRACE_SECS`, 0..=120, default 10).
    pub shutdown_grace_secs: u64,
    /// How long a share waits before the client gets it, so it can be undone
    /// (`SHARE_HOLD_SECONDS`, 1..=3600, default 300; 0 only with the `test-endpoints` feature).
    pub share_hold_secs: i64,
    /// First retry delay of a failed message delivery; the second retry waits four times as
    /// long (`DELIVERY_RETRY_BASE_MS`, default 2000).
    pub delivery_retry_base_ms: u64,
    /// `STORAGE_PROVIDER` (`s3` | `memory`, default `s3`).
    pub storage_provider: StorageProvider,
    /// `STORAGE_ENDPOINT`: the S3 endpoint for server-side calls (`http://garage:3900` from
    /// inside Docker in dev). The `storage_*` strings are required for `s3` and empty for
    /// `memory`.
    pub storage_endpoint: String,
    /// `STORAGE_PUBLIC_ENDPOINT`: the endpoint browser URLs are signed for (the same as
    /// `STORAGE_ENDPOINT` on B2).
    pub storage_public_endpoint: String,
    pub storage_region: String,
    pub storage_bucket: String,
    pub storage_access_key_id: String,
    pub storage_secret_access_key: String,
    /// `STORAGE_PATH_STYLE` (default true).
    pub storage_path_style: bool,
    /// Plan 7 (S3): `SES_SNS_TOPIC_ARN`, the only SNS topic `POST /api/hooks/ses` accepts
    /// (empty: the endpoint refuses everything).
    pub ses_sns_topic_arn: String,
    /// `AWS_SES_ACCOUNT_ID`: when set, the topic ARN's account must be this one.
    pub aws_ses_account_id: String,
    /// `WHATSAPP_APP_SECRET`: signs Meta's webhook bodies (empty: refused).
    pub whatsapp_app_secret: String,
    /// `NOTIFY_UNSUBSCRIBE_SECRET`: the notifier's own secret for one-click unsubscribe links
    /// (gate S-4: never the sign-in code secret). Empty: every unsubscribe link is refused.
    pub notify_unsubscribe_secret: String,
    /// `WHATSAPP_WEBHOOK_VERIFY_TOKEN`: answered on Meta's `GET` handshake (empty: refused).
    pub whatsapp_webhook_verify_token: String,
    /// `NOTIFY_EMAIL=on|off` / `NOTIFY_WHATSAPP=on|off` (default off): shown on the admin page.
    pub notify_email_on: bool,
    pub notify_whatsapp_on: bool,
    /// `WHATSAPP_DAILY_UNIQUE_LIMIT` (default 250), shown on the admin page.
    pub whatsapp_daily_unique_limit: u32,
    /// `WHATSAPP_APPROVED_TEMPLATES` (comma-separated), shown on the admin page.
    pub whatsapp_approved_templates: Vec<String>,
    /// Whether the studio note offers "Also send to the client" (Plan 6 S2). Derived at the
    /// Plan 6 x 7 merge: on when `NOTIFY_EMAIL` or `NOTIFY_WHATSAPP` is on; `CLIENT_NOTIFICATIONS=on`
    /// also turns it on with both channels off (in-app notices only).
    pub client_notifications: bool,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const R: &str = "<redacted>";
        f.debug_struct("Config")
            .field("app_database_url", &R)
            .field("migrator_database_url", &R)
            .field("app_origin", &self.app_origin)
            .field("session_cookie_name", &self.session_cookie_name)
            .field("otp_hmac_secret", &R)
            .field("google_client_id", &self.google_client_id)
            .field("google_client_secret", &R)
            .field("google_workspace_domain", &self.google_workspace_domain)
            .field("email_provider", &self.email_provider)
            .field("ses_region", &self.ses_region)
            .field("ses_from", &self.ses_from)
            .field("ses_otp_configuration_set", &self.ses_otp_configuration_set)
            .field("whatsapp_provider", &self.whatsapp_provider)
            .field("whatsapp_phone_number_id", &self.whatsapp_phone_number_id)
            .field("whatsapp_token", &R)
            .field("whatsapp_otp_template", &self.whatsapp_otp_template)
            .field("whatsapp_invite_template", &self.whatsapp_invite_template)
            .field(
                "whatsapp_project_invite_template",
                &self.whatsapp_project_invite_template,
            )
            .field(
                "whatsapp_otp_template_language",
                &self.whatsapp_otp_template_language,
            )
            .field(
                "whatsapp_invite_template_language",
                &self.whatsapp_invite_template_language,
            )
            .field("whatsapp_api_version", &self.whatsapp_api_version)
            .field("trust_proxy", &self.trust_proxy)
            .field("allow_fake_providers", &self.allow_fake_providers)
            .field("db_pool_size", &self.db_pool_size)
            .field("request_timeout_secs", &self.request_timeout_secs)
            .field("shutdown_grace_secs", &self.shutdown_grace_secs)
            .field("share_hold_secs", &self.share_hold_secs)
            .field("delivery_retry_base_ms", &self.delivery_retry_base_ms)
            .field("storage_provider", &self.storage_provider)
            .field("storage_endpoint", &self.storage_endpoint)
            .field("storage_public_endpoint", &self.storage_public_endpoint)
            .field("storage_region", &self.storage_region)
            .field("storage_bucket", &self.storage_bucket)
            .field("storage_access_key_id", &self.storage_access_key_id)
            .field("storage_secret_access_key", &R)
            .field("storage_path_style", &self.storage_path_style)
            .field("ses_sns_topic_arn", &self.ses_sns_topic_arn)
            .field("aws_ses_account_id", &self.aws_ses_account_id)
            .field("whatsapp_app_secret", &R)
            .field("notify_unsubscribe_secret", &R)
            .field("whatsapp_webhook_verify_token", &R)
            .field("notify_email_on", &self.notify_email_on)
            .field("notify_whatsapp_on", &self.notify_whatsapp_on)
            .field(
                "whatsapp_daily_unique_limit",
                &self.whatsapp_daily_unique_limit,
            )
            .field(
                "whatsapp_approved_templates",
                &self.whatsapp_approved_templates,
            )
            .field("client_notifications", &self.client_notifications)
            .finish()
    }
}

/// `on`/`off` (the notifier's switches); unset is off.
fn on_off(name: &'static str, v: Option<String>) -> Result<bool, ConfigError> {
    match v.as_deref() {
        None | Some("off" | "false" | "0") => Ok(false),
        Some("on" | "true" | "1") => Ok(true),
        Some(other) => Err(ConfigError::Invalid(name, other.into())),
    }
}

/// `true`/`1` or `false`/`0`.
fn flag(name: &'static str, v: Option<String>, default: bool) -> Result<bool, ConfigError> {
    match v.as_deref() {
        None => Ok(default),
        Some("true" | "1") => Ok(true),
        Some("false" | "0") => Ok(false),
        Some(other) => Err(ConfigError::Invalid(name, other.into())),
    }
}

fn number<T>(
    name: &'static str,
    v: Option<String>,
    default: T,
    range: std::ops::RangeInclusive<T>,
) -> Result<T, ConfigError>
where
    T: std::str::FromStr + PartialOrd + std::fmt::Display + Copy,
{
    let Some(raw) = v else { return Ok(default) };
    match raw.parse::<T>() {
        Ok(n) if range.contains(&n) => Ok(n),
        _ => Err(ConfigError::Invalid(
            name,
            format!(
                "{raw:?} is not a number from {} to {}",
                range.start(),
                range.end()
            ),
        )),
    }
}

/// A bare origin `http(s)://host[:port]` (one optional trailing slash), returned without the
/// slash; the host part is a plain host name, IPv4 or bracketed IPv6 address. Catches an
/// `APP_HOST` that was given a scheme, path, port typo or credentials.
fn bare_origin(raw: &str) -> Result<(String, bool, String), ConfigError> {
    let bad = || {
        ConfigError::Invalid(
            "APP_ORIGIN",
            format!(
                "{raw:?} is not a bare origin like https://portal.example.com \
                 (APP_HOST must be a host name only: no scheme, path or credentials)"
            ),
        )
    };
    let lower = raw.to_ascii_lowercase();
    let (https, rest) = if let Some(r) = lower.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = lower.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(bad());
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
        let (h, after) = v6.split_once(']').ok_or_else(bad)?;
        if h.is_empty() || !h.chars().all(|c| c.is_ascii_hexdigit() || c == ':') {
            return Err(bad());
        }
        (
            format!("[{h}]"),
            after.strip_prefix(':').map(str::to_string),
        )
    } else {
        let (h, p) = match rest.split_once(':') {
            Some((h, p)) => (h, Some(p.to_string())),
            None => (rest, None),
        };
        let label_ok = |l: &str| {
            !l.is_empty()
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        };
        if h.is_empty() || !h.split('.').all(label_ok) {
            return Err(bad());
        }
        (h.to_string(), p)
    };
    if let Some(p) = &port
        && !(p.parse::<u16>().is_ok_and(|n| n > 0))
    {
        return Err(bad());
    }
    let origin = raw.strip_suffix('/').unwrap_or(raw).to_string();
    Ok((origin, https, host))
}

/// `http://…` or `https://…` with something after the scheme.
fn http_url(v: &str) -> bool {
    let lower = v.to_ascii_lowercase();
    ["http://", "https://"]
        .iter()
        .any(|p| lower.strip_prefix(p).is_some_and(|rest| !rest.is_empty()))
}

/// Seconds of the api container's 50 s `stop_grace_period` that requests in flight and
/// background sends may use together (the rest is margin for the process to exit).
pub const STOP_BUDGET_SECS: u64 = 45;

fn is_local_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost")
}

/// What [`Config::startup_warnings`] says when Meta sends for real but its webhooks cannot be
/// checked.
pub const NO_WHATSAPP_APP_SECRET: &str = "WHATSAPP_APP_SECRET is not set: every WhatsApp webhook \
     from Meta is refused, so STOP replies are never applied and replies never arrive. Set it to \
     the Meta app's secret.";

impl Config {
    /// Read the environment. Settings that are allowed but leave something silently broken are
    /// said loudly in the log ([`Config::startup_warnings`]); the server still starts.
    pub fn from_env() -> Result<Config, ConfigError> {
        let config = Self::from_lookup(|k| env::var(k).ok())?;
        for w in config.startup_warnings() {
            tracing::error!("config: {w}");
        }
        Ok(config)
    }

    /// Allowed settings that leave something silently broken (round 2, 5.11). Never refused at
    /// start: live would stop working if one were unset.
    pub fn startup_warnings(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        let meta = self.whatsapp_provider == WhatsAppProvider::Meta || self.notify_whatsapp_on;
        if meta && self.whatsapp_app_secret.is_empty() {
            out.push(NO_WHATSAPP_APP_SECRET);
        }
        out
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config, ConfigError> {
        let get = |k: &str| clean(get(k));
        let req = |k: &'static str| get(k).ok_or(ConfigError::Missing(k));
        let opt = |k: &str, default: &str| get(k).unwrap_or_else(|| default.to_string());

        let otp_hmac_secret = req("OTP_HMAC_SECRET")?;
        if otp_hmac_secret.len() < 32 {
            return Err(ConfigError::Invalid(
                "OTP_HMAC_SECRET",
                "must be at least 32 bytes".into(),
            ));
        }
        let email_provider = match opt("EMAIL_PROVIDER", "capture").as_str() {
            "capture" => EmailProvider::Capture,
            "ses" => EmailProvider::Ses,
            other => return Err(ConfigError::Invalid("EMAIL_PROVIDER", other.into())),
        };
        let whatsapp_provider = match opt("WHATSAPP_PROVIDER", "fake").as_str() {
            "fake" => WhatsAppProvider::Fake,
            "meta" => WhatsAppProvider::Meta,
            other => return Err(ConfigError::Invalid("WHATSAPP_PROVIDER", other.into())),
        };
        let trust_proxy = flag("TRUST_PROXY", get("TRUST_PROXY"), false)?;
        let allow_fake_providers =
            flag("ALLOW_FAKE_PROVIDERS", get("ALLOW_FAKE_PROVIDERS"), false)?;
        let (app_origin, https, host) = bare_origin(&req("APP_ORIGIN")?)?;
        let whatsapp_otp_template_language = opt("WHATSAPP_OTP_TEMPLATE_LANGUAGE", "en");
        let storage_provider = match opt("STORAGE_PROVIDER", "s3").as_str() {
            "s3" => StorageProvider::S3,
            "memory" => StorageProvider::Memory,
            other => return Err(ConfigError::Invalid("STORAGE_PROVIDER", other.into())),
        };
        // The S3 settings are read only for `s3`, and then every one is required.
        let s3 = storage_provider == StorageProvider::S3;
        let storage_value = |k: &'static str| -> Result<String, ConfigError> {
            if s3 { req(k) } else { Ok(String::new()) }
        };
        let storage_endpoint = storage_value("STORAGE_ENDPOINT")?;
        let storage_public_endpoint = storage_value("STORAGE_PUBLIC_ENDPOINT")?;
        if s3 {
            for (name, value) in [
                ("STORAGE_ENDPOINT", &storage_endpoint),
                ("STORAGE_PUBLIC_ENDPOINT", &storage_public_endpoint),
            ] {
                if !http_url(value) {
                    return Err(ConfigError::Invalid(
                        name,
                        format!("{value:?} must start with http:// or https://"),
                    ));
                }
            }
        }

        let mut config = Config {
            app_database_url: req("APP_DATABASE_URL")?,
            // The schema owner's credentials are NOT needed to serve requests: only the `migrate`
            // and `bootstrap` commands (and the test-only endpoints) use them. The running API
            // is not given them, so a compromised API process cannot bypass row-level security.
            migrator_database_url: opt("MIGRATOR_DATABASE_URL", ""),
            app_origin,
            // Plan 8 H6: on https the session cookie is `__Host-` prefixed (Secure, Path=/, no
            // Domain: no sub-domain can set or shadow it). Browsers refuse such a cookie
            // without Secure, so plain-http development keeps the bare name.
            session_cookie_name: opt(
                "SESSION_COOKIE_NAME",
                if https {
                    HOST_SESSION_COOKIE
                } else {
                    "xp_session"
                },
            ),
            otp_hmac_secret,
            google_client_id: opt("GOOGLE_CLIENT_ID", ""),
            google_client_secret: opt("GOOGLE_CLIENT_SECRET", ""),
            google_workspace_domain: opt("GOOGLE_WORKSPACE_DOMAIN", ""),
            email_provider,
            ses_region: opt("SES_REGION", ""),
            ses_from: opt("SES_FROM", ""),
            ses_otp_configuration_set: opt("SES_OTP_CONFIGURATION_SET", ""),
            whatsapp_provider,
            whatsapp_phone_number_id: opt("WHATSAPP_PHONE_NUMBER_ID", ""),
            whatsapp_token: opt("WHATSAPP_TOKEN", ""),
            whatsapp_otp_template: opt("WHATSAPP_OTP_TEMPLATE", ""),
            whatsapp_invite_template: opt("WHATSAPP_INVITE_TEMPLATE", "xp_invitation"),
            whatsapp_project_invite_template: opt("WHATSAPP_PROJECT_INVITE_TEMPLATE", ""),
            whatsapp_invite_template_language: opt(
                "WHATSAPP_INVITE_LANGUAGE",
                &whatsapp_otp_template_language,
            ),
            whatsapp_otp_template_language,
            whatsapp_api_version: opt("WHATSAPP_API_VERSION", "v23.0"),
            trust_proxy,
            allow_fake_providers,
            db_pool_size: number("DB_POOL_SIZE", get("DB_POOL_SIZE"), 10, 1..=100)?,
            request_timeout_secs: number(
                "REQUEST_TIMEOUT_SECS",
                get("REQUEST_TIMEOUT_SECS"),
                30,
                1..=300,
            )?,
            shutdown_grace_secs: number(
                "SHUTDOWN_GRACE_SECS",
                get("SHUTDOWN_GRACE_SECS"),
                10,
                0..=120,
            )?,
            share_hold_secs: number(
                "SHARE_HOLD_SECONDS",
                get("SHARE_HOLD_SECONDS"),
                300,
                i64::from(!cfg!(feature = "test-endpoints"))..=3600,
            )?,
            delivery_retry_base_ms: number(
                "DELIVERY_RETRY_BASE_MS",
                get("DELIVERY_RETRY_BASE_MS"),
                2000,
                1..=60_000,
            )?,
            storage_provider,
            storage_endpoint,
            storage_public_endpoint,
            storage_region: storage_value("STORAGE_REGION")?,
            storage_bucket: storage_value("STORAGE_BUCKET")?,
            storage_access_key_id: storage_value("STORAGE_ACCESS_KEY_ID")?,
            storage_secret_access_key: storage_value("STORAGE_SECRET_ACCESS_KEY")?,
            storage_path_style: flag("STORAGE_PATH_STYLE", get("STORAGE_PATH_STYLE"), true)?,
            ses_sns_topic_arn: opt("SES_SNS_TOPIC_ARN", ""),
            aws_ses_account_id: opt("AWS_SES_ACCOUNT_ID", ""),
            whatsapp_app_secret: opt("WHATSAPP_APP_SECRET", ""),
            notify_unsubscribe_secret: opt("NOTIFY_UNSUBSCRIBE_SECRET", ""),
            whatsapp_webhook_verify_token: opt("WHATSAPP_WEBHOOK_VERIFY_TOKEN", ""),
            notify_email_on: on_off("NOTIFY_EMAIL", get("NOTIFY_EMAIL"))?,
            notify_whatsapp_on: on_off("NOTIFY_WHATSAPP", get("NOTIFY_WHATSAPP"))?,
            whatsapp_daily_unique_limit: number(
                "WHATSAPP_DAILY_UNIQUE_LIMIT",
                get("WHATSAPP_DAILY_UNIQUE_LIMIT"),
                250,
                1..=1_000_000,
            )?,
            whatsapp_approved_templates: opt("WHATSAPP_APPROVED_TEMPLATES", "")
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            client_notifications: false,
        };
        // Plan 6 x 7: the studio note's "Also send to the client" is on when Plan 7 sends for
        // real (NOTIFY_EMAIL or NOTIFY_WHATSAPP on). CLIENT_NOTIFICATIONS may only add to that
        // (`on` with both channels off: in-app notices only); `off` with a live channel would
        // hide a working feature and is refused.
        let live = config.notify_email_on || config.notify_whatsapp_on;
        config.client_notifications = match opt("CLIENT_NOTIFICATIONS", "").as_str() {
            "" => live,
            "on" => true,
            "off" if !live => false,
            "off" => {
                return Err(ConfigError::Invalid(
                    "CLIENT_NOTIFICATIONS",
                    "off while NOTIFY_EMAIL or NOTIFY_WHATSAPP is on: leave it unset".into(),
                ));
            }
            other => return Err(ConfigError::Invalid("CLIENT_NOTIFICATIONS", other.into())),
        };
        // Real providers need their settings; refuse to start half-configured.
        if config.email_provider == EmailProvider::Ses {
            for (name, value) in [
                ("SES_REGION", &config.ses_region),
                ("SES_FROM", &config.ses_from),
            ] {
                if value.is_empty() {
                    return Err(ConfigError::Missing(name));
                }
            }
        }
        // WHATSAPP_OTP_TEMPLATE is not needed: without it sign-in codes go by email only
        // (`Config::whatsapp_sign_in`), and WhatsApp still carries invitations and notices.
        if config.whatsapp_provider == WhatsAppProvider::Meta {
            for (name, value) in [
                ("WHATSAPP_PHONE_NUMBER_ID", &config.whatsapp_phone_number_id),
                ("WHATSAPP_TOKEN", &config.whatsapp_token),
            ] {
                if value.is_empty() {
                    return Err(ConfigError::Missing(name));
                }
            }
        }
        // Memory storage keeps every upload in RAM and forgets it on restart: local origins
        // only, whatever ALLOW_FAKE_PROVIDERS says.
        if config.storage_provider == StorageProvider::Memory && !is_local_host(&host) {
            return Err(ConfigError::Invalid(
                "STORAGE_PROVIDER",
                "memory keeps uploads in RAM and loses them on restart; it is allowed only on a \
                 localhost APP_ORIGIN (configure s3)"
                    .into(),
            ));
        }
        // An https page cannot load media from an http storage origin (mixed content).
        if config.storage_provider == StorageProvider::S3
            && https
            && !is_local_host(&host)
            && !config
                .storage_public_endpoint
                .get(..8)
                .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        {
            return Err(ConfigError::Invalid(
                "STORAGE_PUBLIC_ENDPOINT",
                "must be https:// when APP_ORIGIN is https (browsers block http media on an \
                 https page)"
                    .into(),
            ));
        }
        // Browsers drop a `__Host-` cookie that is not Secure, and cookies are Secure only on
        // https (Plan 8 H6).
        if config.session_cookie_name.starts_with("__Host-") && !https {
            return Err(ConfigError::Invalid(
                "SESSION_COOKIE_NAME",
                "a __Host- cookie needs an https APP_ORIGIN".into(),
            ));
        }
        // On a public origin the stand-in providers would answer "sent" and deliver nothing.
        if https && !is_local_host(&host) && !config.allow_fake_providers {
            const WHY: &str = "deliver nothing on a public origin; configure the real provider \
                               or set ALLOW_FAKE_PROVIDERS=1";
            if config.email_provider == EmailProvider::Capture {
                return Err(ConfigError::Invalid(
                    "EMAIL_PROVIDER",
                    format!("capture would {WHY}"),
                ));
            }
            if config.whatsapp_provider == WhatsAppProvider::Fake {
                return Err(ConfigError::Invalid(
                    "WHATSAPP_PROVIDER",
                    format!("fake would {WHY}"),
                ));
            }
        }
        // On a stop, requests in flight may run REQUEST_TIMEOUT_SECS and background sends
        // SHUTDOWN_GRACE_SECS more: together they must end before Docker kills the container
        // (review O3-10). Local runs are not in that container.
        if https
            && !is_local_host(&host)
            && config.request_timeout_secs + config.shutdown_grace_secs > STOP_BUDGET_SECS
        {
            return Err(ConfigError::Invalid(
                "REQUEST_TIMEOUT_SECS",
                format!(
                    "REQUEST_TIMEOUT_SECS + SHUTDOWN_GRACE_SECS is {} s, more than the {STOP_BUDGET_SECS} s \
                     that fit in the api container's stop_grace_period (50 s, deploy/docker-compose.yml)",
                    config.request_timeout_secs + config.shutdown_grace_secs
                ),
            ));
        }
        Ok(config)
    }

    /// The S3 store's settings (meaningful only for [`StorageProvider::S3`]).
    pub fn s3_config(&self) -> storage::S3Config {
        storage::S3Config {
            endpoint: self.storage_endpoint.clone(),
            public_endpoint: self.storage_public_endpoint.clone(),
            region: self.storage_region.clone(),
            bucket: self.storage_bucket.clone(),
            access_key_id: self.storage_access_key_id.clone(),
            secret_access_key: self.storage_secret_access_key.clone(),
            path_style: self.storage_path_style,
        }
    }

    /// Whether the app runs on a public origin (https, not a local host name).
    pub fn public_origin(&self) -> bool {
        bare_origin(&self.app_origin).is_ok_and(|(_, https, host)| https && !is_local_host(&host))
    }

    /// Whether messages on `channel` (`email` / `whatsapp`) go to a stand-in provider on a
    /// public origin (`ALLOW_FAKE_PROVIDERS=1`): nobody receives them, so their deliveries are
    /// recorded as failed (`stand_in_provider`) and staff see "Delivery failed" (review O3-2).
    pub fn delivers_nothing(&self, channel: &str) -> bool {
        let stand_in = match channel {
            "email" => self.email_provider == EmailProvider::Capture,
            _ => self.whatsapp_provider == WhatsAppProvider::Fake,
        };
        stand_in && self.public_origin()
    }

    /// Whether sign-in codes may go by WhatsApp: only with an approved authentication template
    /// (`WHATSAPP_OTP_TEMPLATE`). Without one, codes go by email only and a phone number typed
    /// at sign-in gets the usual answer and no code.
    pub fn whatsapp_sign_in(&self) -> bool {
        !self.whatsapp_otp_template.trim().is_empty()
    }

    /// Whether an invitation's WhatsApp copy can reach anyone: a real provider (or the fake one
    /// off a public origin) and an invitation template.
    pub fn whatsapp_invites(&self) -> bool {
        !self.delivers_nothing("whatsapp") && !self.whatsapp_invite_template.trim().is_empty()
    }

    /// Google sign-in needs the client id and secret and the Workspace domain.
    pub fn google_configured(&self) -> bool {
        !self.google_client_id.is_empty()
            && !self.google_client_secret.is_empty()
            && !self.google_workspace_domain.trim().is_empty()
    }

    /// The OAuth redirect URI registered with Google: `<APP_ORIGIN>/api/auth/google/callback`.
    pub fn google_redirect_uri(&self) -> String {
        format!(
            "{}/api/auth/google/callback",
            self.app_origin.trim_end_matches('/')
        )
    }

    /// The cookie holding an Admin's own session during a preview: the session cookie's name
    /// plus `_admin` (so `__Host-` prefixed on https too).
    pub fn admin_cookie_name(&self) -> String {
        format!("{}_admin", self.session_cookie_name)
    }

    /// Cookies get `Secure` iff the app origin is https (ruling R10).
    pub fn cookie_secure(&self) -> bool {
        self.app_origin
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    }

    /// Fixed values for tests; no environment access.
    pub fn test_default() -> Config {
        let vars: HashMap<&str, &str> = HashMap::from([
            ("APP_DATABASE_URL", "postgres://unused"),
            ("MIGRATOR_DATABASE_URL", "postgres://unused"),
            ("APP_ORIGIN", "http://localhost:5173"),
            ("OTP_HMAC_SECRET", "test-secret-test-secret-test-secret-00"),
            (
                "NOTIFY_UNSUBSCRIBE_SECRET",
                "test-unsubscribe-secret-test-unsubscribe-00",
            ),
            // Retries of failed sends without real waiting.
            ("DELIVERY_RETRY_BASE_MS", "5"),
            // The API tests put a `MemoryStore` into the state themselves.
            ("STORAGE_PROVIDER", "memory"),
        ]);
        match Self::from_lookup(|k| vars.get(k).map(|v| v.to_string())) {
            Ok(c) => c,
            Err(e) => panic!("test config must be valid: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_short_hmac_secret() {
        let r = Config::from_lookup(|k| match k {
            "OTP_HMAC_SECRET" => Some("short".into()),
            _ => Some("x".into()),
        });
        assert!(matches!(r, Err(ConfigError::Invalid("OTP_HMAC_SECRET", _))));
    }

    /// Round 2 (5.11): Meta sending for real without the app secret refuses every webhook in
    /// silence; it is said at start, and the server still starts.
    #[test]
    fn a_missing_whatsapp_app_secret_is_said_at_start() {
        let meta = [
            ("WHATSAPP_PROVIDER", "meta"),
            ("WHATSAPP_PHONE_NUMBER_ID", "123"),
            ("WHATSAPP_OTP_TEMPLATE", "xp_sign_in_code"),
        ];
        let c = Config::from_lookup(lookup(&meta)).unwrap();
        assert_eq!(c.startup_warnings(), vec![NO_WHATSAPP_APP_SECRET]);
        let mut with_secret = meta.to_vec();
        with_secret.push(("WHATSAPP_APP_SECRET", "meta-app-secret"));
        let c = Config::from_lookup(lookup(&with_secret)).unwrap();
        assert!(c.startup_warnings().is_empty());
        // The fake sender needs no webhooks.
        assert!(
            Config::from_lookup(lookup(&[]))
                .unwrap()
                .startup_warnings()
                .is_empty()
        );
    }

    /// No wait at all only where the test endpoints are compiled in.
    #[test]
    fn a_share_waits_five_minutes_unless_told() {
        let hold = |v: Option<&'static str>| {
            let extra: Vec<_> = v.map(|v| ("SHARE_HOLD_SECONDS", v)).into_iter().collect();
            Config::from_lookup(lookup(&extra)).map(|c| c.share_hold_secs)
        };
        assert_eq!(hold(None).ok(), Some(300));
        assert_eq!(hold(Some("1")).ok(), Some(1));
        assert_eq!(hold(Some("0")).is_ok(), cfg!(feature = "test-endpoints"));
        assert!(hold(Some("3601")).is_err() && hold(Some("-1")).is_err());
    }

    fn lookup(extra: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        let mut vars: HashMap<&str, &str> = HashMap::from([
            ("APP_DATABASE_URL", "postgres://xp_app:app-password@db/x"),
            (
                "MIGRATOR_DATABASE_URL",
                "postgres://xp_migrator:mig-password@db/x",
            ),
            ("APP_ORIGIN", "https://portal.xperie.nz"),
            ("OTP_HMAC_SECRET", "hmac-secret-hmac-secret-hmac-secret-0"),
            ("GOOGLE_CLIENT_SECRET", "google-secret-value"),
            ("WHATSAPP_TOKEN", "whatsapp-token-value"),
            // The default capture/fake providers on this public origin need the explicit opt-in.
            ("ALLOW_FAKE_PROVIDERS", "1"),
            (
                "STORAGE_ENDPOINT",
                "https://s3.eu-central-003.backblazeb2.com",
            ),
            (
                "STORAGE_PUBLIC_ENDPOINT",
                "https://s3.eu-central-003.backblazeb2.com",
            ),
            ("STORAGE_REGION", "eu-central-003"),
            ("STORAGE_BUCKET", "xperienz"),
            ("STORAGE_ACCESS_KEY_ID", "key-id"),
            ("STORAGE_SECRET_ACCESS_KEY", "storage-secret-value"),
        ]);
        vars.extend(extra.iter().copied());
        move |k| vars.get(k).map(|v| v.to_string())
    }

    /// Plan 6 x 7: "Also send to the client" follows Plan 7's live sending. Unset, it is on
    /// exactly when email or WhatsApp sending is live; `on` alone keeps it on for in-app notices
    /// (tests, a dry run); `off` while a channel is live is a contradiction and is refused.
    #[test]
    fn client_notifications_follow_live_sending() {
        let cfg = |extra: &[(&'static str, &'static str)]| Config::from_lookup(lookup(extra));
        assert!(!cfg(&[]).unwrap().client_notifications);
        assert!(cfg(&[("NOTIFY_EMAIL", "on")]).unwrap().client_notifications);
        assert!(
            cfg(&[("NOTIFY_WHATSAPP", "on")])
                .unwrap()
                .client_notifications
        );
        assert!(
            cfg(&[("CLIENT_NOTIFICATIONS", "")])
                .map(|c| !c.client_notifications)
                .unwrap()
        );
        assert!(
            cfg(&[("CLIENT_NOTIFICATIONS", "on")])
                .unwrap()
                .client_notifications
        );
        assert!(
            !cfg(&[("CLIENT_NOTIFICATIONS", "off")])
                .unwrap()
                .client_notifications
        );
        assert!(matches!(
            cfg(&[("NOTIFY_EMAIL", "on"), ("CLIENT_NOTIFICATIONS", "off")]),
            Err(ConfigError::Invalid("CLIENT_NOTIFICATIONS", _))
        ));
        assert!(matches!(
            cfg(&[("CLIENT_NOTIFICATIONS", "maybe")]),
            Err(ConfigError::Invalid("CLIENT_NOTIFICATIONS", _))
        ));
    }

    #[test]
    fn the_runtime_does_not_need_the_schema_owner_credentials() {
        let base = lookup(&[]);
        let c = Config::from_lookup(|k| {
            if k == "MIGRATOR_DATABASE_URL" {
                None
            } else {
                base(k)
            }
        })
        .expect("the API must start without the owner URL");
        assert!(c.migrator_database_url.is_empty());
    }

    #[test]
    fn debug_redacts_secrets() {
        let c = Config::from_lookup(lookup(&[])).unwrap();
        let dbg = format!("{c:?}");
        for secret in [
            "hmac-secret",
            "google-secret-value",
            "whatsapp-token-value",
            "app-password",
            "mig-password",
            "storage-secret-value",
        ] {
            assert!(!dbg.contains(secret), "{secret} leaked: {dbg}");
        }
        assert!(dbg.contains("portal.xperie.nz"));
    }

    #[test]
    fn cookie_secure_iff_https_origin() {
        assert!(Config::from_lookup(lookup(&[])).unwrap().cookie_secure());
        assert!(!Config::test_default().cookie_secure());
    }

    #[test]
    fn session_cookie_is_host_prefixed_on_https() {
        let c = Config::from_lookup(lookup(&[])).unwrap();
        assert_eq!(c.session_cookie_name, "__Host-xp_session");
        assert_eq!(c.admin_cookie_name(), "__Host-xp_session_admin");
        let dev = Config::test_default();
        assert_eq!(dev.session_cookie_name, "xp_session");
        assert_eq!(dev.admin_cookie_name(), "xp_session_admin");
        // A __Host- name on plain http would be dropped by every browser: refused at start.
        let r = Config::from_lookup(lookup(&[
            ("APP_ORIGIN", "http://localhost:5173"),
            ("SESSION_COOKIE_NAME", "__Host-xp_session"),
        ]));
        assert!(matches!(
            r,
            Err(ConfigError::Invalid("SESSION_COOKIE_NAME", _))
        ));
    }

    #[test]
    fn real_providers_need_their_settings() {
        let r = Config::from_lookup(lookup(&[("EMAIL_PROVIDER", "ses")]));
        assert!(matches!(r, Err(ConfigError::Missing("SES_REGION"))));
        let ok = Config::from_lookup(lookup(&[
            ("EMAIL_PROVIDER", "ses"),
            ("SES_REGION", "ap-south-1"),
            ("SES_FROM", "codes@xperie.nz"),
        ]));
        assert!(ok.is_ok());
        let r = Config::from_lookup(lookup(&[("WHATSAPP_PROVIDER", "meta")]));
        assert!(matches!(
            r,
            Err(ConfigError::Missing("WHATSAPP_PHONE_NUMBER_ID"))
        ));
        let r = Config::from_lookup(lookup(&[("TRUST_PROXY", "yes")]));
        assert!(matches!(r, Err(ConfigError::Invalid("TRUST_PROXY", _))));
    }

    /// 30 Dec 2026: the studio's Meta account may not have an authentication template. Meta
    /// starts without one, and sign-in codes then go by email only.
    #[test]
    fn meta_starts_without_a_sign_in_template() {
        let meta = [
            ("WHATSAPP_PROVIDER", "meta"),
            ("WHATSAPP_PHONE_NUMBER_ID", "123"),
        ];
        let c = Config::from_lookup(lookup(&meta)).expect("no OTP template is fine");
        assert!(!c.whatsapp_sign_in());
        assert!(c.whatsapp_invites());
        let blank = Config::from_lookup(lookup(&[
            ("WHATSAPP_PROVIDER", "meta"),
            ("WHATSAPP_PHONE_NUMBER_ID", "123"),
            ("WHATSAPP_OTP_TEMPLATE", "  "),
        ]))
        .unwrap();
        assert!(!blank.whatsapp_sign_in());
        let with = Config::from_lookup(lookup(&[
            ("WHATSAPP_PROVIDER", "meta"),
            ("WHATSAPP_PHONE_NUMBER_ID", "123"),
            ("WHATSAPP_OTP_TEMPLATE", "xp_sign_in_code"),
        ]))
        .unwrap();
        assert!(with.whatsapp_sign_in());
        // The fake provider on this public origin reaches nobody: no WhatsApp copy of invitations.
        let fake = Config::from_lookup(lookup(&[])).unwrap();
        assert!(!fake.whatsapp_invites());
    }

    #[test]
    fn google_redirect_uri_and_configuration() {
        let c = Config::from_lookup(lookup(&[])).unwrap();
        assert!(!c.google_configured());
        assert_eq!(
            c.google_redirect_uri(),
            "https://portal.xperie.nz/api/auth/google/callback"
        );
        let c = Config::from_lookup(lookup(&[
            ("GOOGLE_CLIENT_ID", "id"),
            ("GOOGLE_WORKSPACE_DOMAIN", "xperie.nz"),
            ("APP_ORIGIN", "https://portal.xperie.nz/"),
        ]))
        .unwrap();
        assert!(c.google_configured());
        assert_eq!(
            c.google_redirect_uri(),
            "https://portal.xperie.nz/api/auth/google/callback"
        );
    }

    #[test]
    fn test_default_is_valid() {
        let c = Config::test_default();
        assert_eq!(c.session_cookie_name, "xp_session");
        assert_eq!(c.whatsapp_invite_template, "xp_invitation");
        assert_eq!(c.whatsapp_project_invite_template, "");
    }

    #[test]
    fn values_are_trimmed_and_empty_means_unset() {
        let c = Config::from_lookup(lookup(&[
            ("SESSION_COOKIE_NAME", "  "),
            ("EMAIL_PROVIDER", " ses\r"),
            ("SES_REGION", " ap-south-1 "),
            ("SES_FROM", "codes@xperie.nz\n"),
            ("TRUST_PROXY", ""),
        ]))
        .unwrap();
        assert_eq!(c.session_cookie_name, "__Host-xp_session");
        assert_eq!(c.email_provider, EmailProvider::Ses);
        assert_eq!(c.ses_region, "ap-south-1");
        assert_eq!(c.ses_from, "codes@xperie.nz");
        assert!(!c.trust_proxy);
        // A required value that is only whitespace is missing.
        let r = Config::from_lookup(lookup(&[("OTP_HMAC_SECRET", "   ")]));
        assert!(matches!(r, Err(ConfigError::Missing("OTP_HMAC_SECRET"))));
    }

    #[test]
    fn app_origin_must_be_a_bare_origin() {
        for bad in [
            "https://https://portal.xperie.nz",
            "https://portal.xperie.nz/app",
            "https://portal.xperie.nz?x=1",
            "https://user@portal.xperie.nz",
            "portal.xperie.nz",
            "ftp://portal.xperie.nz",
            "https://",
            "https://portal xperie.nz",
        ] {
            let r = Config::from_lookup(lookup(&[("APP_ORIGIN", bad)]));
            assert!(
                matches!(r, Err(ConfigError::Invalid("APP_ORIGIN", _))),
                "{bad} accepted"
            );
        }
        for good in [
            "https://portal.xperie.nz",
            "https://portal.xperie.nz/",
            "http://localhost:5173",
            "http://127.0.0.1:8080",
        ] {
            let c = Config::from_lookup(lookup(&[("APP_ORIGIN", good)])).unwrap();
            assert!(!c.app_origin.ends_with('/'), "{good}");
        }
    }

    #[test]
    fn fake_providers_are_refused_on_a_public_origin() {
        let public = |extra: &[(&'static str, &'static str)]| {
            let base = lookup(extra);
            Config::from_lookup(move |k| {
                if k == "ALLOW_FAKE_PROVIDERS" {
                    None
                } else {
                    base(k)
                }
            })
        };
        let ses = [
            ("EMAIL_PROVIDER", "ses"),
            ("SES_REGION", "ap-south-1"),
            ("SES_FROM", "codes@xperie.nz"),
        ];
        // Fake WhatsApp on https://portal.xperie.nz: refused.
        let r = public(&ses);
        assert!(matches!(
            r,
            Err(ConfigError::Invalid("WHATSAPP_PROVIDER", _))
        ));
        // Capture email: refused.
        let r = public(&[
            ("WHATSAPP_PROVIDER", "meta"),
            ("WHATSAPP_PHONE_NUMBER_ID", "1"),
            ("WHATSAPP_OTP_TEMPLATE", "otp"),
        ]);
        assert!(matches!(r, Err(ConfigError::Invalid("EMAIL_PROVIDER", _))));
        // Allowed explicitly.
        assert!(Config::from_lookup(lookup(&[("ALLOW_FAKE_PROVIDERS", "1")])).is_ok());
        // A local origin may use them.
        assert!(
            Config::from_lookup(lookup(&[
                ("APP_ORIGIN", "https://localhost:8443"),
                ("ALLOW_FAKE_PROVIDERS", "0")
            ]))
            .is_ok()
        );
    }

    #[test]
    fn pool_size_timeouts_and_invite_language() {
        let c = Config::from_lookup(lookup(&[])).unwrap();
        assert_eq!(c.db_pool_size, 10);
        assert_eq!(c.request_timeout_secs, 30);
        assert_eq!(c.shutdown_grace_secs, 10);
        assert_eq!(c.whatsapp_invite_template_language, "en");
        let c = Config::from_lookup(lookup(&[
            ("DB_POOL_SIZE", "25"),
            ("WHATSAPP_OTP_TEMPLATE_LANGUAGE", "en_US"),
        ]))
        .unwrap();
        assert_eq!(c.db_pool_size, 25);
        // The invitation template falls back to the OTP template's language.
        assert_eq!(c.whatsapp_invite_template_language, "en_US");
        let c = Config::from_lookup(lookup(&[("WHATSAPP_INVITE_LANGUAGE", "en_GB")])).unwrap();
        assert_eq!(c.whatsapp_invite_template_language, "en_GB");
        for bad in ["0", "-1", "lots", "1000"] {
            let r = Config::from_lookup(lookup(&[("DB_POOL_SIZE", bad)]));
            assert!(
                matches!(r, Err(ConfigError::Invalid("DB_POOL_SIZE", _))),
                "{bad}"
            );
        }
    }

    #[test]
    fn request_timeout_and_grace_fit_the_containers_stop_period_on_a_public_origin() {
        // deploy/docker-compose.yml gives the api container 50 s to stop (review O3-10).
        let ok = Config::from_lookup(lookup(&[
            ("REQUEST_TIMEOUT_SECS", "35"),
            ("SHUTDOWN_GRACE_SECS", "10"),
        ]));
        assert!(ok.is_ok());
        let r = Config::from_lookup(lookup(&[
            ("REQUEST_TIMEOUT_SECS", "40"),
            ("SHUTDOWN_GRACE_SECS", "10"),
        ]));
        assert!(
            matches!(r, Err(ConfigError::Invalid("REQUEST_TIMEOUT_SECS", _))),
            "{r:?}"
        );
        // Local runs (the browser tests use 120 s) are not bound by the container.
        assert!(
            Config::from_lookup(lookup(&[
                ("APP_ORIGIN", "http://localhost:5173"),
                ("REQUEST_TIMEOUT_SECS", "120"),
            ]))
            .is_ok()
        );
    }

    #[test]
    fn stand_in_providers_deliver_nothing_on_a_public_origin() {
        let c = Config::from_lookup(lookup(&[("ALLOW_FAKE_PROVIDERS", "1")])).unwrap();
        assert_eq!(c.email_provider, EmailProvider::Capture);
        assert!(c.delivers_nothing("email") && c.delivers_nothing("whatsapp"));
        let local = Config::test_default();
        assert!(!local.delivers_nothing("email") && !local.delivers_nothing("whatsapp"));
        let real = Config::from_lookup(lookup(&[
            ("EMAIL_PROVIDER", "ses"),
            ("SES_REGION", "ap-south-1"),
            ("SES_FROM", "codes@xperie.nz"),
            ("ALLOW_FAKE_PROVIDERS", "1"),
        ]))
        .unwrap();
        assert!(!real.delivers_nothing("email") && real.delivers_nothing("whatsapp"));
    }

    #[test]
    fn log_format_text_or_json() {
        assert_eq!(LogFormat::from_lookup(|_| None).unwrap(), LogFormat::Text);
        assert_eq!(
            LogFormat::from_lookup(|_| Some(" json ".into())).unwrap(),
            LogFormat::Json
        );
        assert!(LogFormat::from_lookup(|_| Some("xml".into())).is_err());
    }
}
