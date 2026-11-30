//! Prints the CORS rules of the production B2 bucket (D27) for the B2 command-line tool:
//! the app origin may GET, HEAD and PUT (presigned uploads and playback), send `content-type`
//! and `range`, and read `ETag` (multipart completion) and the range headers.
//!
//!     cargo run -q -p storage --example b2-cors -- https://portal.example.com > cors.json
//!     b2 bucket update --cors-rules "$(cat cors.json)" <bucket> allPrivate
//!
//! The same rules can be entered in the B2 web UI (Bucket Settings, CORS Rules, "Custom
//! rules"). Several origins may be given (e.g. a staging host); each must be an `https://`
//! origin without a path.

fn origin_ok(o: &str) -> bool {
    let Some(host) = o.strip_prefix("https://") else {
        return false;
    };
    !host.is_empty()
        && !host.contains('/')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
}

fn rules(origins: &[String]) -> String {
    let list = origins
        .iter()
        .map(|o| format!("\"{o}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"[
  {{
    "corsRuleName": "xperienz-app",
    "allowedOrigins": [{list}],
    "allowedOperations": ["s3_get", "s3_head", "s3_put"],
    "allowedHeaders": ["content-type", "range"],
    "exposeHeaders": ["ETag", "Content-Length", "Content-Range", "Accept-Ranges"],
    "maxAgeSeconds": 3600
  }}
]"#
    )
}

fn main() {
    let origins: Vec<String> = std::env::args()
        .skip(1)
        .map(|o| o.trim_end_matches('/').to_string())
        .collect();
    if origins.is_empty() {
        eprintln!("usage: b2-cors https://<APP_HOST> [more origins]");
        std::process::exit(64);
    }
    if let Some(bad) = origins.iter().find(|o| !origin_ok(o)) {
        eprintln!("not an https origin: {bad:?} (use https://host, no path)");
        std::process::exit(64);
    }
    println!("{}", rules(&origins));
}
