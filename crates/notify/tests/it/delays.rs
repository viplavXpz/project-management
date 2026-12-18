//! Delays and pauses in the notifier (0126-0128; owner decision, 18 Dec 2026): a paused project
//! reminds nobody, the client is told of the pause and of its end, and the daily scan warns the
//! studio once about each late thing.

use crate::common::*;
use chrono::{DateTime, Duration, TimeZone, Utc};
use notify::{late, reminders};
use sqlx::PgPool;

/// `day` Dec 2026 at `h:m` IST.
fn ist(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap() - Duration::minutes(330)
}

async fn titles(w: &World, user: domain::ids::UserId, event: &str) -> Vec<String> {
    notices_of(&notices(w).await, user)
        .into_iter()
        .filter(|n| n.2 == event)
        .map(|n| n.3)
        .collect()
}

/// The review (due Fri 4 Dec) waits with the client; paused on Wed 2, resumed on Tue 8.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_paused_project_reminds_nobody_and_tells_the_client_twice(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.versions set review_opened_at = $2 where id = $1")
        .bind(w.version)
        .bind(ist(1, 9, 0))
        .execute(&w.db.admin)
        .await
        .unwrap();
    db::tx::with_user(&w.db.app, w.lead, async |c| {
        db::delays::pause(
            c,
            w.project,
            Some("Waiting for artwork."),
            w.lead,
            ist(2, 8, 0),
        )
        .await
    })
    .await
    .unwrap();
    for day in 2..=7 {
        reminders::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        late::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        fanout(&w, ist(day, 9, 31)).await;
    }
    assert!(titles(&w, w.riya, "reminder").await.is_empty());
    assert!(titles(&w, w.lead, "late_warning").await.is_empty());
    assert_eq!(
        titles(&w, w.riya, "project_paused").await,
        vec!["Kestrel film is on hold"]
    );

    // The default week has six working days: Wed, Thu, Fri, Sat and Mon were on hold.
    let o = db::tx::with_user(&w.db.app, w.lead, async |c| {
        db::delays::resume(c, w.project, false, 5, w.lead, ist(8, 8, 0)).await
    })
    .await
    .unwrap();
    assert!(
        matches!(o, db::delays::ResumeOutcome::Resumed { .. }),
        "{o:?}"
    );
    // Feedback was due Fri 4 Dec; the clock stood still for five working days: Thu 10 Dec.
    for day in 8..=10 {
        reminders::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        fanout(&w, ist(day, 9, 31)).await;
    }
    assert_eq!(
        titles(&w, w.riya, "project_resumed").await,
        vec!["Kestrel film is back on"]
    );
    let reminded = titles(&w, w.riya, "reminder").await;
    assert!(!reminded.is_empty(), "reminders start again");
    assert!(
        reminded.iter().all(|t| !t.contains("late")),
        "the paused days are not counted: {reminded:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_late_answer_is_warned_about_once(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.versions set review_opened_at = $2 where id = $1")
        .bind(w.version)
        .bind(ist(1, 9, 0))
        .execute(&w.db.admin)
        .await
        .unwrap();
    for day in 4..=8 {
        late::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        fanout(&w, ist(day, 9, 31)).await;
    }
    assert_eq!(
        titles(&w, w.lead, "late_warning").await,
        vec!["Kestrel film: the client's feedback on Lighting is late"]
    );
    // Nothing of it reaches the client.
    assert!(titles(&w, w.riya, "late_warning").await.is_empty());
}
