//! The notifier's configuration (D13, D14, D17, D29). It reads the same provider names as the
//! API (`EMAIL_PROVIDER`, `WHATSAPP_PROVIDER`, `SES_REGION`, `WHATSAPP_*`) plus its own
//! `NOTIFY_*` keys. **Live sending is off unless `NOTIFY_EMAIL=on` / `NOTIFY_WHATSAPP=on`.**
//! Values are trimmed; an empty value counts as unset. `Debug` never shows a secret or the
//! database URL.

use std::path::PathBuf;

use domain::notify::templates;
use hmac::{Hmac, Mac};
use sha2::Sha256;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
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

#[derive(Clone)]
pub struct NotifierConfig {
    /// `NOTIFIER_DATABASE_URL` (role `xp_notifier`).
    pub database_url: String,
    /// `APP_ORIGIN`: links in messages (`{origin}/n/{id}`).
    pub app_origin: String,
    /// `NOTIFY_EMAIL=on|off` (default off).
    pub email_live: bool,
    /// `NOTIFY_WHATSAPP=on|off` (default off).
    pub whatsapp_live: bool,
    /// `SES_NOTIFY_FROM`: the notification sender (a subdomain of its own, D14).
    pub ses_notify_from: String,
    /// `SES_NOTIFY_CONFIGURATION_SET`.
    pub ses_notify_configuration_set: Option<String>,
    /// `NOTIFY_REPLY_TO`: the studio inbox (until Plan 6's project contact is known).
    pub reply_to: Option<String>,
    /// `WHATSAPP_NOTIFY_LANGUAGE` (default `en`).
    pub whatsapp_language: String,
    /// `WHATSAPP_APPROVED_TEMPLATES` (comma-separated).
    pub approved_templates: Vec<String>,
    /// `WHATSAPP_DAILY_UNIQUE_LIMIT` (default 250): new recipients stop at 90% of it.
    pub daily_unique_limit: u32,
    /// `NOTIFY_SEND_CONCURRENCY` (default 4): provider calls at once.
    pub send_concurrency: usize,
    /// `SES_NOTIFY_MAX_PER_SECOND` (default 5).
    pub email_per_second: u32,
    /// HMAC(NOTIFY_UNSUBSCRIBE_SECRET, "notify-unsubscribe"): signs one-click unsubscribe links.
    pub unsubscribe_key: [u8; 32],
    /// `NOTIFIER_HEARTBEAT_FILE` (default `/tmp/xp-notifier-heartbeat`).
    pub heartbeat_file: PathBuf,
    /// `LOG_FORMAT=json`.
    pub log_json: bool,
    pub email_provider: EmailProvider,
    /// `SES_REGION` (falls back to `AWS_SES_REGION`).
    pub ses_region: String,
    pub whatsapp_provider: WhatsAppProvider,
    pub whatsapp_phone_number_id: String,
    pub whatsapp_token: String,
    pub whatsapp_api_version: String,
    /// `ALLOW_FAKE_PROVIDERS=1`: stand-in providers on a public origin (their sends fail with
    /// `stand_in_provider`, review O3-2).
    pub allow_fake_providers: bool,
    /// `ALERT_FALLBACK_EMAIL` (Plan 8 H7): where `xp-notifier alert` emails directly when the
    /// database cannot take the alert. Comma or semicolon separated.
    pub alert_fallback_to: Vec<String>,
}

impl std::fmt::Debug for NotifierConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const R: &str = "<redacted>";
        f.debug_struct("NotifierConfig")
            .field("database_url", &R)
            .field("app_origin", &self.app_origin)
            .field("email_live", &self.email_live)
            .field("whatsapp_live", &self.whatsapp_live)
            .field("ses_notify_from", &self.ses_notify_from)
            .field(
                "ses_notify_configuration_set",
                &self.ses_notify_configuration_set,
            )
            .field("reply_to", &self.reply_to)
            .field("whatsapp_language", &self.whatsapp_language)
            .field("approved_templates", &self.approved_templates)
            .field("daily_unique_limit", &self.daily_unique_limit)
            .field("send_concurrency", &self.send_concurrency)
            .field("email_per_second", &self.email_per_second)
            .field("unsubscribe_key", &R)
            .field("heartbeat_file", &self.heartbeat_file)
            .field("email_provider", &self.email_provider)
            .field("ses_region", &self.ses_region)
            .field("whatsapp_provider", &self.whatsapp_provider)
            .field("whatsapp_phone_number_id", &self.whatsapp_phone_number_id)
            .field("whatsapp_token", &R)
            .field("whatsapp_api_version", &self.whatsapp_api_version)
            .field("allow_fake_providers", &self.allow_fake_providers)
            .field("alert_fallback_recipients", &self.alert_fallback_to.len())
            .finish()
    }
}

fn clean(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn on_off(name: &'static str, v: Option<String>) -> Result<bool, ConfigError> {
    match v.as_deref() {
        None | Some("off" | "false" | "0") => Ok(false),
        Some("on" | "true" | "1") => Ok(true),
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

/// The key that signs unsubscribe links: HMAC-SHA256(secret, "notify-unsubscribe").
pub fn unsubscribe_key(secret: &str) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length");
    mac.update(b"notify-unsubscribe");
    mac.finalize().into_bytes().into()
}

/// `(https, host)` of a bare `http(s)://host[:port]` origin.
fn origin_parts(origin: &str) -> Option<(bool, String)> {
    let lower = origin.to_ascii_lowercase();
    let (https, rest) = match lower.strip_prefix("https://") {
        Some(r) => (true, r),
        None => (false, lower.strip_prefix("http://")?),
    };
    let rest = rest.trim_end_matches('/');
    let host = if rest.starts_with('[') {
        rest.split_once(']').map(|(h, _)| format!("{h}]"))?
    } else {
        rest.split(':').next()?.to_string()
    };
    (!host.is_empty() && !rest.contains('/')).then_some((https, host))
}

fn is_local_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost")
}

impl NotifierConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |k: &str| clean(get(k));
        let req = |k: &'static str| get(k).ok_or(ConfigError::Missing(k));
        let opt = |k: &str, default: &str| get(k).unwrap_or_else(|| default.to_string());

        // S-4: a secret of its own; the notifier never holds the sign-in code secret.
        let secret = req("NOTIFY_UNSUBSCRIBE_SECRET")?;
        if secret.len() < 32 {
            return Err(ConfigError::Invalid(
                "NOTIFY_UNSUBSCRIBE_SECRET",
                "must be at least 32 bytes".into(),
            ));
        }
        let app_origin = req("APP_ORIGIN")?;
        let (https, host) = origin_parts(&app_origin).ok_or_else(|| {
            ConfigError::Invalid("APP_ORIGIN", format!("{app_origin:?} is not a bare origin"))
        })?;
        let app_origin = app_origin.trim_end_matches('/').to_string();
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
        let allow_fake_providers = match get("ALLOW_FAKE_PROVIDERS").as_deref() {
            None | Some("0" | "false") => false,
            Some("1" | "true") => true,
            Some(other) => return Err(ConfigError::Invalid("ALLOW_FAKE_PROVIDERS", other.into())),
        };
        let approved_templates: Vec<String> = opt("WHATSAPP_APPROVED_TEMPLATES", "")
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let cfg = NotifierConfig {
            database_url: req("NOTIFIER_DATABASE_URL")?,
            app_origin,
            email_live: on_off("NOTIFY_EMAIL", get("NOTIFY_EMAIL"))?,
            whatsapp_live: on_off("NOTIFY_WHATSAPP", get("NOTIFY_WHATSAPP"))?,
            ses_notify_from: opt("SES_NOTIFY_FROM", ""),
            ses_notify_configuration_set: get("SES_NOTIFY_CONFIGURATION_SET"),
            reply_to: get("NOTIFY_REPLY_TO"),
            whatsapp_language: opt("WHATSAPP_NOTIFY_LANGUAGE", "en"),
            approved_templates,
            daily_unique_limit: number(
                "WHATSAPP_DAILY_UNIQUE_LIMIT",
                get("WHATSAPP_DAILY_UNIQUE_LIMIT"),
                250,
                1..=1_000_000,
            )?,
            send_concurrency: number(
                "NOTIFY_SEND_CONCURRENCY",
                get("NOTIFY_SEND_CONCURRENCY"),
                4,
                1..=64,
            )?,
            email_per_second: number(
                "SES_NOTIFY_MAX_PER_SECOND",
                get("SES_NOTIFY_MAX_PER_SECOND"),
                5,
                1..=1000,
            )?,
            unsubscribe_key: unsubscribe_key(&secret),
            heartbeat_file: PathBuf::from(opt(
                "NOTIFIER_HEARTBEAT_FILE",
                "/tmp/xp-notifier-heartbeat",
            )),
            log_json: opt("LOG_FORMAT", "text") == "json",
            email_provider,
            ses_region: get("SES_REGION")
                .or_else(|| get("AWS_SES_REGION"))
                .unwrap_or_default(),
            whatsapp_provider,
            whatsapp_phone_number_id: opt("WHATSAPP_PHONE_NUMBER_ID", ""),
            whatsapp_token: opt("WHATSAPP_TOKEN", ""),
            whatsapp_api_version: opt("WHATSAPP_API_VERSION", "v23.0"),
            allow_fake_providers,
            alert_fallback_to: get("ALERT_FALLBACK_EMAIL")
                .map(|v| crate::alerts::parse_fallback_recipients(&v))
                .unwrap_or_default(),
        };
        if cfg.email_provider == EmailProvider::Ses {
            if cfg.ses_region.is_empty() {
                return Err(ConfigError::Missing("SES_REGION"));
            }
            if cfg.email_live && cfg.ses_notify_from.is_empty() {
                return Err(ConfigError::Missing("SES_NOTIFY_FROM"));
            }
        }
        if cfg.whatsapp_provider == WhatsAppProvider::Meta {
            for (name, value) in [
                ("WHATSAPP_PHONE_NUMBER_ID", &cfg.whatsapp_phone_number_id),
                ("WHATSAPP_TOKEN", &cfg.whatsapp_token),
            ] {
                if value.is_empty() {
                    return Err(ConfigError::Missing(name));
                }
            }
            // D13: an unapproved template is never called in production.
            if cfg.whatsapp_live {
                let missing: Vec<&str> = templates::ALL
                    .iter()
                    .map(|t| t.name)
                    .filter(|n| !cfg.approved_templates.iter().any(|a| a == n))
                    .collect();
                if !missing.is_empty() {
                    return Err(ConfigError::Invalid(
                        "WHATSAPP_APPROVED_TEMPLATES",
                        format!("not approved yet: {}", missing.join(", ")),
                    ));
                }
            }
        }
        // The API's rule: stand-ins deliver nothing on a public origin.
        if https && !is_local_host(&host) && !cfg.allow_fake_providers {
            if cfg.email_provider == EmailProvider::Capture {
                return Err(ConfigError::Invalid(
                    "EMAIL_PROVIDER",
                    "capture would deliver nothing on a public origin".into(),
                ));
            }
            if cfg.whatsapp_provider == WhatsAppProvider::Fake {
                return Err(ConfigError::Invalid(
                    "WHATSAPP_PROVIDER",
                    "fake would deliver nothing on a public origin".into(),
                ));
            }
        }
        Ok(cfg)
    }

    /// The configuration tests and the drain endpoint use: both channels live (the senders are
    /// fakes), the notification sender, configuration set and studio inbox of the fixtures.
    pub fn for_tests(origin: &str) -> Self {
        NotifierConfig {
            database_url: String::new(),
            app_origin: origin.trim_end_matches('/').to_string(),
            email_live: true,
            whatsapp_live: true,
            ses_notify_from: "updates@mail.xperie.nz".into(),
            ses_notify_configuration_set: Some("xp-notify".into()),
            reply_to: Some("studio@xperie.nz".into()),
            whatsapp_language: "en".into(),
            approved_templates: templates::ALL.iter().map(|t| t.name.to_string()).collect(),
            daily_unique_limit: 250,
            send_concurrency: 4,
            email_per_second: 1000,
            unsubscribe_key: unsubscribe_key("test-secret-test-secret-test-secret!"),
            heartbeat_file: std::env::temp_dir().join("xp-notifier-heartbeat-test"),
            log_json: false,
            email_provider: EmailProvider::Capture,
            ses_region: String::new(),
            whatsapp_provider: WhatsAppProvider::Fake,
            whatsapp_phone_number_id: String::new(),
            whatsapp_token: String::new(),
            whatsapp_api_version: "v23.0".into(),
            allow_fake_providers: false,
            alert_fallback_to: Vec::new(),
        }
    }

    /// Whether the app runs on a public origin (https, not a local host name).
    pub fn public_origin(&self) -> bool {
        origin_parts(&self.app_origin).is_some_and(|(https, host)| https && !is_local_host(&host))
    }

    /// Whether `email` / `whatsapp` goes to a stand-in provider on a public origin: such sends
    /// fail with `stand_in_provider`, never "sent" (O3-2).
    pub fn stand_in(&self, email: bool) -> bool {
        let fake = if email {
            self.email_provider == EmailProvider::Capture
        } else {
            self.whatsapp_provider == WhatsAppProvider::Fake
        };
        fake && self.public_origin()
    }

    /// New WhatsApp recipients stop at 90% of the daily unique limit (D17).
    pub fn whatsapp_unique_cap(&self) -> u32 {
        self.daily_unique_limit.saturating_mul(9) / 10
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let mut m: HashMap<String, String> = [
            (
                "NOTIFY_UNSUBSCRIBE_SECRET",
                "fedcba9876543210fedcba9876543210",
            ),
            ("APP_ORIGIN", "http://localhost:5173"),
            ("NOTIFIER_DATABASE_URL", "postgres://xp_notifier@db/x"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        for (k, v) in pairs {
            m.insert(k.to_string(), v.to_string());
        }
        move |k| m.get(k).cloned()
    }

    #[test]
    fn live_sending_is_off_by_default() {
        let c = NotifierConfig::from_lookup(lookup(&[])).unwrap();
        assert!(!c.email_live && !c.whatsapp_live);
        assert_eq!(c.daily_unique_limit, 250);
        assert_eq!(c.whatsapp_unique_cap(), 225);
        assert_eq!(c.send_concurrency, 4);
        assert_eq!(c.email_per_second, 5);
        assert_eq!(c.whatsapp_language, "en");
        let on = NotifierConfig::from_lookup(lookup(&[
            ("NOTIFY_EMAIL", "on"),
            ("NOTIFY_WHATSAPP", " on "),
        ]))
        .unwrap();
        assert!(on.email_live && on.whatsapp_live);
        assert!(matches!(
            NotifierConfig::from_lookup(lookup(&[("NOTIFY_EMAIL", "yes")])),
            Err(ConfigError::Invalid("NOTIFY_EMAIL", _))
        ));
    }

    #[test]
    fn meta_live_needs_every_template_approved() {
        let base = [
            ("WHATSAPP_PROVIDER", "meta"),
            ("WHATSAPP_PHONE_NUMBER_ID", "123"),
            ("WHATSAPP_TOKEN", "t"),
            ("NOTIFY_WHATSAPP", "on"),
        ];
        let r = NotifierConfig::from_lookup(lookup(&base));
        assert!(matches!(
            r,
            Err(ConfigError::Invalid("WHATSAPP_APPROVED_TEMPLATES", _))
        ));
        let all: Vec<&str> = templates::ALL.iter().map(|t| t.name).collect();
        let joined = all.join(",");
        let mut ok = base.to_vec();
        ok.push(("WHATSAPP_APPROVED_TEMPLATES", &joined));
        assert!(NotifierConfig::from_lookup(lookup(&ok)).is_ok());
        // Off: templates need not be approved yet.
        let off = [
            ("WHATSAPP_PROVIDER", "meta"),
            ("WHATSAPP_PHONE_NUMBER_ID", "123"),
            ("WHATSAPP_TOKEN", "t"),
        ];
        assert!(NotifierConfig::from_lookup(lookup(&off)).is_ok());
    }

    #[test]
    fn ses_live_needs_the_notification_sender() {
        let r = NotifierConfig::from_lookup(lookup(&[
            ("EMAIL_PROVIDER", "ses"),
            ("SES_REGION", "ap-south-1"),
            ("NOTIFY_EMAIL", "on"),
        ]));
        assert_eq!(r.err(), Some(ConfigError::Missing("SES_NOTIFY_FROM")));
    }

    #[test]
    fn stand_ins_on_a_public_origin() {
        let r = NotifierConfig::from_lookup(lookup(&[("APP_ORIGIN", "https://portal.xperie.nz")]));
        assert!(matches!(r, Err(ConfigError::Invalid("EMAIL_PROVIDER", _))));
        let c = NotifierConfig::from_lookup(lookup(&[
            ("APP_ORIGIN", "https://portal.xperie.nz"),
            ("ALLOW_FAKE_PROVIDERS", "1"),
        ]))
        .unwrap();
        assert!(c.stand_in(true) && c.stand_in(false));
        let local = NotifierConfig::from_lookup(lookup(&[])).unwrap();
        assert!(!local.stand_in(true));
    }

    #[test]
    fn unsubscribe_links_have_a_secret_of_their_own() {
        // S-4: the notifier never holds the sign-in code secret.
        let c = NotifierConfig::from_lookup(lookup(&[])).unwrap();
        assert_eq!(
            c.unsubscribe_key,
            unsubscribe_key("fedcba9876543210fedcba9876543210")
        );
        let no_secret = |k: &str| {
            (k != "NOTIFY_UNSUBSCRIBE_SECRET")
                .then(|| lookup(&[("OTP_HMAC_SECRET", "0123456789abcdef0123456789abcdef")])(k))
                .flatten()
        };
        assert_eq!(
            NotifierConfig::from_lookup(no_secret).err(),
            Some(ConfigError::Missing("NOTIFY_UNSUBSCRIBE_SECRET"))
        );
        assert!(matches!(
            NotifierConfig::from_lookup(lookup(&[("NOTIFY_UNSUBSCRIBE_SECRET", "short")])),
            Err(ConfigError::Invalid("NOTIFY_UNSUBSCRIBE_SECRET", _))
        ));
    }

    #[test]
    fn debug_redacts_secrets() {
        let c = NotifierConfig::from_lookup(lookup(&[("WHATSAPP_TOKEN", "sekrit")])).unwrap();
        let s = format!("{c:?}");
        assert!(!s.contains("sekrit") && !s.contains("postgres://"));
    }
}
