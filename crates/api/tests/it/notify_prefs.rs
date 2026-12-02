//! Plan 7 S5: notification settings (`/api/me/notify*`, `/api/me/time-zone`).
//!
//! `cargo test -p api --test it notify_prefs::`

use axum::http::{Method, StatusCode};
use db::testing::{NewUser, UserStatus};
use domain::ids::UserId;
use domain::principal::Side;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

struct World {
    h: Harness,
    lead: UserId,
    admin: UserId,
    artist: UserId,
    client: UserId,
    /// Email only, no phone.
    no_phone: UserId,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let admin = h.admin_user().await;
    let artist = s
        .staff("Meera", "meera@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let client = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    for (i, u) in [client, lead, artist].into_iter().enumerate() {
        sqlx::query("update app.users set phone = $2 where id = $1")
            .bind(u.as_uuid())
            .bind(format!("+91980000000{}", i + 1))
            .execute(&h.db.admin)
            .await
            .unwrap();
    }
    let no_phone = s
        .user(NewUser {
            side: Side::Client,
            display_name: "Noor",
            email: Some("noor@kestrel.com"),
            phone: None,
            google_sub: None,
            status: UserStatus::Active,
        })
        .await
        .unwrap();
    s.link_client(no_phone, company).await.unwrap();
    World {
        h,
        lead,
        admin,
        artist,
        client,
        no_phone,
    }
}

impl World {
    async fn call(
        &self,
        who: UserId,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let s = self.h.session_for(who).await;
        let res = self.h.call(method, uri, Some(&s), body).await;
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn settings(&self, who: UserId) -> Value {
        let (status, body) = self.call(who, Method::GET, "/api/me/notify", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn pref(
        &self,
        who: UserId,
        category: &str,
        channel: &str,
        on: bool,
    ) -> (StatusCode, Value) {
        self.call(
            who,
            Method::PUT,
            "/api/me/notify/prefs",
            Some(json!({"category": category, "channel": channel, "on": on})),
        )
        .await
    }
}

fn row<'a>(settings: &'a Value, key: &str) -> Option<&'a Value> {
    settings["categories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == key)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn prefs_roundtrip_and_last_channel(pool: PgPool) {
    let w = world(pool).await;

    // Everything starts on, on both channels the category offers.
    let s = w.settings(w.client).await;
    let reviews = row(&s, "reviews").unwrap();
    assert_eq!(
        reviews["channels"],
        json!({"email": true, "whatsapp": true})
    );
    assert_eq!(reviews["keeps_one"], false);
    assert_eq!(s["quiet_hours"], "21:00-09:00");
    // A client sees client categories only.
    assert!(row(&s, "feedback").is_none());

    // Mute and restore.
    assert_eq!(
        w.pref(w.client, "reviews", "email", false).await.0,
        StatusCode::NO_CONTENT
    );
    let s = w.settings(w.client).await;
    assert_eq!(
        row(&s, "reviews").unwrap()["channels"],
        json!({"email": false, "whatsapp": true})
    );
    assert_eq!(
        w.pref(w.client, "reviews", "email", true).await.0,
        StatusCode::NO_CONTENT
    );
    let s = w.settings(w.client).await;
    assert_eq!(row(&s, "reviews").unwrap()["channels"]["email"], true);

    // Decisions recorded for the client keep one channel: with WhatsApp off, email stays.
    let recorded = row(&s, "recorded_for_you").unwrap();
    assert_eq!(recorded["keeps_one"], true);
    assert_eq!(
        w.pref(w.client, "recorded_for_you", "whatsapp", false)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (status, body) = w.pref(w.client, "recorded_for_you", "email", false).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "last_channel"})
        )
    );
    // Turning WhatsApp back on frees email, but not both off.
    assert_eq!(
        w.pref(w.client, "recorded_for_you", "whatsapp", true)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        w.pref(w.client, "recorded_for_you", "email", false).await.0,
        StatusCode::NO_CONTENT
    );
    let (status, body) = w
        .pref(w.client, "recorded_for_you", "whatsapp", false)
        .await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("last_channel"))
    );

    // SPEC-2: the master WhatsApp switch cannot go off while email is off for "recorded for
    // you": WhatsApp is then the only way left.
    let (status, body) = w
        .call(
            w.client,
            Method::PUT,
            "/api/me/notify/whatsapp",
            Some(json!({"on": false})),
        )
        .await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("last_channel"))
    );
    assert_eq!(w.settings(w.client).await["whatsapp"]["on"], true);
    // With email back on it may.
    assert_eq!(
        w.pref(w.client, "recorded_for_you", "email", true).await.0,
        StatusCode::NO_CONTENT
    );
    let (status, _) = w
        .call(
            w.client,
            Method::PUT,
            "/api/me/notify/whatsapp",
            Some(json!({"on": false})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // With the master WhatsApp switch off, WhatsApp does not count as a working channel.
    let (status, body) = w.pref(w.client, "recorded_for_you", "email", false).await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("last_channel"))
    );

    // Someone with no phone has only email: it cannot be turned off for such a category.
    let (status, body) = w.pref(w.no_phone, "recorded_for_you", "email", false).await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("last_channel"))
    );

    // Refusals.
    let (status, body) = w.pref(w.client, "feedback", "email", false).await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("unknown_category"))
    );
    let (_, body) = w.pref(w.client, "nonsense", "email", false).await;
    assert_eq!(body["error"], "unknown_category");
    let (status, body) = w.pref(w.client, "reviews", "in_app", false).await;
    assert_eq!(
        (status, body["error"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("channel_not_offered")
        )
    );
    let (_, body) = w.pref(w.client, "reviews", "carrier_pigeon", false).await;
    assert_eq!(body["error"], "channel_not_offered");
    // The digest is email only.
    let (_, body) = w.pref(w.lead, "digest", "whatsapp", false).await;
    assert_eq!(body["error"], "channel_not_offered");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn digest_offered_only_with_capability(pool: PgPool) {
    let w = world(pool).await;
    // The Lead holds notify.digest; the artist does not.
    let lead = w.settings(w.lead).await;
    let digest = row(&lead, "digest").expect("the lead is offered the digest");
    assert_eq!(digest["channels"], json!({"email": true}));
    let artist = w.settings(w.artist).await;
    assert!(row(&artist, "digest").is_none());
    let (status, body) = w.pref(w.artist, "digest", "email", false).await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("unknown_category"))
    );
    assert_eq!(
        w.pref(w.lead, "digest", "email", false).await.0,
        StatusCode::NO_CONTENT
    );

    // Admin alerts: listed for an Admin only, with no switches, and they cannot be muted.
    let admin = w.settings(w.admin).await;
    let alerts = row(&admin, "admin_alerts").expect("the admin sees admin alerts");
    assert_eq!(alerts["always_on"], true);
    assert_eq!(alerts["channels"], json!({}));
    assert!(row(&lead, "admin_alerts").is_none());
    let (status, body) = w.pref(w.admin, "admin_alerts", "email", false).await;
    assert_eq!(
        (status, body["error"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("channel_not_offered")
        )
    );
    // Studio people see studio categories only.
    assert!(row(&lead, "reviews").is_none());
    assert!(row(&lead, "feedback").is_some());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_switch_appends_consent(pool: PgPool) {
    let w = world(pool).await;
    let consent = |who: UserId| {
        let pool = w.h.db.admin.clone();
        async move {
            sqlx::query_scalar::<_, String>(
                "select event || ':' || source from app.whatsapp_consent \
                 where user_id = $1 order by at, id",
            )
            .bind(who.as_uuid())
            .fetch_all(&pool)
            .await
            .unwrap()
        }
    };

    let s = w.settings(w.client).await;
    assert_eq!(s["whatsapp"]["available"], true);
    assert_eq!(s["whatsapp"]["on"], true);
    assert_eq!(s["whatsapp"]["informed"], false);

    let (status, _) = w
        .call(
            w.client,
            Method::PUT,
            "/api/me/notify/whatsapp",
            Some(json!({"on": false})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(w.settings(w.client).await["whatsapp"]["on"], false);
    // Off again changes nothing and appends nothing.
    w.call(
        w.client,
        Method::PUT,
        "/api/me/notify/whatsapp",
        Some(json!({"on": false})),
    )
    .await;
    w.call(
        w.client,
        Method::PUT,
        "/api/me/notify/whatsapp",
        Some(json!({"on": true})),
    )
    .await;
    assert_eq!(w.settings(w.client).await["whatsapp"]["on"], true);
    assert_eq!(
        consent(w.client).await,
        vec!["opted_out:portal", "opted_in:portal"]
    );

    // No phone: refused.
    let (status, body) = w
        .call(
            w.no_phone,
            Method::PUT,
            "/api/me/notify/whatsapp",
            Some(json!({"on": true})),
        )
        .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "no_phone"})
        )
    );
    assert_eq!(w.settings(w.no_phone).await["whatsapp"]["available"], false);

    // The first-sign-in notice: informed once; "Turn off" opts out; a repeat never changes it.
    let (status, _) = w
        .call(
            w.lead,
            Method::POST,
            "/api/me/notify/informed",
            Some(json!({"whatsapp_on": false})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let s = w.settings(w.lead).await;
    assert_eq!(
        (
            s["whatsapp"]["informed"].clone(),
            s["whatsapp"]["on"].clone()
        ),
        (json!(true), json!(false))
    );
    w.call(
        w.lead,
        Method::PUT,
        "/api/me/notify/whatsapp",
        Some(json!({"on": true})),
    )
    .await;
    w.call(
        w.lead,
        Method::POST,
        "/api/me/notify/informed",
        Some(json!({"whatsapp_on": false})),
    )
    .await;
    assert_eq!(w.settings(w.lead).await["whatsapp"]["on"], true);
    assert_eq!(
        consent(w.lead).await,
        vec!["informed:portal", "opted_out:portal", "opted_in:portal"]
    );
    // "Keep it on" only records that it was shown.
    w.call(
        w.artist,
        Method::POST,
        "/api/me/notify/informed",
        Some(json!({"whatsapp_on": true})),
    )
    .await;
    let s = w.settings(w.artist).await;
    assert_eq!(
        (
            s["whatsapp"]["informed"].clone(),
            s["whatsapp"]["on"].clone()
        ),
        (json!(true), json!(true))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn time_zone_validated(pool: PgPool) {
    let w = world(pool).await;
    // Unknown: IST by default.
    let s = w.settings(w.client).await;
    assert_eq!(
        s["time_zone"],
        json!({"tz": "Asia/Kolkata", "source": "default"})
    );

    let put = |tz: &str, source: &str| {
        let body = json!({"tz": tz, "source": source});
        w.call(w.client, Method::PUT, "/api/me/time-zone", Some(body))
    };
    for bad in ["", "Mars/Olympus", " Asia/Kolkata", "not a zone"] {
        let (status, body) = put(bad, "browser").await;
        assert_eq!(
            (status, body),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({"error": "invalid_time_zone"})
            ),
            "{bad:?}"
        );
    }
    assert_eq!(
        put("Europe/London", "browser").await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        w.settings(w.client).await["time_zone"],
        json!({"tz": "Europe/London", "source": "browser"})
    );
    // The person's own choice wins over later browser detection.
    assert_eq!(put("Asia/Dubai", "manual").await.0, StatusCode::NO_CONTENT);
    assert_eq!(
        put("America/New_York", "browser").await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        w.settings(w.client).await["time_zone"],
        json!({"tz": "Asia/Dubai", "source": "manual"})
    );
    assert_eq!(
        put("Asia/Dubai", "sometimes").await.0,
        StatusCode::BAD_REQUEST
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn address_status_is_reported(pool: PgPool) {
    let w = world(pool).await;
    let s = w.settings(w.client).await;
    assert_eq!(s["email"]["address"], "riya@kestrel.com");
    assert!(s["email"]["suppressed"].is_null());
    assert_eq!(s["reachable"], true);

    sqlx::query(
        "insert into app.notify_profiles \
             (user_id, studio_id, email_suppressed_at, email_suppressed_reason, email_suppressed_address) \
         select id, studio_id, now(), 'bounce', email from app.users where id = $1",
    )
    .bind(w.client.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let s = w.settings(w.client).await;
    assert_eq!(s["email"]["suppressed"]["reason"], "bounce");
    // WhatsApp still reaches them.
    assert_eq!(s["reachable"], true);
    sqlx::query("update app.users set phone = null where id = $1")
        .bind(w.client.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(w.settings(w.client).await["reachable"], false);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn test_message_rate_limited(pool: PgPool) {
    let w = world(pool).await;
    for _ in 0..3 {
        let (status, _) = w
            .call(w.client, Method::POST, "/api/me/notify/test", None)
            .await;
        assert_eq!(status, StatusCode::ACCEPTED);
    }
    let (status, body) = w
        .call(w.client, Method::POST, "/api/me/notify/test", None)
        .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::TOO_MANY_REQUESTS,
            json!({"error": "too_many_tests"})
        )
    );
    // The limit is per person.
    let (status, _) = w
        .call(w.lead, Method::POST, "/api/me/notify/test", None)
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let queued: i64 =
        sqlx::query_scalar("select count(*) from app.notify_outbox where source = 'test'")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(queued, 4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn live_switches_and_stop_reply_are_reported(pool: PgPool) {
    // P-3: the page knows whether messages really go; P-8: why WhatsApp is off.
    let w = world(pool).await;
    let v = w.settings(w.client).await;
    assert_eq!(v["email_live"], json!(false));
    assert_eq!(v["whatsapp_live"], json!(false));
    assert_eq!(v["whatsapp"]["opted_out_by_reply"], json!(false));
    // Riya replied STOP on WhatsApp.
    sqlx::query("select app.notify_whatsapp_event('+919800000001', 'stop', now())")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let v = w.settings(w.client).await;
    assert_eq!(v["whatsapp"]["on"], json!(false));
    assert_eq!(v["whatsapp"]["opted_out_by_reply"], json!(true));
    // Turned off on the settings page: not a STOP reply.
    w.call(
        w.lead,
        Method::PUT,
        "/api/me/notify/whatsapp",
        Some(json!({"on": false})),
    )
    .await;
    assert_eq!(
        w.settings(w.lead).await["whatsapp"]["opted_out_by_reply"],
        json!(false)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn live_switches_follow_the_configuration(pool: PgPool) {
    let h = harness_with(pool, |c| {
        c.notify_email_on = true;
        c.notify_whatsapp_on = true;
    })
    .await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let s = h.session_for(lead).await;
    let v = body_json(h.call(Method::GET, "/api/me/notify", Some(&s), None).await).await;
    assert_eq!(
        (v["email_live"].clone(), v["whatsapp_live"].clone()),
        (json!(true), json!(true))
    );
}

/// SPEC-2: answering the first-sign-in notice with "turn WhatsApp off" is refused when email is
/// off for "recorded for you"; the notice still counts as answered and WhatsApp stays on.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn informed_off_keeps_whatsapp_when_it_is_the_last_channel(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(
        w.pref(w.client, "recorded_for_you", "email", false).await.0,
        StatusCode::NO_CONTENT
    );
    let (status, body) = w
        .call(
            w.client,
            Method::POST,
            "/api/me/notify/informed",
            Some(json!({"whatsapp_on": false})),
        )
        .await;
    assert_eq!(
        (status, body["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("last_channel"))
    );
    let s = w.settings(w.client).await;
    assert_eq!(s["whatsapp"]["on"], true);
    assert_eq!(s["whatsapp"]["informed"], true);
    // Another person with email on: off works.
    let (status, _) = w
        .call(
            w.lead,
            Method::POST,
            "/api/me/notify/informed",
            Some(json!({"whatsapp_on": false})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(w.settings(w.lead).await["whatsapp"]["on"], false);
}
