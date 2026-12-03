//! FUZZ-1: an archived project is read-only for every planning write. One matrix over the
//! planning routes: each answers `422 project_archived` for an Admin who may otherwise do it,
//! and the same call works again once the project is un-archived.

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;
use crate::people_access as people;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn archived_project_refuses_every_planning_write(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let asha_s = h.session_for(asha).await;
    let artist = h
        .studio
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let project = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let ms = h
        .studio
        .milestone(
            project,
            0,
            "Layout",
            MilestoneKind::Internal,
            d(12, 6),
            d(12, 10),
        )
        .await
        .unwrap();
    let bare = h
        .studio
        .milestone(
            project,
            1,
            "Bare",
            MilestoneKind::Internal,
            d(12, 11),
            d(12, 12),
        )
        .await
        .unwrap();
    let task = h
        .studio
        .task(ms, 0, "Sketch", d(12, 6), d(12, 7), None)
        .await
        .unwrap();
    let pid = project.as_uuid();
    let mid = ms.as_uuid();
    let bid = bare.as_uuid();
    let tid = task.as_uuid();

    let cases: Vec<(Method, String, Value)> = vec![
        (
            Method::PATCH,
            format!("/api/projects/{pid}"),
            json!({ "name": "Renamed" }),
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/milestones"),
            json!({ "name": "New", "kind": "internal", "planned_start": "2026-12-11", "planned_end": "2026-12-12" }),
        ),
        (
            Method::PATCH,
            format!("/api/projects/{pid}/milestones/{mid}"),
            json!({ "name": "Layout 2" }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/milestones/{mid}/assignees"),
            json!({ "user_ids": [artist.as_uuid()] }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/milestones/{bid}/status"),
            json!({ "status": "in_progress" }),
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/milestones/{mid}/tasks"),
            json!({ "name": "Another", "planned_start": "2026-12-08", "planned_end": "2026-12-09" }),
        ),
        (
            Method::PATCH,
            format!("/api/projects/{pid}/milestones/{mid}/tasks/{tid}"),
            json!({ "name": "Sketch 2" }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/milestones/{mid}/tasks/{tid}/status"),
            json!({ "status": "in_progress" }),
        ),
        (
            Method::DELETE,
            format!("/api/projects/{pid}/milestones/{mid}/tasks/{tid}"),
            Value::Null,
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/plan/send"),
            Value::Null,
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/invitations"),
            json!({ "display_name": "Newbie", "email": "newbie@kestrel.com", "role_id": h.roles.client_reviewer.as_uuid() }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/contact"),
            json!({ "user_id": asha.as_uuid() }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/note"),
            json!({ "body": "A note" }),
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/delay-flags"),
            json!({ "arrived_on": "2026-11-30", "expected_on": "2026-11-20", "note": "late" }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/media-settings"),
            json!({ "proxy_4k": false }),
        ),
        (
            Method::DELETE,
            format!("/api/projects/{pid}/milestones/{bid}"),
            Value::Null,
        ),
    ];

    let res = h
        .call(
            Method::POST,
            &format!("/api/projects/{pid}/archive"),
            Some(&asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "archive");

    for (method, uri, body) in &cases {
        let body = if body.is_null() {
            None
        } else {
            Some(body.clone())
        };
        let res = h.call(method.clone(), uri, Some(&asha_s), body).await;
        let status = res.status();
        assert_eq!(
            (status, body_json(res).await),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({ "error": "project_archived" })
            ),
            "{method} {uri}"
        );
    }

    // Reading still works, and un-archiving gives the writes back.
    let res = h
        .get(
            &format!("/api/projects/{pid}/milestones"),
            Some(&format!("xp_session={asha_s}")),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = h
        .call(
            Method::POST,
            &format!("/api/projects/{pid}/unarchive"),
            Some(&asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "unarchive");
    let res = h
        .call(
            Method::PATCH,
            &format!("/api/projects/{pid}"),
            Some(&asha_s),
            Some(json!({ "name": "Renamed" })),
        )
        .await;
    assert!(
        res.status().is_success(),
        "edit after unarchive: {}",
        res.status()
    );
}

// ---------------------------------------------------------------------------------------------
// XSEC-1, XSEC-2: taking access away always works
// ---------------------------------------------------------------------------------------------

async fn archive(w: &people::World, what: &str) {
    let (status, _) = people::call(
        &w.h,
        Method::POST,
        &format!("/api/projects/{}/{what}", w.p1),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{what}");
}

/// XSEC-1: someone assigned on an archived project can be deactivated (it answered 422, rolled
/// everything back and left them signed in), and nothing else of the project changes.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivating_someone_on_an_archived_project_works(pool: PgPool) {
    let w = people::world(pool).await;
    let wk = people::work(&w).await;
    archive(&w, "archive").await;
    let (status, body) = people::call(
        &w.h,
        Method::PATCH,
        &format!("/api/admin/users/{}", wk.arjun),
        &w.asha_s,
        Some(json!({"status": "deactivated"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(people::assignments(&w.h, wk.arjun).await, (0, 0));
    assert_eq!(
        people::member_status(&w.h, w.p1, wk.arjun).await.as_deref(),
        Some("removed")
    );
    // Signed out.
    assert_eq!(w.h.me(&wk.arjun_s).await.status(), StatusCode::UNAUTHORIZED);
    archive(&w, "unarchive").await;
}

/// XSEC-1: erasing works the same way, for a studio person and for a client.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasing_someone_on_an_archived_project_works(pool: PgPool) {
    let w = people::world(pool).await;
    let wk = people::work(&w).await;
    archive(&w, "archive").await;
    for (user, name, session) in [
        (wk.arjun, "Arjun", &wk.arjun_s),
        (w.riya, "Riya", &w.riya_s),
    ] {
        let (status, body) = people::call(
            &w.h,
            Method::POST,
            &format!("/api/admin/people/{user}/erase"),
            &w.asha_s,
            Some(json!({"confirm_name": name, "reason": "Asked by email", "redact_notes": []})),
        )
        .await;
        assert!(status.is_success(), "{name}: {status} {body}");
        assert_eq!(w.h.me(session).await.status(), StatusCode::UNAUTHORIZED);
    }
    assert_eq!(people::assignments(&w.h, wk.arjun).await, (0, 0));
}

/// XSEC-2: a client person and a studio person can be taken off an archived project and a
/// pending invitation to it revoked; inviting, changing a role and resending stay refused.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn access_to_an_archived_project_can_be_taken_away(pool: PgPool) {
    let w = people::world(pool).await;
    let h = &w.h;
    let wk = people::work(&w).await;
    let pending = people::invited_member(
        &w,
        "Nia",
        "nia@kestrel.com",
        h.roles.client_reviewer,
        t0() + chrono::Duration::days(5),
        false,
    )
    .await;
    let gone = people::invited_member(
        &w,
        "Omar",
        "omar@kestrel.com",
        h.roles.client_reviewer,
        t0() + chrono::Duration::days(5),
        false,
    )
    .await;
    let inv: uuid::Uuid = sqlx::query_scalar("select id from app.invitations where user_id = $1")
        .bind(pending.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    archive(&w, "archive").await;
    let project = format!("/api/projects/{}", w.p1);
    let refused = (
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({"error": "project_archived"}),
    );

    // Giving or changing access: refused.
    assert_eq!(
        people::call(
            h,
            Method::PATCH,
            &format!("{project}/people/{}", w.riya),
            &w.asha_s,
            Some(json!({"role_id": h.roles.client_reviewer})),
        )
        .await,
        refused
    );
    assert_eq!(
        people::call(
            h,
            Method::POST,
            &format!("{project}/invitations"),
            &w.asha_s,
            Some(json!({"display_name": "New", "email": "new@kestrel.com", "role_id": h.roles.client_reviewer})),
        )
        .await,
        refused
    );
    assert_eq!(
        people::call(
            h,
            Method::POST,
            &format!("/api/admin/invitations/{inv}/resend"),
            &w.asha_s,
            None,
        )
        .await,
        refused
    );

    // Taking it away: allowed.
    for (what, uri) in [
        ("invitation", format!("/api/admin/invitations/{inv}")),
        ("invited client", format!("{project}/people/{gone}")),
        ("client", format!("{project}/people/{}", w.riya)),
        ("studio", format!("{project}/studio-people/{}", wk.arjun)),
    ] {
        let (status, body) = people::call(h, Method::DELETE, &uri, &w.asha_s, None).await;
        assert!(status.is_success(), "{what}: {status} {body}");
    }
    assert_eq!(
        people::scalar_i64(
            h,
            "select count(*) from app.invitations where project_id is not null and revoked_at is null"
        )
        .await,
        0
    );
    for s in [&w.riya_s, &wk.arjun_s] {
        assert_eq!(
            people::call(h, Method::GET, &project, s, None).await.0,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(people::assignments(h, wk.arjun).await, (0, 0));
    // An invitee who never got in can still be deleted.
    let (status, body) = people::call(
        h,
        Method::DELETE,
        &format!("/api/admin/users/{pending}"),
        &w.asha_s,
        None,
    )
    .await;
    assert!(status.is_success(), "{status} {body}");
}

/// The database's own rule (0037) lets through exactly the removals, whatever the path.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_archived_trigger_lets_only_removals_through(pool: PgPool) {
    let w = people::world(pool).await;
    let h = &w.h;
    let wk = people::work(&w).await;
    people::invited_member(
        &w,
        "Nia",
        "nia@kestrel.com",
        h.roles.client_reviewer,
        t0() + chrono::Duration::days(5),
        false,
    )
    .await;
    archive(&w, "archive").await;
    let (p, riya, arjun) = (w.p1, w.riya, wk.arjun);
    let role = h.roles.client_reviewer;
    let pm = format!(
        "update app.project_members set {{}} where project_id = '{p}' and user_id = '{riya}'"
    );
    let inv = format!("update app.invitations set {{}} where project_id = '{p}'");
    let marker = "select set_config('app.archived_ok', 'remove_access', true)";
    let refused = [
        pm.replace("{}", &format!("role_id = '{role}'")),
        pm.replace("{}", &format!("status = 'removed', role_id = '{role}'")),
        pm.replace("{}", "status = 'invited'"),
        inv.replace("{}", "expires_at = expires_at + interval '1 day'"),
        inv.replace(
            "{}",
            "revoked_at = now(), expires_at = expires_at + interval '1 day'",
        ),
        format!(
            "insert into app.project_members (project_id, user_id, studio_id, role_id, status) select '{p}', '{}', studio_id, null, 'active' from app.projects where id = '{p}'",
            w.asha
        ),
        // Assignments end only as part of taking a person's access away (the marker)...
        format!("delete from app.milestone_assignees where user_id = '{arjun}'"),
        format!("update app.tasks set assignee_user_id = null where assignee_user_id = '{arjun}'"),
        // ...and the marker lets nothing else through.
        format!(
            "{marker}; update app.tasks set assignee_user_id = null, name = 'x' where assignee_user_id = '{arjun}'"
        ),
        format!(
            "{marker}; update app.tasks set assignee_user_id = '{}' where assignee_user_id = '{arjun}'",
            w.asha
        ),
        format!("{marker}; delete from app.tasks where project_id = '{p}'"),
        format!("{marker}; update app.milestones set name = 'x' where project_id = '{p}'"),
        format!(
            "{marker}; {}",
            pm.replace("{}", &format!("role_id = '{role}'"))
        ),
    ];
    let allowed = [
        pm.replace("{}", "status = 'removed'"),
        inv.replace("{}", "revoked_at = now()"),
        format!("{marker}; delete from app.milestone_assignees where user_id = '{arjun}'"),
        format!(
            "{marker}; update app.tasks set assignee_user_id = null where assignee_user_id = '{arjun}'"
        ),
    ];
    let run = async |sql: &str| {
        let mut tx = h.db.app.begin().await.unwrap();
        sqlx::query("select set_config('app.user_id', $1, true)")
            .bind(w.asha.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        // Several statements: the simple protocol. The transaction rolls back.
        sqlx::raw_sql(sql)
            .execute(&mut *tx)
            .await
            .map(|r| r.rows_affected())
    };
    for sql in &refused {
        let e = run(sql).await.expect_err(sql).to_string();
        assert!(e.contains("project_archived"), "{sql}: {e}");
    }
    for sql in &allowed {
        assert!(run(sql).await.expect(sql) > 0, "{sql}");
    }
    // A removed person does not come back.
    sqlx::query("update app.project_members set status = 'removed' where user_id = $1")
        .bind(riya.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let e = run(&pm.replace("{}", "status = 'active'"))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("project_archived"), "{e}");
}

/// The trigger is for the request path only: every guarded table lets the worker and the
/// notifier through (as their own role, not as `xp_app`), and neither may write them at all.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_archived_trigger_never_meets_the_worker_or_the_notifier(pool: PgPool) {
    let tables: Vec<String> = sqlx::query_scalar(
        "select distinct c.oid::regclass::text from pg_trigger t \
         join pg_class c on c.oid = t.tgrelid join pg_proc f on f.oid = t.tgfoid \
         where f.proname = 'refuse_when_archived'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    // With qc_requests (0049).
    assert_eq!(tables.len(), 12, "{tables:?}");
    for table in &tables {
        for role in ["xp_worker", "xp_notifier", "xp_ops"] {
            let writes: bool = sqlx::query_scalar(
                "select has_table_privilege($1, $2, 'insert, update, delete') \
                     or has_any_column_privilege($1, $2, 'insert, update')",
            )
            .bind(role)
            .bind(table)
            .fetch_one(&pool)
            .await
            .unwrap();
            assert!(!writes, "{role} writes {table}: check the archived trigger");
        }
    }
}
