//! E2E fix round, batch FX3: review, planning and concurrency rules, end to end through the API.

use axum::http::{Method, StatusCode};
use chrono::Duration;
use db::testing::{NewComment, NewFile, NewVersion};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;
use crate::media_access::{MediaWorld, world};

fn ms_uri(w: &MediaWorld, m: impl std::fmt::Display) -> String {
    format!("/api/projects/{}/milestones/{m}", w.p1)
}

async fn status_of(
    w: &MediaWorld,
    res: axum::http::Response<axum::body::Body>,
) -> (StatusCode, Value) {
    let _ = w;
    let status = res.status();
    (status, body_json(res).await)
}

async fn milestone_status(w: &MediaWorld, m: impl Into<Uuid>) -> String {
    sqlx::query_scalar("select status from app.milestones where id = $1")
        .bind(m.into())
        .fetch_one(&w.h.studio.admin)
        .await
        .unwrap()
}

/// A final master in an unreleased final version on the Delivery milestone: the version id.
async fn final_version(w: &MediaWorld) -> Uuid {
    w.h.studio.ready_to_release(w.p1, w.lead).await.unwrap();
    let slot =
        w.h.studio
            .slot(w.delivery_ms, 1, "Master 4K", w.lead)
            .await
            .unwrap();
    let file =
        w.h.studio
            .file(NewFile::ready(w.p1, "final", "master.mov", w.lead))
            .await
            .unwrap();
    w.h.studio
        .version(NewVersion {
            kind: "final",
            items: &[(slot, file)],
            ..NewVersion::internal(w.delivery_ms, 1, w.lead)
        })
        .await
        .unwrap()
}

/// SPEC-1 / DATA-1: the Delivery milestone is finished only by a release (no manual Done, no
/// task roll-up), and a release-finished delivery is not reopened by hand.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delivery_done_only_by_release(pool: PgPool) {
    let w = world(pool).await;
    let version = final_version(&w).await;
    let status_uri = format!("{}/status", ms_uri(&w, w.delivery_ms));
    let (code, body) = status_of(
        &w,
        w.call(
            Method::PUT,
            &status_uri,
            &w.lead_s,
            Some(json!({"status": "done"})),
        )
        .await,
    )
    .await;
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "delivery_by_release");
    assert_eq!(milestone_status(&w, w.delivery_ms).await, "not_started");

    // A task split: all tasks done leaves the delivery In progress.
    let res = w
        .call(
            Method::POST,
            &format!("{}/tasks", ms_uri(&w, w.delivery_ms)),
            &w.lead_s,
            Some(json!({"name": "Grade", "planned_start": "2026-12-11", "planned_end": "2026-12-12"})),
        )
        .await;
    let (code, task) = status_of(&w, res).await;
    assert_eq!(code, StatusCode::CREATED, "{task}");
    let task_status = format!(
        "{}/tasks/{}/status",
        ms_uri(&w, w.delivery_ms),
        task["id"].as_str().unwrap()
    );
    let res = w
        .call(
            Method::PUT,
            &task_status,
            &w.lead_s,
            Some(json!({"status": "done"})),
        )
        .await;
    assert!(res.status().is_success(), "{}", res.status());
    assert_eq!(milestone_status(&w, w.delivery_ms).await, "in_progress");
    let delivered: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("select delivered_at from app.projects where id = $1")
            .bind(w.p1.as_uuid())
            .fetch_one(&w.h.studio.admin)
            .await
            .unwrap();
    assert_eq!(delivered, None, "no delivery without a release");

    // The release finishes it; nothing manual reopens it.
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{version}/release", w.p1),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(milestone_status(&w, w.delivery_ms).await, "done");
    let (code, body) = status_of(
        &w,
        w.call(
            Method::PUT,
            &task_status,
            &w.lead_s,
            Some(json!({"status": "in_progress"})),
        )
        .await,
    )
    .await;
    assert!(code.is_success(), "{code} {body}");
    assert_eq!(
        milestone_status(&w, w.delivery_ms).await,
        "done",
        "a task reopening does not undo the release"
    );
}

/// SPEC-7: unsharing clears the review's opening and due day, so a later share opens it
/// afresh (not instantly overdue).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reshare_after_unshare_resets_due(pool: PgPool) {
    let w = world(pool).await;
    let v = w.internal_version;
    let share = format!("/api/projects/{}/versions/{v}/share", w.p1);
    let unshare = format!("/api/projects/{}/versions/{v}/unshare", w.p1);
    assert_eq!(
        w.call(Method::POST, &share, &w.lead_s, None).await.status(),
        StatusCode::OK
    );
    let due = || async {
        sqlx::query_as::<
            _,
            (
                Option<chrono::NaiveDate>,
                Option<chrono::DateTime<chrono::Utc>>,
            ),
        >("select feedback_due_on, review_opened_at from app.versions where id = $1")
        .bind(v)
        .fetch_one(&w.h.studio.admin)
        .await
        .unwrap()
    };
    let (first_due, opened) = due().await;
    assert!(first_due.is_some() && opened.is_some());
    assert_eq!(
        w.call(Method::POST, &unshare, &w.lead_s, None)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(due().await, (None, None));
    w.h.clock.set(t0() + Duration::days(20));
    assert_eq!(
        w.call(Method::POST, &share, &w.lead_s, None).await.status(),
        StatusCode::OK
    );
    let (again, _) = due().await;
    assert!(
        again.unwrap() > first_due.unwrap(),
        "{again:?} {first_due:?}"
    );
}

/// RACE-3: sharing a newer version while the client has unsent drafts on the current one is
/// refused unless the Lead confirms discarding them.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn share_refused_while_client_drafting(pool: PgPool) {
    let w = world(pool).await;
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(w.shared_version)
        .fetch_one(&w.h.studio.admin)
        .await
        .unwrap();
    w.h.studio
        .comment(NewComment::draft(item, w.client))
        .await
        .unwrap();
    let share = format!(
        "/api/projects/{}/versions/{}/share",
        w.p1, w.internal_version
    );
    let (code, body) = status_of(&w, w.call(Method::POST, &share, &w.lead_s, None).await).await;
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "client_drafting");
    let res = w
        .call(
            Method::POST,
            &format!("{share}?discard_drafts=true"),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let left: i64 = sqlx::query_scalar(
        "select count(*) from app.comments where version_id = $1 and status = 'pending' \
         and deleted_at is null",
    )
    .bind(w.shared_version)
    .fetch_one(&w.h.studio.admin)
    .await
    .unwrap();
    assert_eq!(left, 0, "the confirmed discard discards");
}

/// RACE-2: a milestone edit made on stale dates is a 409, never a silent overwrite.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_patch_checks_expected_dates(pool: PgPool) {
    let w = world(pool).await;
    let uri = ms_uri(&w, w.review_ms);
    // Someone moved it (a schedule drag) after the page loaded.
    sqlx::query("update app.milestones set planned_end = '2026-12-12' where id = $1")
        .bind(w.review_ms.as_uuid())
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    let stale = json!({
        "name": "First look (cut)",
        "expected": {"planned_start": "2026-12-01", "planned_end": "2026-12-10"}
    });
    let (code, body) = status_of(
        &w,
        w.call(Method::PATCH, &uri, &w.lead_s, Some(stale)).await,
    )
    .await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "milestone_changed");
    let name: String = sqlx::query_scalar("select name from app.milestones where id = $1")
        .bind(w.review_ms.as_uuid())
        .fetch_one(&w.h.studio.admin)
        .await
        .unwrap();
    assert_eq!(name, "First look");
    let fresh = json!({
        "name": "First look (cut)",
        "expected": {"planned_start": "2026-12-01", "planned_end": "2026-12-12"}
    });
    let res = w.call(Method::PATCH, &uri, &w.lead_s, Some(fresh)).await;
    assert_eq!(res.status(), StatusCode::OK);
}

/// STUDIO-2: the project page's "Save people" asks before it ends someone's access, as the
/// schedule does.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn saving_people_asks_before_access_ends(pool: PgPool) {
    let w = world(pool).await;
    let uri = format!("{}/assignees", ms_uri(&w, w.review_ms));
    let res = w
        .call(
            Method::PUT,
            &uri,
            &w.lead_s,
            Some(json!({"user_ids": [w.artist.as_uuid()]})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (code, body) = status_of(
        &w,
        w.call(Method::PUT, &uri, &w.lead_s, Some(json!({"user_ids": []})))
            .await,
    )
    .await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "access_ends");
    assert_eq!(body["people"][0]["user_id"], json!(w.artist.as_uuid()));
    assert_eq!(body["people"][0]["name"], "Arjun");
    let still: i64 =
        sqlx::query_scalar("select count(*) from app.milestone_assignees where milestone_id = $1")
            .bind(w.review_ms.as_uuid())
            .fetch_one(&w.h.studio.admin)
            .await
            .unwrap();
    assert_eq!(still, 1, "nothing saved");
    let res = w
        .call(
            Method::PUT,
            &uri,
            &w.lead_s,
            Some(json!({"user_ids": [], "accept_access_ends": true})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

/// STUDIO-2, the rest: reassigning, unassigning or deleting a task, splitting a milestone and
/// deleting one ask before they end someone's access, and change nothing until then.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn task_and_milestone_changes_ask_before_access_ends(pool: PgPool) {
    let w = world(pool).await;
    let artist = json!(w.artist.as_uuid());
    // The fixture's own membership has no assignment behind it: start from none.
    sqlx::query("update app.project_members set status = 'removed' where user_id = $1")
        .bind(w.artist.as_uuid())
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    let member = async || -> bool {
        sqlx::query_scalar(
            "select exists (select 1 from app.project_members where user_id = $1 and project_id = $2 and status = 'active')",
        )
        .bind(w.artist.as_uuid())
        .bind(w.p1.as_uuid())
        .fetch_one(&w.h.studio.admin)
        .await
        .unwrap()
    };
    let ask = async |method: Method, uri: String, body: Option<serde_json::Value>| {
        let (code, body) = status_of(&w, w.call(method, &uri, &w.lead_s, body).await).await;
        assert_eq!(code, StatusCode::CONFLICT, "{uri}: {body}");
        assert_eq!(body["error"], "access_ends");
        assert_eq!(body["people"][0]["user_id"], artist);
        assert_eq!(body["people"][0]["name"], "Arjun");
        assert!(member().await, "{uri}: access kept until agreed");
    };
    // A milestone of its own, so the deletes below are allowed.
    let (code, made) = status_of(
        &w,
        w.call(
            Method::POST,
            &format!("/api/projects/{}/milestones", w.p1),
            &w.lead_s,
            Some(
                json!({"name": "Rigging", "kind": "internal", "planned_start": "2026-12-01",
                        "planned_end": "2026-12-05"}),
            ),
        )
        .await,
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{made}");
    let ms = format!(
        "/api/projects/{}/milestones/{}",
        w.p1,
        made["id"].as_str().unwrap()
    );
    let task = |assignee: serde_json::Value| {
        json!({"name": "Bones", "planned_start": "2026-12-01", "planned_end": "2026-12-02",
               "assignee_user_id": assignee})
    };
    let lead = json!(w.lead.as_uuid());

    // Splitting a milestone the artist has as a whole, with the first task for someone else.
    let res = w
        .call(
            Method::PUT,
            &format!("{ms}/assignees"),
            &w.lead_s,
            Some(json!({"user_ids": [artist]})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    ask(
        Method::POST,
        format!("{ms}/tasks"),
        Some(task(lead.clone())),
    )
    .await;
    let (code, made) = status_of(
        &w,
        w.call(
            Method::POST,
            &format!("{ms}/tasks"),
            &w.lead_s,
            Some(task(artist.clone())),
        )
        .await,
    )
    .await;
    assert_eq!(
        code,
        StatusCode::CREATED,
        "handing it to the artist ends nothing: {made}"
    );
    let t = format!("{ms}/tasks/{}", made["id"].as_str().unwrap());

    // Reassigning and unassigning.
    for to in [lead.clone(), json!(null)] {
        ask(
            Method::PATCH,
            t.clone(),
            Some(json!({"assignee_user_id": to})),
        )
        .await;
    }
    let res = w
        .call(
            Method::PATCH,
            &t,
            &w.lead_s,
            Some(json!({"name": "Skeleton"})),
        )
        .await;
    assert_eq!(
        res.status(),
        StatusCode::NO_CONTENT,
        "a rename asks nothing"
    );
    let res = w
        .call(
            Method::PATCH,
            &t,
            &w.lead_s,
            Some(json!({"assignee_user_id": lead, "accept_access_ends": true})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(!member().await, "agreed: access ended");

    // Deleting the task, then the milestone.
    let res = w
        .call(
            Method::PATCH,
            &t,
            &w.lead_s,
            Some(json!({"assignee_user_id": artist})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    ask(Method::DELETE, t.clone(), None).await;
    ask(Method::DELETE, ms.clone(), None).await;
    let res = w
        .call(
            Method::DELETE,
            &format!("{t}?accept_access_ends=true"),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(!member().await);
    let res = w
        .call(
            Method::PUT,
            &format!("{ms}/assignees"),
            &w.lead_s,
            Some(json!({"user_ids": [artist]})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    ask(Method::DELETE, ms.clone(), None).await;
    let res = w
        .call(
            Method::DELETE,
            &format!("{ms}?accept_access_ends=true"),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!member().await);
}

/// SPEC-3: a sent plan is due two working days after it was sent, on the project page, the
/// Projects home and the client's Needs-you alike.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn needs_you_due_matches_reminders(pool: PgPool) {
    let w = world(pool).await;
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/plan/send", w.p1),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    // Sent Tue 1 Dec (Mon-Sat studio): due Thu 3 Dec, as the reminders count it.
    let (_, studio) = w
        .get_json(&format!("/api/projects/{}", w.p1), &w.lead_s)
        .await;
    assert_eq!(studio["turn"], "client");
    assert_eq!(studio["turn_due_on"], "2026-12-03", "{studio}");
    let (_, client) = w
        .get_json(&format!("/api/projects/{}", w.p1), &w.client_s)
        .await;
    assert_eq!(client["turn_due_on"], "2026-12-03", "{client}");
    let (_, progress) = w
        .get_json(&format!("/api/projects/{}/progress", w.p1), &w.client_s)
        .await;
    let plan = progress["needs_you"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["kind"] == "confirm_plan")
        .cloned()
        .unwrap_or_else(|| panic!("{progress}"));
    assert_eq!(plan["due_on"], "2026-12-03");
}

/// A shared review version of P1's review milestone with two items: (version, [items]).
async fn two_item_version(w: &MediaWorld, number: i32, client_number: i32) -> (Uuid, Vec<Uuid>) {
    let s = &w.h.studio;
    let slot2 = s
        .slot(w.review_ms, 2, "Cutdown 9:16", w.lead)
        .await
        .unwrap();
    let f1 = s
        .file(NewFile::ready(w.p1, "review", "hero_v5.mp4", w.lead))
        .await
        .unwrap();
    let f2 = s
        .file(NewFile::ready(w.p1, "review", "cut_v5.mp4", w.lead))
        .await
        .unwrap();
    let v = s
        .version(NewVersion {
            shared_as: Some(client_number),
            items: &[(w.slot, f1), (slot2, f2)],
            ..NewVersion::internal(w.review_ms, number, w.lead)
        })
        .await
        .unwrap();
    let items: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.version_items where version_id = $1 order by position",
    )
    .bind(v)
    .fetch_all(&s.admin)
    .await
    .unwrap();
    (v, items)
}

async fn history_kinds(w: &MediaWorld) -> Vec<String> {
    sqlx::query_scalar("select kind from app.project_history where project_id = $1 order by seq")
        .bind(w.p1.as_uuid())
        .fetch_all(&w.h.studio.admin)
        .await
        .unwrap()
}

/// CLIENT-1: approving some items without comments is "items approved" in the history, not
/// "version approved".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn partial_approval_is_items_approved(pool: PgPool) {
    let w = world(pool).await;
    let (v, items) = two_item_version(&w, 3, 2).await;
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{v}/send-feedback", w.p1),
            &w.client_s,
            Some(json!({"approve_items": [items[0]]})),
        )
        .await;
    let (code, body) = status_of(&w, res).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    let kinds = history_kinds(&w).await;
    assert!(kinds.contains(&"items_approved".to_string()), "{kinds:?}");
    assert!(
        !kinds.contains(&"version_approved".to_string()),
        "{kinds:?}"
    );
}

/// CLIENT-8 / CLIENT-9 (rulings): while an extra round waits, the client sends no further round;
/// approving the version closes the pending request (declined: the version was approved), and
/// the panel counts the sent comments approval leaves unmade.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn approval_closes_pending_extra_round(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.projects set round_limit = 0 where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    let v = w.shared_version;
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(v)
        .fetch_one(&w.h.studio.admin)
        .await
        .unwrap();
    let first =
        w.h.studio
            .comment(NewComment::draft(item, w.client))
            .await
            .unwrap();
    let send = format!("/api/projects/{}/versions/{v}/send-feedback", w.p1);
    let res = w
        .call(
            Method::POST,
            &send,
            &w.client_s,
            Some(json!({"drafts": [first]})),
        )
        .await;
    let (code, body) = status_of(&w, res).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["extra"], true);
    let second =
        w.h.studio
            .comment(NewComment::draft(item, w.client))
            .await
            .unwrap();
    let (code, body) = status_of(
        &w,
        w.call(
            Method::POST,
            &send,
            &w.client_s,
            Some(json!({"drafts": [second]})),
        )
        .await,
    )
    .await;
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "extra_round_waiting");
    let requests: i64 =
        sqlx::query_scalar("select count(*) from app.approval_requests where project_id = $1")
            .bind(w.p1.as_uuid())
            .fetch_one(&w.h.studio.admin)
            .await
            .unwrap();
    assert_eq!(requests, 1);

    // The panel warns that approving leaves the sent comment unmade.
    let (_, panel) = w
        .get_json(
            &format!("/api/projects/{}/versions/{v}/round", w.p1),
            &w.client_s,
        )
        .await;
    assert_eq!(panel["unaddressed_sent"], 1, "{panel}");

    sqlx::query("delete from app.comments where id = $1")
        .bind(second)
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{v}/approve", w.p1),
            &w.client_s,
            None,
        )
        .await;
    let (code, body) = status_of(&w, res).await;
    assert!(code.is_success(), "{code} {body}");
    let (status, note, counted): (String, Option<String>, bool) = sqlx::query_as(
        "select q.status, q.decision_note, r.counted from app.approval_requests q \
         join app.rounds r on r.id = q.round_id where q.project_id = $1",
    )
    .bind(w.p1.as_uuid())
    .fetch_one(&w.h.studio.admin)
    .await
    .unwrap();
    assert_eq!(status, "declined");
    assert_eq!(note.as_deref(), Some("the version was approved"));
    assert!(!counted);
    let (c_status, reason): (String, Option<String>) =
        sqlx::query_as("select status, not_changing_reason from app.comments where id = $1")
            .bind(first)
            .fetch_one(&w.h.studio.admin)
            .await
            .unwrap();
    assert_eq!(c_status, "not_changing");
    assert_eq!(
        reason.as_deref(),
        Some("Extra round not accepted: the version was approved")
    );
}

/// CLIENT-2: a reviewer reads who approved, not "You approved this".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reviewer_reads_who_approved(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let company: Uuid =
        sqlx::query_scalar("select client_company_id from app.projects where id = $1")
            .bind(w.p1.as_uuid())
            .fetch_one(&s.admin)
            .await
            .unwrap();
    let reviewer = s
        .client(
            domain::ids::ClientCompanyId(company),
            "Nina",
            "nina@kestrel.com",
        )
        .await
        .unwrap();
    s.member(
        w.p1,
        reviewer,
        Some(w.h.roles.client_reviewer),
        db::testing::MemberStatus::Active,
    )
    .await
    .unwrap();
    let res = w
        .call(
            Method::POST,
            &format!(
                "/api/projects/{}/versions/{}/approve",
                w.p1, w.shared_version
            ),
            &w.client_s,
            None,
        )
        .await;
    assert!(res.status().is_success(), "{}", res.status());
    let panel_uri = format!("/api/projects/{}/versions/{}/round", w.p1, w.shared_version);
    let reviewer_s = w.h.session_for(reviewer).await;
    let (_, mine) = w.get_json(&panel_uri, &w.client_s).await;
    assert_eq!(mine["approved"]["by_you"], true, "{mine}");
    let (_, theirs) = w.get_json(&panel_uri, &reviewer_s).await;
    assert_eq!(theirs["approved"]["by_you"], false, "{theirs}");
    assert_eq!(theirs["approved"]["by_name"], "Riya");
    let preview = w.preview_cookie(w.client).await;
    let res = w.send_cookie(Method::GET, &panel_uri, &preview, None).await;
    let seen = body_json(res).await;
    assert_eq!(seen["approved"]["by_you"], true, "{seen}");
}

/// CLIENT-13: an edit that would leave a pending date change un-approvable is refused.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn edit_keeps_pending_request_approvable(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    s.confirm_plan(w.p1, w.lead).await.unwrap();
    s.agree(
        w.delivery_ms,
        chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
    )
    .await
    .unwrap();
    // Planned to end 16 Dec, agreed 20 Dec; the client is asked to agree 18 Dec instead.
    sqlx::query("update app.milestones set planned_end = '2026-12-16' where id = $1")
        .bind(w.delivery_ms.as_uuid())
        .execute(&s.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.date_change_requests (studio_id, project_id, kind, milestone_id, \
         milestone_name, from_date, to_date, reason, status, requested_by, requested_at) \
         select m.studio_id, m.project_id, 'move', m.id, m.name, '2026-12-20', '2026-12-18', \
         'Earlier launch', 'pending', $2, now() from app.milestones m where m.id = $1",
    )
    .bind(w.delivery_ms.as_uuid())
    .bind(w.lead.as_uuid())
    .execute(&s.admin)
    .await
    .unwrap();
    let (code, body) = status_of(
        &w,
        w.call(
            Method::PATCH,
            &ms_uri(&w, w.delivery_ms),
            &w.lead_s,
            Some(json!({"planned_end": "2026-12-19"})),
        )
        .await,
    )
    .await;
    assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "request_pending");
}

/// RACE-1: a withdrawal queued behind a release (its clock read before the lock) still reads
/// after it: the client sees the final once, under "withdrawn".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdraw_after_release_reads_in_commit_order(pool: PgPool) {
    let w = world(pool).await;
    let version = final_version(&w).await;
    w.h.clock.set(t0() + Duration::hours(2));
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{version}/release", w.p1),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    // The withdrawal's clock was read before it waited for the release's lock.
    w.h.clock.set(t0() + Duration::hours(1));
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{version}/withdraw", w.p1),
            &w.lead_s,
            Some(json!({"reason": "Wrong grade"})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (_, delivery) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.client_s)
        .await;
    assert_eq!(delivery["finals"], json!([]), "{delivery}");
    assert_eq!(
        delivery["withdrawn"].as_array().map(Vec::len),
        Some(1),
        "{delivery}"
    );
    let ats: Vec<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
        "select at from app.project_history where project_id = $1 \
         and kind in ('finals_released', 'finals_withdrawn') order by seq",
    )
    .bind(w.p1.as_uuid())
    .fetch_all(&w.h.studio.admin)
    .await
    .unwrap();
    assert_eq!(ats.len(), 2);
    assert!(
        ats[0] <= ats[1],
        "history times follow commit order: {ats:?}"
    );
}

/// DATA-1 backstop: the database refuses a manual Done on Delivery even if the API forgets.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn database_refuses_delivery_done_without_release(pool: PgPool) {
    let w = world(pool).await;
    let err = db::tx::with_user(&w.h.db.app, w.lead, async |c| {
        sqlx::query("update app.milestones set status = 'done' where id = $1")
            .bind(w.delivery_ms.as_uuid())
            .execute(c)
            .await
    })
    .await
    .unwrap_err();
    assert!(err.to_string().contains("delivery_by_release"), "{err}");
}

/// CLIENT-9's one exception to `guard_client_decision`: outside an approval a client calling it
/// directly changes nothing, and the guard itself still refuses a client decision.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_cannot_close_an_extra_round_directly(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let round = s
        .round(w.shared_version, 1, w.client, true, None)
        .await
        .unwrap();
    s.extra_request(round, w.client).await.unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(w.shared_version)
        .fetch_one(&s.admin)
        .await
        .unwrap();
    for complete in [false, true] {
        if complete {
            s.approval(item, w.client, None, None).await.unwrap();
        }
        let closed = db::tx::with_user(&w.h.db.app, w.client, async |c| {
            sqlx::query("select * from app.close_extra_on_approval($1, now())")
                .bind(w.review_ms.as_uuid())
                .fetch_all(c)
                .await
        })
        .await
        .unwrap();
        assert!(closed.is_empty(), "complete: {complete}");
    }
    let status: String =
        sqlx::query_scalar("select status from app.approval_requests where round_id = $1")
            .bind(round)
            .fetch_one(&s.admin)
            .await
            .unwrap();
    assert_eq!(status, "pending");
}

/// DATA-8: 0033's normalisation, run again on the states it is for.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn normalises_review_milestones_set_done_by_hand(pool: PgPool) {
    let w = world(pool).await;
    let sql = include_str!("../../../db/migrations/0033_review_planning_rules.sql");
    let from = sql.find("-- 7. Review milestones follow").unwrap();
    let to = sql.find("-- 8. Items approved without").unwrap();
    let section = &sql[from..to];
    // Done by hand with a shared, unapproved version.
    sqlx::query("update app.milestones set status = 'done', completed_at = now() where id = $1")
        .bind(w.review_ms.as_uuid())
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    sqlx::raw_sql(section)
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    assert_eq!(milestone_status(&w, w.review_ms).await, "in_progress");
    // Every item approved but never set Done.
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(w.shared_version)
        .fetch_one(&w.h.studio.admin)
        .await
        .unwrap();
    w.h.studio
        .approval(item, w.client, None, None)
        .await
        .unwrap();
    sqlx::raw_sql(section)
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    assert_eq!(milestone_status(&w, w.review_ms).await, "done");
    // And a review finished properly is left alone.
    sqlx::raw_sql(section)
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    assert_eq!(milestone_status(&w, w.review_ms).await, "done");
}

/// SPEC-4: the notifier can run the same facts loader as Projects home.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn notifier_reads_the_projects_home_facts(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let due = chrono::NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
    s.set_feedback_due(w.shared_version, due).await.unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(w.shared_version)
        .fetch_one(&s.admin)
        .await
        .unwrap();
    let notifier = w.h.db.notifier_pool().await.unwrap();
    // The client holds the review, then approves it: both readers agree each time.
    for held in [1usize, 0] {
        if held == 0 {
            s.approval(item, w.client, None, None).await.unwrap();
        }
        let mut c = notifier.acquire().await.unwrap();
        let theirs = db::projects::facts_all(&mut c).await.unwrap();
        let ours = db::tx::with_user(&w.h.db.app, w.lead, async |c| {
            db::projects::facts_all(c).await
        })
        .await
        .unwrap();
        let p1 = w.p1.as_uuid();
        assert_eq!(theirs[&p1].client_reviews.len(), held);
        assert_eq!(theirs[&p1].client_reviews, ours[&p1].client_reviews);
        assert_eq!(theirs[&p1].waiting_due, ours[&p1].waiting_due);
    }
}

// ---------------------------------------------------------------------------------------------
// XSEC-6: the two privileged functions check for themselves and never blank the user
// ---------------------------------------------------------------------------------------------

/// Run `sql` as `user` in the owner's rights (what a definer function of the owner is), and
/// roll it back.
async fn owner_as(w: &MediaWorld, user: domain::ids::UserId, sql: &str) -> Result<u64, String> {
    let mut tx = w.h.db.admin.begin().await.unwrap();
    sqlx::query("select set_config('app.user_id', $1, true), set_config('app.allow_review_write', 'on', true)")
        .bind(user.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::raw_sql(sql)
        .execute(&mut *tx)
        .await
        .map(|r| r.rows_affected())
        .map_err(|e| e.to_string())
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn discarding_drafts_needs_version_share_and_opens_nothing_else(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(w.shared_version)
        .fetch_one(&s.admin)
        .await
        .unwrap();
    let draft = s.comment(NewComment::draft(item, w.client)).await.unwrap();

    // The guard's branch: a draft may be soft-deleted in the Lead's own name, nothing more.
    let up = |set: &str| format!("update app.comments set {set} where id = '{draft}'");
    let (lead, artist) = (w.lead, w.artist);
    for (user, set) in [
        (lead, "body = 'x'".to_string()),
        (lead, "status = 'open'".to_string()),
        (
            lead,
            format!("deleted_at = now(), deleted_by = '{lead}', body = 'x'"),
        ),
        (lead, format!("deleted_at = now(), deleted_by = '{artist}'")),
        (lead, "pending_verdict = 'looks_good'".to_string()),
        // No version.share.
        (
            artist,
            format!("deleted_at = now(), deleted_by = '{artist}'"),
        ),
    ] {
        let e = owner_as(&w, user, &up(&set)).await.expect_err(&set);
        assert!(e.contains("comment_"), "{set}: {e}");
    }
    assert_eq!(
        owner_as(
            &w,
            lead,
            &up(&format!("deleted_at = now(), deleted_by = '{lead}'"))
        )
        .await,
        Ok(1)
    );

    // The function: an artist who sees the project discards nothing, the Lead does, and the
    // user is still there afterwards.
    for (user, gone) in [(w.artist, 0), (w.client, 0), (w.lead, 1)] {
        let (n, who): (i32, Option<Uuid>) = db::tx::with_user(&w.h.db.app, user, async |c| {
            let n = sqlx::query_scalar("select app.discard_client_drafts($1, now())")
                .bind(w.shared_version)
                .fetch_one(&mut *c)
                .await?;
            let who = sqlx::query_scalar("select app.current_user_id()")
                .fetch_one(&mut *c)
                .await?;
            Ok::<_, sqlx::Error>((n, who))
        })
        .await
        .unwrap();
        assert_eq!((n, who), (gone, Some(user.as_uuid())));
    }
    let by: Option<Uuid> = sqlx::query_scalar("select deleted_by from app.comments where id = $1")
        .bind(draft)
        .fetch_one(&s.admin)
        .await
        .unwrap();
    assert_eq!(by, Some(w.lead.as_uuid()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn closing_an_extra_round_needs_the_capability_and_opens_nothing_else(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let round = s
        .round(w.shared_version, 1, w.client, true, None)
        .await
        .unwrap();
    let request = s.extra_request(round, w.client).await.unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(w.shared_version)
        .fetch_one(&s.admin)
        .await
        .unwrap();
    let (client, lead) = (w.client, w.lead);
    let decide = |status: &str, by: domain::ids::UserId, note: &str| {
        format!(
            "update app.approval_requests set status = '{status}', decided_by = '{by}', \
             decided_at = now(), decision_note = '{note}' where id = '{request}'"
        )
    };
    let fixed = db::rounds::APPROVED_NOTE;
    // Before the review is complete: nothing.
    let e = owner_as(&w, client, &decide("declined", client, fixed)).await;
    assert!(e.clone().is_err_and(|e| e.contains("forged")), "{e:?}");
    s.approval(item, w.client, None, None).await.unwrap();
    for sql in [
        decide("approved", client, fixed),
        decide("declined", lead, fixed),
        decide("declined", client, "my own words"),
    ] {
        let e = owner_as(&w, client, &sql).await.expect_err(&sql);
        assert!(e.contains("client_decision_forged"), "{sql}: {e}");
    }
    assert_eq!(
        owner_as(&w, client, &decide("declined", client, fixed)).await,
        Ok(1)
    );
    // The same write by the request path's own login is still refused or invisible.
    let direct = db::tx::with_user(&w.h.db.app, client, async |c| {
        sqlx::query("select set_config('app.allow_review_write', 'on', true)")
            .execute(&mut *c)
            .await?;
        sqlx::raw_sql(&decide("declined", client, fixed))
            .execute(&mut *c)
            .await
            .map(|r| r.rows_affected())
    })
    .await;
    assert!(!matches!(direct, Ok(n) if n > 0), "{direct:?}");

    // The function: someone of the project without the capability closes nothing.
    for (user, n) in [(w.artist, 0), (w.client, 1)] {
        let (closed, who): (usize, Option<Uuid>) =
            db::tx::with_user(&w.h.db.app, user, async |c| {
                sqlx::query("select set_config('app.allow_review_write', 'on', true)")
                    .execute(&mut *c)
                    .await?;
                let rows = sqlx::query("select * from app.close_extra_on_approval($1, now())")
                    .bind(w.review_ms.as_uuid())
                    .fetch_all(&mut *c)
                    .await?;
                let who = sqlx::query_scalar("select app.current_user_id()")
                    .fetch_one(&mut *c)
                    .await?;
                Ok::<_, sqlx::Error>((rows.len(), who))
            })
            .await
            .unwrap();
        assert_eq!((closed, who), (n, Some(user.as_uuid())));
    }
    let (status, note): (String, Option<String>) =
        sqlx::query_as("select status, decision_note from app.approval_requests where id = $1")
            .bind(request)
            .fetch_one(&s.admin)
            .await
            .unwrap();
    assert_eq!(
        (status.as_str(), note.as_deref()),
        ("declined", Some(fixed))
    );
}
