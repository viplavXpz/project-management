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

#[derive(Debug, Clone)]
pub struct Config {
    /// Runtime connection (role `xp_app`, subject to RLS).
    pub app_database_url: String,
    /// Owner connection used only to run migrations.
    pub migrator_database_url: String,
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
    pub studio_timezone: String,
}

impl Config {
    pub fn from_env() -> Result<Config, ConfigError> {
        Self::from_lookup(|k| env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config, ConfigError> {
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

        Ok(Config {
            app_database_url: req("APP_DATABASE_URL")?,
            migrator_database_url: req("MIGRATOR_DATABASE_URL")?,
            app_origin: req("APP_ORIGIN")?,
            session_cookie_name: opt("SESSION_COOKIE_NAME", "xp_session"),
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
            studio_timezone: opt("STUDIO_TIMEZONE", "Asia/Kolkata"),
        })
    }

    /// Fixed values for tests; no environment access.
    pub fn test_default() -> Config {
        let vars: HashMap<&str, &str> = HashMap::from([
            ("APP_DATABASE_URL", "postgres://unused"),
            ("MIGRATOR_DATABASE_URL", "postgres://unused"),
            ("APP_ORIGIN", "http://localhost:5173"),
            ("OTP_HMAC_SECRET", "test-secret-test-secret-test-secret-00"),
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

    #[test]
    fn test_default_is_valid() {
        let c = Config::test_default();
        assert_eq!(c.session_cookie_name, "xp_session");
        assert_eq!(c.studio_timezone, "Asia/Kolkata");
    }
}
