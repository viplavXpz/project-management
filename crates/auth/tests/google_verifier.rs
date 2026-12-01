//! The real `GoogleVerifier` against a local mock of Google's token and JWKS endpoints:
//! code exchange parameters, RS256 signature verification, key caching and rejection of
//! forged / confused tokens. (Not verified against the real Google: see the Task 7 report.)

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use auth::google::{
    ClaimError, Expected, GoogleError, GoogleVerifier, GoogleVerifierConfig, ISSUER,
    IdTokenVerifier, validate_claims,
};
use axum::{Form, Json, Router, extract::State, http::StatusCode, routing::get, routing::post};
use chrono::{TimeZone, Utc};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{Value, json};

const KEY_A: &str = include_str!("fixtures/test_key_a.pem");
const KEY_B: &str = include_str!("fixtures/test_key_b.pem");
const N_A: &str = "10gCbOZMZuXVYScc0IfQzm_YUYVDs-irhRiCWP9uOmjYpVk4a_wGLpfz04nqWnTf8xR-xmW9nNyN17H1KDTNd_qV2dEm2SFiROMP8KBHu86MTfFGOo5h8ssDNtQI2yQ-q-zqC0w6nVDTlwsxjHSOS_rPpQTzRWB58dk6ulUC5C9LBgodd7URk3sQvuCzFCRf_hvjmpPhix56Fx_hot-nSQSBZf4xSbBSeomvXbs4sKdvIN_hePkpWUC12r835ZTLrEtfcc017ghW-eiu0xbs-qSi33gcj98AHwhEYqZKMKV0ylkqU40PlC--7rWx1PqDYFyaBMzO5TmDewPRGpcRTw";
const CLIENT_ID: &str = "client-1.apps.googleusercontent.com";
const REDIRECT: &str = "https://portal.xperie.nz/api/auth/google/callback";

#[derive(Default)]
struct Mock {
    /// The `id_token` the token endpoint returns (`None`: respond 400).
    id_token: Mutex<Option<String>>,
    /// Body of the JWKS endpoint (`None`: respond 500).
    jwks: Mutex<Option<Value>>,
    token_hits: Mutex<Vec<HashMap<String, String>>>,
    jwks_hits: Mutex<u32>,
}

async fn token(
    State(m): State<Arc<Mock>>,
    Form(f): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    m.token_hits.lock().unwrap().push(f);
    match m.id_token.lock().unwrap().clone() {
        Some(t) => (
            StatusCode::OK,
            Json(json!({"id_token": t, "access_token": "x"})),
        ),
        None => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_grant"})),
        ),
    }
}

async fn jwks(State(m): State<Arc<Mock>>) -> (StatusCode, Json<Value>) {
    *m.jwks_hits.lock().unwrap() += 1;
    match m.jwks.lock().unwrap().clone() {
        Some(j) => (StatusCode::OK, Json(j)),
        None => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({}))),
    }
}

fn jwk(kid: &str, n: &str) -> Value {
    json!({"kty": "RSA", "alg": "RS256", "use": "sig", "kid": kid, "n": n, "e": "AQAB"})
}

async fn setup() -> (Arc<Mock>, GoogleVerifier) {
    let mock = Arc::new(Mock::default());
    *mock.jwks.lock().unwrap() = Some(json!({"keys": [jwk("kid-a", N_A)]}));
    let app = Router::new()
        .route("/token", post(token))
        .route("/certs", get(jwks))
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let verifier = GoogleVerifier::new(GoogleVerifierConfig {
        client_id: CLIENT_ID.into(),
        client_secret: "the-client-secret".into(),
        redirect_uri: REDIRECT.into(),
        token_endpoint: format!("http://{addr}/token"),
        jwks_endpoint: format!("http://{addr}/certs"),
    })
    .unwrap();
    (mock, verifier)
}

fn claims_json(exp: i64) -> Value {
    json!({
        "iss": ISSUER, "aud": CLIENT_ID, "azp": CLIENT_ID, "exp": exp, "iat": exp - 3600,
        "nonce": "n-1", "sub": "1122334455", "email": "Meera@Xperie.nz",
        "email_verified": true, "hd": "xperie.nz"
    })
}

fn sign(claims: &Value, kid: Option<&str>, pem: &str) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = kid.map(str::to_string);
    jsonwebtoken::encode(
        &header,
        claims,
        &EncodingKey::from_rsa_pem(pem.as_bytes()).unwrap(),
    )
    .unwrap()
}

fn now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
}

fn exp_ok() -> i64 {
    now().timestamp() + 3600
}

#[tokio::test]
async fn valid_token_verifies_and_exchange_sends_pkce_and_secret() {
    let (mock, v) = setup().await;
    *mock.id_token.lock().unwrap() = Some(sign(&claims_json(exp_ok()), Some("kid-a"), KEY_A));

    let c = v.verify_code("the-code", "the-verifier").await.unwrap();
    assert_eq!(c.sub, "1122334455");
    assert_eq!(c.hd.as_deref(), Some("xperie.nz"));

    let hits = mock.token_hits.lock().unwrap().clone();
    assert_eq!(hits.len(), 1);
    let f = &hits[0];
    assert_eq!(f["grant_type"], "authorization_code");
    assert_eq!(f["code"], "the-code");
    assert_eq!(f["code_verifier"], "the-verifier");
    assert_eq!(f["client_id"], CLIENT_ID);
    assert_eq!(f["client_secret"], "the-client-secret");
    assert_eq!(f["redirect_uri"], REDIRECT);

    // The verified claims then pass the shared policy.
    let id = validate_claims(
        &c,
        &Expected {
            client_id: CLIENT_ID,
            workspace_domain: "xperie.nz",
            nonce: "n-1",
        },
        now(),
    )
    .unwrap();
    assert_eq!(id.sub, "1122334455");
    assert_eq!(id.email, "meera@xperie.nz");
}

#[tokio::test]
async fn expiry_is_judged_by_the_injected_clock_not_the_library() {
    let (mock, v) = setup().await;
    // Expired in 2026-12 terms, but far in the future of any wall clock before 2001... and
    // already past for the injected clock.
    let exp = now().timestamp() - 1;
    *mock.id_token.lock().unwrap() = Some(sign(&claims_json(exp), Some("kid-a"), KEY_A));
    let c = v.verify_code("c", "v").await.unwrap();
    let r = validate_claims(
        &c,
        &Expected {
            client_id: CLIENT_ID,
            workspace_domain: "xperie.nz",
            nonce: "n-1",
        },
        now(),
    );
    assert_eq!(r, Err(ClaimError::Expired));
}

#[tokio::test]
async fn signing_keys_are_cached() {
    let (mock, v) = setup().await;
    *mock.id_token.lock().unwrap() = Some(sign(&claims_json(exp_ok()), Some("kid-a"), KEY_A));
    v.verify_code("c1", "v").await.unwrap();
    v.verify_code("c2", "v").await.unwrap();
    assert_eq!(*mock.jwks_hits.lock().unwrap(), 1, "JWKS fetched once");
    assert_eq!(mock.token_hits.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn token_signed_by_another_key_is_rejected() {
    let (mock, v) = setup().await;
    // Header names kid-a but the signature is by key B.
    *mock.id_token.lock().unwrap() = Some(sign(&claims_json(exp_ok()), Some("kid-a"), KEY_B));
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Token
    );
}

#[tokio::test]
async fn tampered_payload_is_rejected() {
    let (mock, v) = setup().await;
    let good = sign(&claims_json(exp_ok()), Some("kid-a"), KEY_A);
    let mut parts: Vec<&str> = good.split('.').collect();
    let forged = {
        use base64::Engine;
        let mut c = claims_json(exp_ok());
        c["hd"] = json!("evil.example");
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(c.to_string())
    };
    parts[1] = &forged;
    *mock.id_token.lock().unwrap() = Some(parts.join("."));
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Token
    );
}

#[tokio::test]
async fn unknown_kid_is_rejected_and_does_not_hammer_the_jwks_endpoint() {
    let (mock, v) = setup().await;
    *mock.id_token.lock().unwrap() = Some(sign(&claims_json(exp_ok()), Some("kid-z"), KEY_A));
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Keys
    );
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Keys
    );
    assert_eq!(
        *mock.jwks_hits.lock().unwrap(),
        1,
        "no refetch within the minimum interval"
    );
}

#[tokio::test]
async fn missing_kid_is_rejected() {
    let (mock, v) = setup().await;
    *mock.id_token.lock().unwrap() = Some(sign(&claims_json(exp_ok()), None, KEY_A));
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Token
    );
}

#[tokio::test]
async fn hs256_confusion_and_alg_none_are_rejected() {
    let (mock, v) = setup().await;
    // Classic algorithm confusion: an HMAC token keyed with the public modulus.
    let mut header = Header::new(Algorithm::HS256);
    header.kid = Some("kid-a".into());
    let hs = jsonwebtoken::encode(
        &header,
        &claims_json(exp_ok()),
        &EncodingKey::from_secret(N_A.as_bytes()).unwrap(),
    )
    .unwrap();
    *mock.id_token.lock().unwrap() = Some(hs);
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Token
    );

    // `alg: none` with an empty signature.
    use base64::Engine;
    let b64 = |s: String| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s);
    let none = format!(
        "{}.{}.",
        b64(json!({"alg": "none", "kid": "kid-a", "typ": "JWT"}).to_string()),
        b64(claims_json(exp_ok()).to_string())
    );
    *mock.id_token.lock().unwrap() = Some(none);
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Token
    );
    assert_eq!(
        *mock.jwks_hits.lock().unwrap(),
        0,
        "rejected before any key lookup"
    );
}

#[tokio::test]
async fn non_rsa_key_for_the_kid_is_never_used() {
    let (mock, v) = setup().await;
    *mock.jwks.lock().unwrap() =
        Some(json!({"keys": [{"kty": "oct", "kid": "kid-a", "k": "c2VjcmV0"}]}));
    *mock.id_token.lock().unwrap() = Some(sign(&claims_json(exp_ok()), Some("kid-a"), KEY_A));
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Keys
    );
}

#[tokio::test]
async fn exchange_failure_and_jwks_outage_are_errors() {
    let (mock, v) = setup().await;
    // Token endpoint refuses the code.
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Exchange
    );
    // Token endpoint answers without an id_token.
    *mock.id_token.lock().unwrap() = None;
    // JWKS outage with a good token.
    *mock.jwks.lock().unwrap() = None;
    *mock.id_token.lock().unwrap() = Some(sign(&claims_json(exp_ok()), Some("kid-a"), KEY_A));
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Keys
    );
}

#[tokio::test]
async fn unreachable_endpoints_are_errors() {
    let v = GoogleVerifier::new(GoogleVerifierConfig {
        client_id: CLIENT_ID.into(),
        client_secret: "s".into(),
        redirect_uri: REDIRECT.into(),
        token_endpoint: "http://127.0.0.1:1/token".into(),
        jwks_endpoint: "http://127.0.0.1:1/certs".into(),
    })
    .unwrap();
    assert_eq!(
        v.verify_code("c", "v").await.unwrap_err(),
        GoogleError::Exchange
    );
}

/// Plan 8 H6: a JWKS that also lists a key type this library cannot read (a future algorithm)
/// still verifies tokens signed by the RSA key next to it.
#[tokio::test]
async fn jwks_with_unknown_key_type_still_works() {
    let (mock, v) = setup().await;
    *mock.jwks.lock().unwrap() = Some(json!({"keys": [
        {"kty": "ML-DSA", "alg": "ML-DSA-65", "kid": "pq-1", "pub": "AAAA"},
        {"kty": "EC", "kid": 7, "crv": "P-256", "x": "AA", "y": "AA"},
        jwk("kid-a", N_A)
    ]}));
    *mock.id_token.lock().unwrap() = Some(sign(&claims_json(exp_ok()), Some("kid-a"), KEY_A));
    let claims = v.verify_code("c", "v").await.unwrap();
    assert_eq!(claims.sub, "1122334455");
    // The unreadable key is never used.
    *mock.id_token.lock().unwrap() = Some(sign(&claims_json(exp_ok()), Some("pq-1"), KEY_A));
    assert!(v.verify_code("c", "v").await.is_err());
}
