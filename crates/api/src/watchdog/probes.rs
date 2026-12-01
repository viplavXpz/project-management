//! What the watchdog looks at from outside the database: the API and web health, the Docker
//! disk, the TLS certificate. Everything here is I/O; the verdicts are in [`super::checks`].

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::net::TcpStream;
use x509_cert::Certificate;
use x509_cert::der::Decode;

use super::checks::SiteProbe;

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// `GET url` answers 200 within five seconds.
async fn answers(http: &reqwest::Client, url: &str) -> bool {
    matches!(http.get(url).send().await, Ok(r) if r.status().as_u16() == 200)
}

/// The API's readiness (`/api/health/ready`: database and storage) and the web app's sign-in
/// page (it needs no API call, as the container health check).
pub async fn site(http: &reqwest::Client, api_url: &str, web_url: &str) -> SiteProbe {
    let api = format!("{}/api/health/ready", api_url.trim_end_matches('/'));
    let web = format!("{}/sign-in", web_url.trim_end_matches('/'));
    let (api_ok, web_ok) = tokio::join!(answers(http, &api), answers(http, &web));
    SiteProbe { api_ok, web_ok }
}

pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(PROBE_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap_or_default()
}

/// Free and total bytes of the file system holding `path` (inside the container this is the
/// Docker disk: the root file system sits on it). `None` when it cannot be read.
pub fn disk(path: &str) -> Option<(i64, i64)> {
    let free = fs2::available_space(path).ok()?;
    let total = fs2::total_space(path).ok()?;
    Some((i64::try_from(free).ok()?, i64::try_from(total).ok()?.max(1)))
}

/// A verifier that accepts any certificate: the probe wants the certificate's end date, not a
/// trust decision (an expired one must still be read).
#[derive(Debug)]
struct AcceptAny(Arc<CryptoProvider>);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// The end date (`notAfter`) of the certificate served at `addr` (`caddy:443`) for `host`
/// (SNI). `None` when it cannot be read.
pub async fn tls_not_after(addr: &str, host: &str) -> Option<DateTime<Utc>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let name = ServerName::try_from(host.to_string()).ok()?;
    let run = async {
        let tcp = TcpStream::connect(addr).await.ok()?;
        let tls = connector.connect(name, tcp).await.ok()?;
        let (_, conn) = tls.get_ref();
        let der = conn.peer_certificates()?.first()?.clone();
        not_after(der.as_ref())
    };
    tokio::time::timeout(PROBE_TIMEOUT, run)
        .await
        .ok()
        .flatten()
}

/// `notAfter` of a DER certificate.
pub fn not_after(der: &[u8]) -> Option<DateTime<Utc>> {
    let cert = Certificate::from_der(der).ok()?;
    let secs = cert
        .tbs_certificate
        .validity
        .not_after
        .to_unix_duration()
        .as_secs();
    DateTime::from_timestamp(i64::try_from(secs).ok()?, 0)
}
