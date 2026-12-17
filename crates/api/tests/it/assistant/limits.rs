//! The helper's limits (design 5.3): messages per person per day, and the studio's monthly cap in
//! Gemini tokens, with one notice to the Admins at 80% each month.

use axum::http::StatusCode;
use chrono::{Duration, NaiveDate, TimeZone, Utc};
use domain::clock::Clock;
use serde_json::json;
use sqlx::PgPool;

use super::kit::*;
use crate::common::*;

const DAILY: &str = "You've sent today's 2 messages to the helper. You can ask again tomorrow. \
                     The walk-throughs in Help still work.";
const MONTHLY: &str = "The helper has used this month's allowance. An admin can raise it in \
                       Settings, AI helper. The walk-throughs in Help still work.";

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

/// `(kind, title)` of every Admin alert raised.
async fn alerts(h: &Harness) -> Vec<(String, String)> {
    sqlx::query_as(
        "select action, data ->> 'title' from app.notify_outbox where source = 'alert' \
         order by created_at",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn daily_limit_says_so_and_counts_once_per_message(pool: PgPool) {
    let h = harness(pool).await;
    switch_on(&h, 2, 20_000_000).await;
    let lena = h
        .studio
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let s = h.session_for(lena).await;
    let today = d(2026, 12, 1);

    // One message with two tool rounds: one message, the three turns' tokens.
    h.gemini.push(calls("my_work", json!({})));
    h.gemini.push(calls("list_projects", json!({})));
    h.gemini.push(say("Nothing is late."));
    let (status, body) = chat(&h, &s, ask("What's late?")).await;
    assert_eq!(
        (status, body["reply"].as_str()),
        (StatusCode::OK, Some("Nothing is late."))
    );
    assert_eq!(usage(&h, lena, today).await, (1, 45));

    h.gemini.push(say("Still nothing."));
    chat(&h, &s, ask("And now?")).await;
    assert_eq!(usage(&h, lena, today).await, (2, 60));

    // The third is refused before the model is asked, and not counted.
    h.gemini.push(say("never sent"));
    let asked = h.gemini.requests().len();
    let (status, body) = chat(&h, &s, ask("And now?")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["reply"], DAILY);
    assert_eq!(h.gemini.requests().len(), asked);
    assert_eq!(usage(&h, lena, today).await, (2, 60));

    // Someone else's day is their own.
    let ari = h
        .studio
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let ari_s = h.session_for(ari).await;
    let (_, body) = chat(&h, &ari_s, ask("Hi")).await;
    assert_eq!(body["reply"], "never sent");

    // The day is the studio's (IST): 18:30 UTC is already tomorrow there.
    h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 1, 18, 30, 0).unwrap());
    h.gemini.push(say("Good morning."));
    let (_, body) = chat(&h, &s, ask("Morning")).await;
    assert_eq!(body["reply"], "Good morning.");
    assert_eq!(usage(&h, lena, d(2026, 12, 2)).await, (1, 15));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn monthly_cap_notifies_admins_at_80_percent_once(pool: PgPool) {
    let h = harness(pool).await;
    switch_on(&h, 100, 1_000).await;
    let lena = h
        .studio
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let ari = h
        .studio
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;
    let ari_s = h.session_for(ari).await;
    let costs = |n: u32| providers::gemini::ChatReply {
        text: Some(format!("{n} tokens")),
        tool_calls: vec![],
        signatures: vec![],
        tokens_in: n,
        tokens_out: 0,
    };

    // 500 of 1,000: nothing.
    h.gemini.push(costs(500));
    chat(&h, &lena_s, ask("One")).await;
    assert!(alerts(&h).await.is_empty());

    // Another person takes the studio to 850: the Admins hear it, once.
    h.gemini.push(costs(350));
    chat(&h, &ari_s, ask("Two")).await;
    let expected = vec![(
        "assistant.budget".to_string(),
        "The AI helper has used 80% of this month's allowance.".to_string(),
    )];
    assert_eq!(alerts(&h).await, expected);
    let warned: Option<chrono::DateTime<Utc>> =
        sqlx::query_scalar("select warned_at from app.assistant_settings")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(warned, Some(h.clock.now()));

    // Past 80% again later in the month (beyond the alert's 6-hour dedupe): still once.
    h.clock.set(h.clock.now() + Duration::days(2));
    h.gemini.push(costs(100));
    chat(&h, &lena_s, ask("Three")).await;
    h.gemini.push(costs(100));
    chat(&h, &lena_s, ask("Four")).await;
    assert_eq!(alerts(&h).await, expected);

    // 1,050: at the cap. The panel says so and the model is not asked.
    h.gemini.push(costs(1));
    let asked = h.gemini.requests().len();
    let (status, body) = chat(&h, &ari_s, ask("Five")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["reply"], MONTHLY);
    assert_eq!(h.gemini.requests().len(), asked);

    // A new month (IST): the cap starts again, and so does the notice.
    h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 31, 18, 30, 0).unwrap());
    // (A month on, the old session has expired: sign in again.)
    let ari_s = h.session_for(ari).await;
    let (_, body) = chat(&h, &ari_s, ask("Six")).await;
    assert_eq!(body["reply"], "1 tokens");
    h.gemini.push(costs(900));
    chat(&h, &ari_s, ask("Seven")).await;
    assert_eq!(alerts(&h).await.len(), 2);
    assert_eq!(usage(&h, ari, d(2027, 1, 1)).await, (2, 901));
}

const TOO_BIG: &str = "That needed more reading than one message allows. Please ask about one \
                       project, or a shorter period.";

async fn lead(h: &Harness) -> (domain::ids::UserId, String) {
    let lena = h
        .studio
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    (lena, h.session_for(lena).await)
}

fn costly(tokens_in: u32, call: &str) -> providers::gemini::ChatReply {
    providers::gemini::ChatReply {
        text: None,
        tool_calls: vec![(call.to_string(), json!({}))],
        signatures: vec![],
        tokens_in,
        tokens_out: 0,
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_message_stops_at_its_token_budget(pool: PgPool) {
    let h = harness(pool).await;
    switch_on(&h, 100, 20_000_000).await;
    let (lena, s) = lead(&h).await;
    for _ in 0..4 {
        h.gemini.push(costly(150_000, "my_work"));
    }
    let (status, body) = chat(&h, &s, ask("Read everything")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["reply"], TOO_BIG);
    // 150,000 then 300,000: past the 200,000 of one message, so no third turn.
    assert_eq!(h.gemini.requests().len(), 2);
    assert_eq!(usage(&h, lena, d(2026, 12, 1)).await, (1, 300_000));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_message_stops_at_its_tool_result_budget(pool: PgPool) {
    let h = harness(pool).await;
    switch_on(&h, 100, 20_000_000).await;
    let (_, s) = lead(&h).await;
    let kestrel = h.studio.client_company("Kestrel").await.unwrap();
    for i in 0..40 {
        h.studio
            .project(
                kestrel,
                &format!("KES-{i}"),
                &format!("A project with a long name, number {i}"),
            )
            .await
            .unwrap();
    }
    // One round asking for the whole list eight times over.
    h.gemini.push(providers::gemini::ChatReply {
        tool_calls: (0..8)
            .map(|_| ("list_projects".to_string(), json!({})))
            .collect(),
        ..costly(10, "my_work")
    });
    h.gemini.push(say("never asked"));
    let (status, body) = chat(&h, &s, ask("Read everything")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["reply"], TOO_BIG);
    assert_eq!(h.gemini.requests().len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_monthly_cap_stops_a_message_midway(pool: PgPool) {
    let h = harness(pool).await;
    switch_on(&h, 100, 1_000).await;
    let (lena, s) = lead(&h).await;
    // 600 of 1,000 after the first turn; another like it would pass the cap.
    h.gemini.push(costly(600, "my_work"));
    h.gemini.push(say("never asked"));
    let (status, body) = chat(&h, &s, ask("Read everything")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["reply"], MONTHLY);
    assert_eq!(h.gemini.requests().len(), 1);
    assert_eq!(usage(&h, lena, d(2026, 12, 1)).await, (1, 600));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_messages_at_once_at_the_limit_take_one_place(pool: PgPool) {
    let h = harness(pool).await;
    switch_on(&h, 2, 20_000_000).await;
    let (lena, s) = lead(&h).await;
    let today = d(2026, 12, 1);
    h.gemini.push(say("First."));
    let (_, body) = chat(&h, &s, ask("One")).await;
    assert_eq!(body["reply"], "First.");
    assert_eq!(usage(&h, lena, today).await.0, 1);

    // One place left, two messages at once: one is answered, one refused.
    h.gemini.push(say("Answered."));
    h.gemini.push(say("Answered."));
    let (a, b) = tokio::join!(chat(&h, &s, ask("Two")), chat(&h, &s, ask("Three")));
    assert_eq!((a.0, b.0), (StatusCode::OK, StatusCode::OK));
    let mut replies = [
        a.1["reply"].as_str().unwrap().to_string(),
        b.1["reply"].as_str().unwrap().to_string(),
    ];
    replies.sort();
    assert_eq!(replies, ["Answered.".to_string(), DAILY.to_string()]);
    assert_eq!(usage(&h, lena, today).await.0, 2, "counted exactly");
}
