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

/// Runtime configuration. `Debug` redacts the secrets (`otp_hmac_secret`,
/// `google_client_secret`, `whatsapp_token`) and the database URLs (which embed passwords).
#[derive(Clone)]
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
    /// Approved WhatsApp utility template for invitations (params: inviter name, sign-in link).
    pub whatsapp_invite_template: String,
    /// Language code of the approved OTP template (e.g. `en`, `en_US`).
    pub whatsapp_otp_template_language: String,
    /// Graph API version for the WhatsApp Cloud API (e.g. `v23.0`).
    pub whatsapp_api_version: String,
    pub studio_timezone: String,
    /// Trust the rightmost `X-Forwarded-For` entry as the client IP (set when the API runs
    /// behind the Caddy reverse proxy; never when it is reachable directly).
    pub trust_proxy: bool,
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
                "whatsapp_otp_template_language",
                &self.whatsapp_otp_template_language,
            )
            .field("whatsapp_api_version", &self.whatsapp_api_version)
            .field("studio_timezone", &self.studio_timezone)
            .field("trust_proxy", &self.trust_proxy)
            .finish()
    }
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

        let trust_proxy = match opt("TRUST_PROXY", "false").as_str() {
            "true" | "1" => true,
            "false" | "0" => false,
            other => return Err(ConfigError::Invalid("TRUST_PROXY", other.into())),
        };
        let config = Config {
            app_database_url: req("APP_DATABASE_URL")?,
            // The schema owner's credentials are NOT needed to serve requests: only the `migrate`
            // and `bootstrap` commands (and the test-only endpoints) use them. The running API
            // is not given them, so a compromised API process cannot bypass row-level security.
            migrator_database_url: opt("MIGRATOR_DATABASE_URL", ""),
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
            whatsapp_invite_template: opt("WHATSAPP_INVITE_TEMPLATE", "xp_invitation"),
            whatsapp_otp_template_language: opt("WHATSAPP_OTP_TEMPLATE_LANGUAGE", "en"),
            whatsapp_api_version: opt("WHATSAPP_API_VERSION", "v23.0"),
            studio_timezone: opt("STUDIO_TIMEZONE", "Asia/Kolkata"),
            trust_proxy,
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
        if config.whatsapp_provider == WhatsAppProvider::Meta {
            for (name, value) in [
                ("WHATSAPP_PHONE_NUMBER_ID", &config.whatsapp_phone_number_id),
                ("WHATSAPP_TOKEN", &config.whatsapp_token),
                ("WHATSAPP_OTP_TEMPLATE", &config.whatsapp_otp_template),
            ] {
                if value.is_empty() {
                    return Err(ConfigError::Missing(name));
                }
            }
        }
        Ok(config)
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
        ]);
        vars.extend(extra.iter().copied());
        move |k| vars.get(k).map(|v| v.to_string())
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
        assert_eq!(c.studio_timezone, "Asia/Kolkata");
        assert_eq!(c.whatsapp_invite_template, "xp_invitation");
    }
}
