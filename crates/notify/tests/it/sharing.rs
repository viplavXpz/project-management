//! The team runs itself, slice 4: the Lead's note about an artist's share, and a share that was
//! refused when its 5 minutes were over.

use crate::common::*;
use domain::ids::UserId;
use serde_json::json;
use sqlx::PgPool;

async fn shared_by(w: &World, who: UserId) {
    let data = json!({
        "project": w.project, "milestone": w.milestone,
        "before": {"visibility": "internal", "client_number": null},
        "after": {"visibility": "shared", "client_number": 3},
    });
    audit(w, who, "version.shared", "version", w.version, data, t0()).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_lead_hears_of_an_artists_share_in_the_app_only(pool: PgPool) {
    let w = world(pool).await;
    shared_by(&w, w.artist).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    for who in [w.lead, w.admin] {
        let mine = notices_of(&all, who);
        assert_eq!(mine.len(), 1, "{mine:?}");
        assert_eq!(mine[0].2, "artist_shared");
        let name: String = sqlx::query_scalar("select display_name from app.users where id = $1")
            .bind(w.artist.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
        let (milestone, company): (String, String) = sqlx::query_as(
            "select m.name, c.name from app.milestones m join app.projects p on p.id = m.project_id \
             join app.client_companies c on c.id = p.client_company_id where m.id = $1",
        )
        .bind(w.milestone.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
        assert_eq!(
            mine[0].3,
            format!("{name} shared {milestone}, Version 3 with {company}, without QC")
        );
        let s = sends(&w).await;
        assert!(of(&s, who, "email").is_empty() && of(&s, who, "whatsapp").is_empty());
    }
    assert!(notices_of(&all, w.artist).is_empty());
    // The client hears "ready for your review", never who.
    let client = notices_of(&all, w.riya);
    assert_eq!(client.len(), 1);
    assert_eq!(client[0].2, "review_ready");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_leads_own_share_is_no_news_to_the_leads(pool: PgPool) {
    let w = world(pool).await;
    shared_by(&w, w.lead).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert!(all.iter().all(|n| n.2 != "artist_shared"), "{all:?}");
}

async fn fail(w: &World, code: &str) {
    sqlx::query("update app.versions set visibility = 'internal' where id = $1")
        .bind(w.version)
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, \
         data, at) values ($1, null, 'version.share_failed', 'version', $2, $3, $4)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.version)
    .bind(json!({ "project": w.project, "milestone": w.milestone, "asked_by": w.artist, "code": code }))
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn who_pressed_hears_why_it_was_not_shared(pool: PgPool) {
    let w = world(pool).await;
    fail(&w, "client_drafting").await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert_eq!(all.len(), 1, "{all:?}");
    let mine = notices_of(&all, w.artist);
    assert_eq!(mine[0].2, "share_failed");
    assert!(mine[0].3.contains("was not shared with"), "{mine:?}");
    assert_eq!(
        mine[0].4,
        "The client is still writing on the version they have. Try again later, or ask the Lead Artist. \
         The client saw nothing of it."
    );
    let s = sends(&w).await;
    assert_eq!(of(&s, w.artist, "email").len(), 1);
    assert!(of(&s, w.artist, "whatsapp").is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_leads_hear_it_when_who_pressed_is_gone(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "update app.users set status = 'deactivated', deactivated_at = now() where id = $1",
    )
    .bind(w.artist.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    fail(&w, "not_allowed").await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert!(notices_of(&all, w.artist).is_empty());
    let lead = notices_of(&all, w.lead);
    assert_eq!(lead.len(), 1, "{all:?}");
    assert!(
        lead[0]
            .4
            .contains("pressed share. They can no longer share on this project."),
        "{lead:?}"
    );
    assert!(notices_of(&all, w.riya).is_empty(), "never the client");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_note_names_who_passed_qc(pool: PgPool) {
    let w = world(pool).await;
    let checker: String = sqlx::query_scalar("select display_name from app.users where id = $1")
        .bind(w.lead.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.qc_requests (studio_id, project_id, version_id, asked_by, checker_id, \
         state, asked_at, answered_at) select studio_id, project_id, id, $2, $3, 'passed', $4, $4 \
         from app.versions where id = $1",
    )
    .bind(w.version)
    .bind(w.artist.as_uuid())
    .bind(w.lead.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    shared_by(&w, w.artist).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    let lead = notices_of(&all, w.lead);
    assert!(
        lead[0].3.ends_with(&format!(", QC passed by {checker}")),
        "{lead:?}"
    );
    assert!(notices_of(&all, w.riya).iter().all(|n| !n.3.contains("QC")));
    // An erasure finds the name: nothing that was stored keeps a part of it.
    sqlx::query("select app.notify_forget_core($1, $2)")
        .bind(w.lead.as_uuid())
        .bind(t0())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let title = notices_of(&notices(&w).await, w.admin)[0].3.clone();
    assert!(
        title.ends_with(", QC passed by Former studio member"),
        "{title}"
    );
}

/// Who may not see names on the screens reads none here either.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn names_only_for_who_may_see_them(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("delete from app.role_capabilities where cap_key = 'people.view_artist_names'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.qc_requests (studio_id, project_id, version_id, asked_by, checker_id, \
         state, asked_at, answered_at) select studio_id, project_id, id, $2, $3, 'passed', $4, $4 \
         from app.versions where id = $1",
    )
    .bind(w.version)
    .bind(w.artist.as_uuid())
    .bind(w.lead.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    shared_by(&w, w.artist).await;
    fanout(&w, t0()).await;
    let title = notices_of(&notices(&w).await, w.admin)[0].3.clone();
    assert!(title.starts_with("Studio shared "), "{title}");
    assert!(title.ends_with(", QC passed by a colleague"), "{title}");

    sqlx::query(
        "update app.users set status = 'deactivated', deactivated_at = now() where id = $1",
    )
    .bind(w.artist.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    fail(&w, "not_in_time").await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    let lead = notices_of(&all, w.lead);
    let failed = lead.iter().find(|n| n.2 == "share_failed").unwrap();
    assert_eq!(
        failed.4,
        "Studio pressed share. It was not sent in time. Share it again. The client saw nothing of it."
    );
}
