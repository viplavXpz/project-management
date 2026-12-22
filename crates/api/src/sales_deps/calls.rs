//! Calling provider settings (Exotel) (lane C). Read from the environment here, never in
//! `config.rs`; tests use [`CallsDeps::fake`].
//!
//! Variables (names as in the old CRM): `EXOTEL_VOIP_ACCOUNT_SID`, `_CUSTOMER_ID`,
//! `_CUSTOMER_SECRET`, `_API_KEY`, `_API_TOKEN`, `_APP_ID`, `_APP_SECRET`, `_VIRTUAL_NUMBER`,
//! `_WEBHOOK_KEY`; optional `_BASE_URL`, `_WSS_HOST`, `_VOICE_BASE_URL`, `_CCM_BASE_URL`, `_INBOUND_DEST_FORMAT`
//! (`sip` | `sipuser` | `appuser`, how an incoming call names a browser) and `_SIP_KEY` (hex key
//! that turns the SIP secret Exotel returns into the one the browser needs; Exotel's own SDK
//! publishes it). With the required ones missing, calling is off and reps keep "Call from my
//! phone".

use std::sync::Arc;

use providers::calls::{CallProvider, ExotelCalls, ExotelConfig, FakeCalls, SecretDecoder};

/// How an incoming call's dynamic answer names a browser (unknown until the incoming trial).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DestFormat {
    /// `sip:<user>`
    #[default]
    Sip,
    /// `<user>`
    SipUser,
    /// The rep's Exotel user (their email).
    AppUser,
    /// No browser steps: the owner's mobile only (the fallback if Exotel cannot ring a browser).
    MobileOnly,
}

impl DestFormat {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "sipuser" => DestFormat::SipUser,
            "appuser" => DestFormat::AppUser,
            "mobile-only" | "mobile_only" => DestFormat::MobileOnly,
            _ => DestFormat::Sip,
        }
    }
}

#[derive(Clone, Default)]
pub struct CallsDeps {
    /// The provider; `None` when calling is not configured.
    pub provider: Option<Arc<dyn CallProvider>>,
    /// The scripted stand-in, when `provider` is it (tests and the browser-test server).
    pub fake: Option<FakeCalls>,
    /// The secret in the address of Exotel's callbacks (they are not signed).
    pub webhook_key: String,
    pub dest_format: DestFormat,
    /// The names of the required variables that are not set (never their values).
    pub missing: Vec<&'static str>,
}

/// The variables calling needs; without any of them calling is off.
pub const REQUIRED: [&str; 8] = [
    "EXOTEL_VOIP_ACCOUNT_SID",
    "EXOTEL_VOIP_CUSTOMER_ID",
    "EXOTEL_VOIP_API_KEY",
    "EXOTEL_VOIP_API_TOKEN",
    "EXOTEL_VOIP_APP_ID",
    "EXOTEL_VOIP_APP_SECRET",
    "EXOTEL_VOIP_WEBHOOK_KEY",
    // Exotel sends the SIP password encrypted; without this key the browser cannot register.
    "EXOTEL_VOIP_SIP_KEY",
];

/// The required variables `get` does not give (or gives blank), by name. Never their values.
pub fn missing_settings(get: impl Fn(&str) -> Option<String>) -> Vec<&'static str> {
    REQUIRED
        .into_iter()
        .filter(|k| get(k).is_none_or(|v| v.trim().is_empty()))
        .collect()
}

/// The key a test (and the browser-test server) puts in the callback address.
pub const FAKE_WEBHOOK_KEY: &str = "test-calls-key";

impl CallsDeps {
    pub fn from_env() -> Self {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// [`Self::from_env`] over any lookup (unit-testable).
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let var = |k: &str| {
            get(&format!("EXOTEL_VOIP_{k}"))
                .map(|v| v.trim().to_string())
                .unwrap_or_default()
        };
        let cfg = ExotelConfig {
            account_sid: var("ACCOUNT_SID"),
            customer_id: var("CUSTOMER_ID"),
            customer_secret: var("CUSTOMER_SECRET"),
            api_key: var("API_KEY"),
            api_token: var("API_TOKEN"),
            app_id: var("APP_ID"),
            app_secret: var("APP_SECRET"),
            virtual_number: var("VIRTUAL_NUMBER"),
            base_url: var("BASE_URL"),
            wss_host: var("WSS_HOST"),
            voice_base_url: var("VOICE_BASE_URL"),
            ccm_base_url: var("CCM_BASE_URL"),
        };
        let webhook_key = var("WEBHOOK_KEY");
        let missing = missing_settings(&get);
        if !missing.is_empty() {
            // The browser-test server has no Exotel: it calls through the scripted fake.
            #[cfg(feature = "test-endpoints")]
            return Self::fake();
            #[cfg(not(feature = "test-endpoints"))]
            return Self {
                missing,
                ..Self::default()
            };
        }
        let decoder = sip_secret_decoder(&var("SIP_KEY"));
        CallsDeps {
            provider: Some(Arc::new(ExotelCalls::new(cfg, decoder))),
            fake: None,
            webhook_key,
            dest_format: DestFormat::parse(&var("INBOUND_DEST_FORMAT")),
            missing: Vec::new(),
        }
    }

    pub fn fake() -> Self {
        let fake = FakeCalls::new();
        CallsDeps {
            provider: Some(Arc::new(fake.clone())),
            fake: Some(fake),
            webhook_key: FAKE_WEBHOOK_KEY.into(),
            dest_format: DestFormat::Sip,
            missing: Vec::new(),
        }
    }

    /// Calling is configured.
    pub fn on(&self) -> bool {
        self.provider.is_some()
    }
}

fn hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// Exotel's SIP secret layout: 32 hex characters of IV, then the ciphertext in hex; AES-256 in
/// CFB mode with 128-bit segments, no padding (what Exotel's CRM SDK does). Without a key the
/// secret is passed on as Exotel gave it.
pub fn sip_secret_decoder(key_hex: &str) -> SecretDecoder {
    let key = hex(key_hex).filter(|k| k.len() == 32);
    Arc::new(move |enc: &str| match &key {
        None => Ok(enc.to_string()),
        Some(key) => decrypt_cfb(key, enc),
    })
}

fn decrypt_cfb(key: &[u8], enc: &str) -> Result<String, String> {
    use aes_gcm::aes::Aes256;
    use aes_gcm::aes::cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};
    let enc = enc.trim();
    if enc.len() <= 32 {
        return Err("not in the expected format".into());
    }
    let iv = hex(&enc[..32]).ok_or("not in the expected format")?;
    let data = hex(&enc[32..]).ok_or("not in the expected format")?;
    let cipher = Aes256::new_from_slice(key).map_err(|_| "bad key")?;
    let mut prev = iv;
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(16) {
        let mut block = GenericArray::clone_from_slice(&prev);
        cipher.encrypt_block(&mut block);
        out.extend(chunk.iter().zip(block.iter()).map(|(c, k)| c ^ k));
        prev = chunk.to_vec();
        prev.resize(16, 0);
    }
    String::from_utf8(out).map_err(|_| "not text".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encrypt_cfb(key: &[u8], iv: &[u8], plain: &str) -> String {
        use aes_gcm::aes::Aes256;
        use aes_gcm::aes::cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};
        let cipher = Aes256::new_from_slice(key).unwrap();
        let mut prev = iv.to_vec();
        let mut out = Vec::new();
        for chunk in plain.as_bytes().chunks(16) {
            let mut block = GenericArray::clone_from_slice(&prev);
            cipher.encrypt_block(&mut block);
            let c: Vec<u8> = chunk.iter().zip(block.iter()).map(|(p, k)| p ^ k).collect();
            out.extend(&c);
            prev = c;
            prev.resize(16, 0);
        }
        let h = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        format!("{}{}", h(iv), h(&out))
    }

    #[test]
    fn the_sip_secret_round_trips_through_cfb() {
        let key = [7u8; 32];
        let key_hex: String = key.iter().map(|x| format!("{x:02x}")).collect();
        let iv = [3u8; 16];
        let enc = encrypt_cfb(&key, &iv, "s3cret-Passw0rd!-and-more");
        let decode = sip_secret_decoder(&key_hex);
        assert_eq!(decode(&enc).unwrap(), "s3cret-Passw0rd!-and-more");
        assert!(decode("abcd").is_err());
        assert!(decode("not hex at all, definitely not hex 123456").is_err());
        // No key: passed on as given.
        assert_eq!(sip_secret_decoder("")("plain").unwrap(), "plain");
    }

    #[test]
    fn calling_is_off_until_every_required_variable_is_set() {
        let none = CallsDeps::from_lookup(|_| None);
        #[cfg(not(feature = "test-endpoints"))]
        assert!(!none.on());
        #[cfg(feature = "test-endpoints")]
        assert!(none.fake.is_some());
        let all = |k: &str| match k {
            "EXOTEL_VOIP_INBOUND_DEST_FORMAT" => Some("appuser".to_string()),
            k if k.starts_with("EXOTEL_VOIP_") => Some("x".to_string()),
            _ => None,
        };
        let on = CallsDeps::from_lookup(all);
        assert!(on.on() && on.fake.is_none());
        assert_eq!(on.webhook_key, "x");
        assert_eq!(on.dest_format, DestFormat::AppUser);
        assert!(on.missing.is_empty());
    }

    #[test]
    fn the_setup_checklist_knows_every_required_name() {
        // `domain::setup` writes a setting's name into a detail only if it is one of its own
        // `SETTING_NAMES`: a required name missing there would be dropped from "Missing on the
        // server".
        for name in REQUIRED {
            assert!(
                domain::setup::SETTING_NAMES.contains(&name),
                "{name} is required by calling but not in domain::setup::SETTING_NAMES"
            );
        }
    }

    #[test]
    fn the_missing_variables_are_named_never_valued() {
        assert_eq!(missing_settings(|_| None), REQUIRED.to_vec());
        let some = |k: &str| match k {
            "EXOTEL_VOIP_ACCOUNT_SID" => Some("AC123".to_string()),
            "EXOTEL_VOIP_API_KEY" => Some("   ".to_string()),
            k if k.starts_with("EXOTEL_VOIP_APP") => Some("x".to_string()),
            _ => None,
        };
        assert_eq!(
            missing_settings(some),
            [
                "EXOTEL_VOIP_CUSTOMER_ID",
                "EXOTEL_VOIP_API_KEY",
                "EXOTEL_VOIP_API_TOKEN",
                "EXOTEL_VOIP_WEBHOOK_KEY",
                "EXOTEL_VOIP_SIP_KEY"
            ]
        );
        #[cfg(not(feature = "test-endpoints"))]
        {
            let off = CallsDeps::from_lookup(some);
            assert!(!off.on());
            assert_eq!(off.missing.len(), 5);
        }
    }
}
