//! UX redesign S1 over HTTP: late comments, done marks, pasted feedback, one recording, "I'm
//! done" and the share check. `cargo test -p api --test it review_rules::`

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;
use crate::record_decisions as rd;
use crate::rounds::slice_b::{W, agreed, keys, unprocessable, w};

fn comment(w: &W, c: Uuid, tail: &str) -> String {
    format!("/api/projects/{}/comments/{c}/{tail}", w.p1)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn late_send_joins_and_the_panel_says_so(pool: PgPool) {
    let w = w(pool).await;
    w.draft(w.items[0], w.kiran).await;
    w.draft(w.items[0], w.kiran).await;
    w.draft(w.items[1], w.riya).await;
    let p = w.panel(&w.riya_s).await;
    assert_eq!(p["joins_round"], Value::Null);
    assert!(p.as_object().unwrap().contains_key("joins_round"));
    assert_eq!(
        p["unsent"],
        json!([
            { "name": "Riya", "mine": true, "count": 1 },
            { "name": "Kiran", "mine": false, "count": 2 },
        ])
    );
    let (_, sent) = w.send(&w.riya_s, &[]).await;
    assert_eq!(
        (&sent["number"], &sent["joined"]),
        (&json!(1), &json!(false))
    );

    w.draft(w.items[0], w.kiran).await;
    let p = w.panel(&w.kiran_s).await;
    assert_eq!(p["joins_round"], 1);
    assert_eq!(p["round_next"]["number"], 2);
    let (status, sent) = w.send(&w.kiran_s, &[]).await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    assert_eq!(sent["joined"], true);
    assert_eq!(sent["number"], 1);
    assert_eq!(sent["rounds_used"], 1);
    for s in [&w.riya_s, &w.lena_s] {
        let (_, rounds) = w.call(Method::GET, &w.rounds(), s, None).await;
        assert_eq!(rounds.as_array().unwrap().len(), 1);
        assert_eq!(rounds[0]["comment_count"], 4);
        let (_, history) = w
            .call(
                Method::GET,
                &format!("/api/projects/{}/history", w.p1),
                s,
                None,
            )
            .await;
        assert_eq!(history[0]["kind"], "feedback_sent");
        assert_eq!(history[0]["facts"]["added"], true);
        assert_eq!(history[0]["facts"]["comments"], 1);
        assert_eq!(history[0]["by"]["name"], "Kiran");
        assert!(history[1]["facts"].get("added").is_none());
    }

    // The dialog said "joins round 1"; the studio starts before the press.
    let d = w.draft(w.items[0], w.kiran).await;
    w.start_work().await;
    assert_eq!(w.panel(&w.kiran_s).await["joins_round"], Value::Null);
    let body = json!({ "drafts": [d], "joins_round": 1 });
    let (status, changed) = w
        .call(Method::POST, &w.v("send-feedback"), &w.kiran_s, Some(body))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        changed,
        json!({ "error": "round_changed", "joins_round": null,
                "round_next": { "number": 2, "limit": 3, "extra": false } })
    );
    assert_eq!(w.status_of(d).await, "pending");
    let (_, sent) = w.send(&w.kiran_s, &[]).await;
    assert_eq!(
        (&sent["number"], &sent["joined"]),
        (&json!(2), &json!(false))
    );
}

/// Everything a client reads is the same before and after a done mark; every studio person who
/// may not set it, and every client, gets the uniform 404.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn done_never_reaches_a_client(pool: PgPool) {
    let w = w(pool).await;
    let c = w.draft(w.items[0], w.kiran).await;
    w.send(&w.riya_s, &[]).await;
    w.start_work().await;
    let reads = || async {
        let mut all = Vec::new();
        for s in [&w.riya_s, &w.kiran_s] {
            for uri in [
                w.v("round"),
                w.v("comments"),
                comment(&w, c, "").trim_end_matches('/').to_string(),
                w.rounds(),
                format!("/api/projects/{}/history", w.p1),
                format!("/api/projects/{}/progress", w.p1),
                format!("/api/projects/{}", w.p1),
            ] {
                let (status, body) = w.call(Method::GET, &uri, s, None).await;
                assert_eq!(status, StatusCode::OK, "{uri}");
                all.push(body);
            }
        }
        all
    };
    let before = reads().await;
    let uri = comment(&w, c, "done");
    for s in [&w.riya_s, &w.kiran_s, &w.arun_s] {
        let (status, body) = w
            .call(Method::PUT, &uri, s, Some(json!({ "done": true })))
            .await;
        assert_eq!(
            (status, body),
            (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
        );
    }
    let (status, _) = w
        .call(
            Method::PUT,
            &uri,
            &w.lena_s,
            Some(json!({ "done": true, "x": 1 })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = w
        .call(Method::PUT, &uri, &w.lena_s, Some(json!({ "done": true })))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let after = reads().await;
    assert_eq!(after, before);
    let mut k = Vec::new();
    after.iter().for_each(|v| keys(v, &mut k));
    assert!(!k.contains(&"done".to_string()) && !k.contains(&"done_comments".to_string()));

    // The studio: the comment, My work, the fixes feed.
    let (_, list) = w.call(Method::GET, &w.v("comments"), &w.lena_s, None).await;
    assert_eq!(list["comments"][0]["done"]["by"]["name"], "Lena");
    let (_, fixes) = w.call(Method::GET, "/api/me/fixes", &w.lena_s, None).await;
    assert_eq!(fixes[0]["done"], true);

    // The share check: done apart, unchanged files by item name, studio only.
    let v2 = w.v2().await;
    let check = w.vv(v2, "share-check");
    for s in [&w.riya_s, &w.arun_s] {
        assert_eq!(
            w.call(Method::GET, &check, s, None).await.0,
            StatusCode::NOT_FOUND
        );
    }
    let audits = w.n("select count(*) from app.audit_events").await;
    let (status, body) = w.call(Method::GET, &check, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items_total"], 2);
    assert_eq!(body["compared_with"], 1);
    assert_eq!(body["unchanged_files"].as_array().unwrap().len(), 2);
    assert_eq!(body["unchanged_files"][0]["slot_name"], "Hero 16:9");
    assert!(!body.to_string().contains(".png"), "{body}");
    assert_eq!(body["done_comments"][0]["comment_id"], json!(c));
    assert_eq!(body["open_comments"], json!([]));
    assert_eq!(w.n("select count(*) from app.audit_events").await, audits);
    assert_eq!(w.n("select count(*) from app.comment_addresses").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pasted_feedback_is_all_or_nothing(pool: PgPool) {
    let w = w(pool).await;
    let uri = w.v("logged-comments/bulk");
    let post = async |s: &str, body: Value| w.call(Method::POST, &uri, s, Some(body)).await;
    let line = |b: &str| json!({ "body": b });
    for s in [&w.riya_s, &w.arun_s] {
        assert_eq!(
            post(s, json!({ "items": [line("x")] })).await.0,
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        post(&w.lena_s, json!({ "items": [] })).await,
        unprocessable("nothing_to_log")
    );
    let many: Vec<Value> = (0..51).map(|i| line(&format!("{i}"))).collect();
    assert_eq!(
        post(&w.lena_s, json!({ "items": many })).await,
        unprocessable("too_many_items")
    );
    assert_eq!(
        post(
            &w.lena_s,
            json!({ "items": [{ "body": "x", "anchor": {} }] })
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    // The last line is wrong: none is kept.
    let audits = w.n("select count(*) from app.audit_events").await;
    for (bad, code) in [
        (line("  "), "empty_comment"),
        (
            json!({ "body": "x", "item_id": Uuid::now_v7() }),
            "item_not_in_version",
        ),
        (line(&"x".repeat(4001)), "comment_too_long"),
    ] {
        assert_eq!(
            post(&w.lena_s, json!({ "items": [line("Good"), bad] })).await,
            unprocessable(code)
        );
    }
    assert_eq!(w.n("select count(*) from app.comments").await, 0);
    assert_eq!(w.n("select count(*) from app.audit_events").await, audits);

    let (status, body) = post(
        &w.lena_s,
        json!({ "items": [line("Darker cap"), { "body": "Crop", "item_id": w.items[1] }] }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // Nothing of it is the client's to see before it is recorded.
    let (_, client) = w.call(Method::GET, &w.v("comments"), &w.riya_s, None).await;
    assert_eq!(client["comments"], json!([]));
    let p = w.panel(&w.lena_s).await;
    assert_eq!(p["logged"], body["ids"]);
    assert_eq!(w.record(&w.lena_s, &[]).await.0, StatusCode::OK);
    let (_, client) = w.call(Method::GET, &w.v("comments"), &w.riya_s, None).await;
    assert_eq!(client["comments"][0]["body"], "Darker cap");
    assert_eq!(client["comments"][0]["whole_version"], true);
    assert_eq!(client["comments"][1]["whole_version"], false);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ready_tells_the_leads_and_nobody_else(pool: PgPool) {
    let w = w(pool).await;
    let p = w.panel(&w.kiran_s).await;
    // Riya leads; Sam's own role may send. Never the reader.
    assert_eq!(
        p["ready"],
        json!({ "leads": ["Riya", "Sam"], "may_tell": true })
    );
    let uri = w.v("ready");
    for s in [&w.lena_s, &w.arun_s, &w.sender_s] {
        assert_eq!(
            w.call(Method::POST, &uri, s, None).await.0,
            StatusCode::NOT_FOUND
        );
    }
    // Another project's version is the same 404.
    assert_eq!(
        w.call(
            Method::POST,
            &w.vv(Uuid::now_v7(), "ready"),
            &w.kiran_s,
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let audits = w.n("select count(*) from app.audit_events").await;
    let call = || w.call(Method::POST, &uri, &w.kiran_s, None);
    assert_eq!(
        call().await,
        (
            StatusCode::OK,
            json!({ "told": true, "leads": ["Riya", "Sam"] })
        )
    );
    assert_eq!(call().await.1["told"], false);
    let p = w.panel(&w.kiran_s).await;
    assert_eq!(p["ready"]["may_tell"], false);
    assert!(p["ready"]["told_at"].is_string());
    // Only their own: Riya's panel does not show Kiran's press, the studio's has no such key.
    assert!(w.panel(&w.riya_s).await["ready"].get("told_at").is_none());
    assert!(w.panel(&w.lena_s).await.get("ready").is_none());
    assert_eq!(w.n("select count(*) from app.audit_events").await, audits);

    // An Admin previewing the client lead does not read the notice she got; she does.
    sqlx::query(
        "insert into app.notifications (studio_id, user_id, event, category, title, created_at)          select studio_id, id, 'client_ready', 'reviews', 'Kiran is done', now()          from app.users where id = $1",
    )
    .bind(w.riya.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.riya),
            Some(&w.asha_s),
            None,
        )
        .await;
    let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    for (s, n) in [(&w.riya_s, 1), (&preview, 0)] {
        let (_, page) = w.call(Method::GET, "/api/me/notices", s, None).await;
        assert_eq!(page["items"].as_array().unwrap().len(), n);
        let (_, unread) = w.call(Method::GET, "/api/me/notices/unread", s, None).await;
        assert_eq!(unread["count"], n);
    }

    // An Admin previewing Kiran reads neither the press nor the drafts, and cannot press.
    w.draft(w.items[0], w.kiran).await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.kiran),
            Some(&w.asha_s),
            None,
        )
        .await;
    let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    let p = w.panel(&preview).await;
    assert_eq!(p["unsent"], json!([]));
    assert!(p["ready"].get("told_at").is_none());
    assert_eq!(
        w.call(Method::POST, &uri, &preview, None).await.0,
        StatusCode::FORBIDDEN
    );
}

/// "Yes to the plan, yes to 12 Dec, two changes": one call, one transaction, the right order.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_recording_runs_every_part_or_none(pool: PgPool) {
    let w = rd::world(pool).await;
    let n = async |sql: &str| rd::scalar_i64(&w, sql).await;
    let uri = format!("/api/projects/{}/record", w.p1);
    let post = async |s: &str, body: Value| rd::call(&w, Method::POST, &uri, s, Some(body)).await;

    // The plan is agreed once, a move is asked, and an update of the plan is then sent: the
    // date answer alone is refused while that update waits (lead.md R2).
    let confirm = json!({ "version": 1, "dates": rd::p1_dates(&w), "agreed": rd::agreed("Yes") });
    rd::call(
        &w,
        Method::POST,
        &rd::plan_uri(w.p1, "/send"),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(
        rd::record_confirmation(&w, w.p1, &w.lena_s, confirm)
            .await
            .0,
        StatusCode::OK
    );
    let move_id = rd::request_move(&w, w.p1, w.review, "2026-12-12").await;

    // A review version with one logged comment.
    let s = &w.h.studio;
    let slot = s.slot(w.review, 0, "Hero", w.lena).await.unwrap();
    let file = s
        .file(db::testing::NewFile {
            media_kind: "image",
            source_format: "png",
            content_type: "image/png",
            ..db::testing::NewFile::ready(w.p1, "review", "a.png", w.lena)
        })
        .await
        .unwrap();
    let v1 = s
        .version(db::testing::NewVersion {
            shared_as: Some(1),
            items: &[(slot, file)],
            ..db::testing::NewVersion::internal(w.review, 1, w.lena)
        })
        .await
        .unwrap();
    let (status, logged) = rd::call(
        &w,
        Method::POST,
        &format!("/api/projects/{}/versions/{v1}/logged-comments/bulk", w.p1),
        &w.lena_s,
        Some(json!({ "items": [{ "body": "Darker cap" }] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{logged}");
    // A new client milestone takes the plan back to Draft; sent again, it waits for a yes.
    let milestones = format!("/api/projects/{}/milestones", w.p1);
    let (status, added) = rd::call(
        &w,
        Method::POST,
        &milestones,
        &w.lena_s,
        Some(json!({ "name": "Colour review", "kind": "review",
                     "planned_start": "2026-12-14", "planned_end": "2026-12-15" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    let (status, sent) = rd::call(
        &w,
        Method::POST,
        &rd::plan_uri(w.p1, "/send"),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    let (_, plan) = rd::call(&w, Method::GET, &rd::plan_uri(w.p1, ""), &w.lena_s, None).await;
    let (_, list) = rd::call(&w, Method::GET, &milestones, &w.lena_s, None).await;
    let dates: Vec<Value> = list
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["kind"] != "internal")
        .map(|m| {
            let due = m.get("agreed_date").filter(|d| !d.is_null());
            json!({ "milestone_id": m["id"], "due_date": due.unwrap_or(&m["planned_end"]) })
        })
        .collect();
    let body = json!({
        "agreed": rd::agreed("Told me on WhatsApp"),
        "plan": { "version": plan["snapshot"]["version"], "dates": dates },
        "date_changes": [{ "id": move_id, "approve": true }],
        "feedback_version": { "version_id": v1, "logged": logged["ids"] },
    });
    let with = |key: &str, value: Value| {
        let mut b = body.clone();
        b[key] = value;
        b
    };

    let mut date_only = body.clone();
    for key in ["plan", "feedback_version"] {
        date_only.as_object_mut().unwrap().remove(key);
    }
    assert_eq!(
        post(&w.lena_s, date_only).await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "plan_sent", "part": "date_change", "id": move_id })
        )
    );

    // Who may: the uniform 404 for everyone else. What may be sent: nothing more.
    for s in [&w.riya_s, &w.arun_s] {
        assert_eq!(
            post(s, body.clone()).await,
            (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
        );
    }
    assert_eq!(
        post(&w.lena_s, with("note", json!("x"))).await.0,
        StatusCode::BAD_REQUEST
    );
    let mut nested = body.clone();
    nested["agreed"]["by"] = json!("x");
    assert_eq!(post(&w.lena_s, nested).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(
        post(&w.lena_s, json!({ "agreed": rd::agreed("x") })).await,
        unprocessable("nothing_to_record")
    );

    // The last part fails: the plan, the date and the feedback before it are undone.
    let counts = async || {
        (
            n("select count(*) from app.on_behalf_records").await,
            n("select count(*) from app.project_history").await,
            n("select count(*) from app.audit_events").await,
            n("select count(*) from app.rounds").await,
            n("select count(*) from app.date_change_requests where status = 'pending'").await,
        )
    };
    let before = counts().await;
    let (status, refused) = post(
        &w.lena_s,
        with(
            "feedback_version",
            json!({ "version_id": v1, "logged": [] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(refused["error"], "batch_changed");
    assert_eq!(refused["part"], "feedback");
    assert_eq!(refused["logged"], logged["ids"]);
    assert_eq!(
        post(&w.lena_s, with("approve_version", json!(Uuid::now_v7())))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // Another project's date change through this project.
    assert_eq!(
        post(
            &w.lena_s,
            with(
                "date_changes",
                json!([{ "id": Uuid::now_v7(), "approve": true }])
            )
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        counts().await,
        before,
        "nothing of a refused recording stays"
    );

    // All of it, and each part with its own record, history and audit.
    let (status, done) = post(&w.lena_s, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["date_changes"][0]["approved"], true);
    assert_eq!(done["feedback"]["number"], 1);
    assert_eq!(done["feedback"]["joined"], false);
    assert!(done.get("approval").is_none());
    assert_eq!(
        n("select count(*) from app.on_behalf_records").await,
        before.0 + 3
    );
    let kinds: Vec<String> =
        sqlx::query_scalar("select kind from app.project_history order by seq desc limit 3")
            .fetch_all(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        kinds,
        ["feedback_sent", "date_change_approved", "plan_confirmed"]
    );
    // The same press again: refused whole, with the part.
    let (status, again) = post(&w.lena_s, body).await;
    assert_eq!(status, StatusCode::CONFLICT, "{again}");
    assert_eq!(again["part"], "plan");
    // The client reads how and when, never who.
    let (_, history) = rd::call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/history", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert!(!history.to_string().contains("Lena"), "{history}");
}

/// Two people record the same call at once: exactly one recording, never half of each.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_recordings_race(pool: PgPool) {
    let w = w(pool).await;
    let logged = w.logged(w.items[0]).await;
    let uri = format!("/api/projects/{}/record", w.p1);
    let body = json!({
        "agreed": agreed(),
        "feedback_version": { "version_id": w.v1, "logged": [logged] },
        "approve_version": w.v1,
    });
    let (a, b) = tokio::join!(
        w.call(Method::POST, &uri, &w.lena_s, Some(body.clone())),
        w.call(Method::POST, &uri, &w.asha_s, Some(body.clone())),
    );
    let ok = [&a, &b].iter().filter(|r| r.0 == StatusCode::OK).count();
    assert_eq!(ok, 1, "{a:?} {b:?}");
    let lost = if a.0 == StatusCode::OK { b } else { a };
    assert_eq!(lost.0, StatusCode::UNPROCESSABLE_ENTITY, "{lost:?}");
    assert_eq!(
        lost.1,
        json!({ "error": "review_approved", "part": "feedback" })
    );
    assert_eq!(w.n("select count(*) from app.rounds").await, 1);
    assert_eq!(w.n("select count(*) from app.on_behalf_records").await, 2);
}

/// The record limit counts every part of one recording.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_record_limit_counts_parts(pool: PgPool) {
    let w = w(pool).await;
    sqlx::query(
        "insert into app.on_behalf_records (studio_id, project_id, subject_kind, subject_id, via, \
         agreed_on, note, recorded_by, recorded_at) \
         select p.studio_id, p.id, 'round', uuidv7(), 'call', '2026-12-01', 'x', $1, $2 \
         from app.projects p, generate_series(1, 29)",
    )
    .bind(w.lena.as_uuid())
    .bind(t0())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let logged = w.logged(w.items[0]).await;
    let uri = format!("/api/projects/{}/record", w.p1);
    let mut body = json!({
        "agreed": agreed(),
        "feedback_version": { "version_id": w.v1, "logged": [logged] },
        "approve_version": w.v1,
    });
    let (status, refused) = w
        .call(Method::POST, &uri, &w.lena_s, Some(body.clone()))
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused["limit"], "record");
    assert_eq!(w.n("select count(*) from app.rounds").await, 0);
    body.as_object_mut().unwrap().remove("approve_version");
    let (status, _) = w.call(Method::POST, &uri, &w.lena_s, Some(body)).await;
    assert_eq!(status, StatusCode::OK);
}
