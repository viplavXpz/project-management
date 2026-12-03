//! Pass on (the team runs itself, Task 4): who may be picked, all or nothing, races, guests, and
//! nothing of it at the client. `cargo test -p api --test it hand_over::`

use axum::http::{Method, StatusCode};
use chrono::{Duration, NaiveDate};
use domain::ids::{CommentId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;
use crate::rounds::slice_b::{W, unprocessable, w};

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

/// The world of the rounds tests, its files uploaded by Arun, and `n` comments sent: all his.
struct T {
    w: W,
    arun: UserId,
    mia: UserId,
    mia_s: String,
    comments: Vec<Uuid>,
}

async fn t(pool: PgPool, n: usize) -> T {
    let w = w(pool).await;
    let arun: Uuid = sqlx::query_scalar("select id from app.users where display_name = 'Arun'")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.files set uploaded_by = $1")
        .bind(arun)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    // Full-time, not on the project.
    let mia =
        w.h.studio
            .staff("Mia", "mia@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    let mut comments = Vec::new();
    for _ in 0..n {
        comments.push(w.draft(w.items[0], w.kiran).await);
    }
    let (status, body) = w.send(&w.riya_s, &[]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    T {
        mia_s: w.h.session_for(mia).await,
        w,
        arun: UserId(arun),
        mia,
        comments,
    }
}

impl T {
    async fn pass(&self, s: &str, ids: &[Uuid], to: UserId) -> (StatusCode, Value) {
        self.post(s, json!({ "comment_ids": ids, "to": to })).await
    }
    async fn post(&self, s: &str, body: Value) -> (StatusCode, Value) {
        let uri = format!("/api/projects/{}/hand-over", self.w.p1);
        self.w.call(Method::POST, &uri, s, Some(body)).await
    }
    async fn people(&self, s: &str) -> Vec<Value> {
        let uri = format!("/api/projects/{}/colleagues?for=hand_over", self.w.p1);
        let (status, body) = self.w.call(Method::GET, &uri, s, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body.as_array().unwrap().clone()
    }
    async fn holder(&self, c: Uuid) -> Option<Uuid> {
        sqlx::query_scalar("select assignee_id from app.comment_assignments where comment_id = $1")
            .bind(c)
            .fetch_optional(&self.w.h.db.admin)
            .await
            .unwrap()
    }
    /// `(status, guest)` of a person's membership of the project.
    async fn member(&self, who: UserId) -> Option<(String, bool)> {
        sqlx::query_as(
            "select status, guest from app.project_members where project_id = $1 and user_id = $2",
        )
        .bind(self.w.p1.as_uuid())
        .bind(who.as_uuid())
        .fetch_optional(&self.w.h.db.admin)
        .await
        .unwrap()
    }
    async fn sees_project(&self, s: &str) -> bool {
        let uri = format!("/api/projects/{}", self.w.p1);
        self.w.call(Method::GET, &uri, s, None).await.0 == StatusCode::OK
    }
    fn tick(&self, secs: i64) {
        let now = domain::clock::Clock::now(&*self.w.h.clock);
        self.w.h.clock.set(now + Duration::seconds(secs));
    }
    async fn close(&self, c: Uuid) {
        sqlx::query(
            "update app.comments set status = 'not_changing', not_changing_reason = 'x' \
             where id = $1",
        )
        .bind(c)
        .execute(&self.w.h.db.admin)
        .await
        .unwrap();
    }
    /// What the periodic runner does: a connection of the app's login with no user.
    async fn run_release(&self, after_secs: i64) -> u32 {
        let mut tx = self.w.h.db.app.begin().await.unwrap();
        let n = db::hand_over::release_spent_guests(&mut tx, t0() + Duration::seconds(after_secs))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        n
    }
}

fn moved(n: u32) -> (StatusCode, Value) {
    (StatusCode::OK, json!({ "moved": n }))
}

/// D7 as a table: who the caller may pass on to, in the picker and at the press alike.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn who_work_can_be_passed_on_to(pool: PgPool) {
    let t = t(pool, 1).await;
    let s = &t.w.h.studio;
    let role = t.w.h.roles.freelancer;
    let free = async |name: &str, ends: NaiveDate, on: bool| {
        let mail = format!("{}@mail.com", name.to_lowercase());
        let u = s.freelancer(name, &mail, role, ends).await.unwrap();
        if on {
            s.assign(t.w.p1, u).await.unwrap();
        }
        u
    };
    let fon = free("Fon", d(12, 31), true).await;
    let foff = free("Foff", d(12, 31), false).await;
    let fended = free("Fended", d(11, 30), true).await;
    let gone = s
        .staff("Gone", "gone@xperie.nz", t.w.h.roles.artist)
        .await
        .unwrap();
    sqlx::query(
        "update app.users set status = 'deactivated', deactivated_at = now() where id = $1",
    )
    .bind(gone.as_uuid())
    .execute(&t.w.h.db.admin)
    .await
    .unwrap();
    let no = unprocessable("not_available");
    let c = t.comments[0];
    let nobody = UserId(Uuid::now_v7());

    // (caller, to, may): an artist first, then a freelancer on the project.
    let fon_s = t.w.h.session_for(fon).await;
    let table = [
        ("artist", t.w.lena, true),
        ("artist", t.mia, true),
        ("artist", fon, true),
        ("artist", foff, false),
        ("artist", fended, false),
        ("artist", gone, false),
        ("artist", t.w.riya, false),
        ("artist", t.arun, false),
        ("artist", nobody, false),
        ("freelancer", t.arun, true),
        ("freelancer", t.w.lena, true),
        ("freelancer", t.mia, false),
        ("freelancer", foff, false),
        ("freelancer", fon, false),
    ];
    for (who, to, may) in table {
        let (session, me) = match who {
            "artist" => (&t.w.arun_s, t.arun),
            _ => (&fon_s, fon),
        };
        // Back to the caller, and nobody is a guest from the step before.
        sqlx::query(
            "update app.comment_assignments set assignee_id = $1, passed_from = null, \
             assigned_by = $1",
        )
        .bind(me.as_uuid())
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
        sqlx::query("delete from app.project_members where guest")
            .execute(&t.w.h.db.admin)
            .await
            .unwrap();
        let listed = t
            .people(session)
            .await
            .iter()
            .any(|p| p["user_id"] == json!(to));
        assert_eq!(listed, may, "{who} -> {to:?} in the picker");
        let got = t.pass(session, &[c], to).await;
        if may {
            assert_eq!(got, moved(1), "{who} -> {to:?}");
            assert_eq!(t.holder(c).await, Some(to.as_uuid()));
        } else {
            assert_eq!(got, no, "{who} -> {to:?}");
            assert_eq!(t.holder(c).await, Some(me.as_uuid()));
        }
    }
    // The Lead's own assignment stays as narrow as it was.
    let uri = format!("/api/projects/{}/comments/{c}/assignee", t.w.p1);
    assert_eq!(
        t.w.call(
            Method::PUT,
            &uri,
            &t.w.lena_s,
            Some(json!({ "user_id": t.mia }))
        )
        .await,
        unprocessable("not_on_project")
    );
}

/// The picker says how busy people are, and nothing of where.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_picker_counts_days_and_names_no_project(pool: PgPool) {
    let t = t(pool, 1).await;
    let s = &t.w.h.studio;
    let co = s.client_company("Secretive").await.unwrap();
    let other: ProjectId = s.project(co, "SEC-9", "Hidden launch").await.unwrap();
    let ms = s
        .milestone(
            other,
            1,
            "Hidden work",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 31),
        )
        .await
        .unwrap();
    sqlx::query("update app.milestones set dates_placeholder = false")
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    // Tue 1 to Sat 5 Dec are the next five working days.
    let omar = s
        .staff("Omar", "omar@xperie.nz", t.w.h.roles.artist)
        .await
        .unwrap();
    let kavya = s
        .staff("Kavya", "kavya@xperie.nz", t.w.h.roles.artist)
        .await
        .unwrap();
    s.task(ms, 1, "Hidden a", d(11, 20), d(12, 1), Some(omar))
        .await
        .unwrap();
    s.task(ms, 2, "Hidden b", d(12, 3), d(12, 4), Some(kavya))
        .await
        .unwrap();
    s.task(ms, 3, "Hidden c", d(12, 1), d(12, 24), Some(t.w.lena))
        .await
        .unwrap();
    s.task(ms, 4, "Hidden d", d(12, 14), d(12, 24), Some(t.mia))
        .await
        .unwrap();
    let people = t.people(&t.w.arun_s).await;
    let row = |name: &str| {
        let p = people.iter().find(|p| p["name"] == name).unwrap();
        json!([
            p["free_from"],
            p["busy_days"],
            p["suggested"],
            p["on_project"]
        ])
    };
    assert_eq!(row("Mia"), json!(["2026-12-01", 0, true, false]));
    assert_eq!(row("Omar"), json!(["2026-12-02", 1, true, false]));
    assert_eq!(row("Kavya"), json!(["2026-12-05", 2, false, false]));
    assert_eq!(row("Lena"), json!([null, 5, false, true]));
    let suggested: Vec<bool> = people
        .iter()
        .map(|p| p["suggested"].as_bool().unwrap())
        .collect();
    assert!(suggested.is_sorted_by(|a, b| a >= b), "{people:?}");
    let text = json!(people).to_string();
    for word in ["Hidden", "SEC-9", "Secretive", "12-24", "12-14"] {
        assert!(!text.contains(word), "{word}");
    }
    assert!(!text.contains(&other.to_string()) && !text.contains(&ms.to_string()));
    let keys: Vec<&String> = people[0].as_object().unwrap().keys().collect();
    // `checked_last` is for QC.
    assert_eq!(keys.len(), 8, "{keys:?}");

    // The database function alone: the same limits, and nothing for a client or an outsider.
    let spans =
        async |who: UserId, project: ProjectId, to: NaiveDate| -> Vec<(NaiveDate, NaiveDate)> {
            db::tx::with_user(&t.w.h.db.app, who, async |c| {
                sqlx::query_as("select from_day, to_day from app.colleagues_busy($1, $2, $3)")
                    .bind(project.as_uuid())
                    .bind(d(12, 1))
                    .bind(to)
                    .fetch_all(c)
                    .await
            })
            .await
            .unwrap()
        };
    let seen = spans(t.arun, t.w.p1, d(12, 5)).await;
    assert!(!seen.is_empty());
    assert!(seen.iter().all(|(a, b)| *a >= d(12, 1) && *b <= d(12, 5)));
    assert!(spans(t.arun, other, d(12, 5)).await.is_empty());
    assert!(spans(t.w.riya, t.w.p1, d(12, 5)).await.is_empty());

    // Clients and people outside the project: the uniform 404, also with a bad query.
    for session in [&t.w.riya_s, &t.w.kiran_s, &t.mia_s] {
        for tail in ["colleagues?for=qc", "colleagues?for=x", "colleagues"] {
            let uri = format!("/api/projects/{}/{tail}", t.w.p1);
            assert_eq!(
                t.w.call(Method::GET, &uri, session, None).await,
                (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
            );
        }
    }
    let uri = format!("/api/projects/{}/colleagues?for=x", t.w.p1);
    let (status, _) = t.w.call(Method::GET, &uri, &t.w.arun_s, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fifty_comments_move_together_or_not_at_all(pool: PgPool) {
    let t = t(pool, 50).await;
    let all = &t.comments;
    // Everyone else: a client, someone outside, and a colleague who does not have them.
    let zoe =
        t.w.h
            .studio
            .staff("Zoe", "zoe@xperie.nz", t.w.h.roles.artist)
            .await
            .unwrap();
    t.w.h.studio.assign(t.w.p1, zoe).await.unwrap();
    let zoe_s = t.w.h.session_for(zoe).await;
    for s in [&t.w.riya_s, &t.w.kiran_s, &t.mia_s] {
        assert_eq!(t.pass(s, all, t.w.lena).await.0, StatusCode::NOT_FOUND);
    }
    assert_eq!(
        t.pass(&zoe_s, all, zoe).await,
        unprocessable("not_yours_anymore")
    );
    // The rules of the body.
    let too_many: Vec<Uuid> = (0..51).map(|_| Uuid::now_v7()).collect();
    assert_eq!(
        t.pass(&t.w.arun_s, &too_many, zoe).await,
        unprocessable("too_many_items")
    );
    assert_eq!(
        t.pass(&t.w.arun_s, &[], zoe).await,
        unprocessable("nothing_to_assign")
    );
    assert_eq!(
        t.post(
            &t.w.arun_s,
            json!({ "comment_ids": all, "to": zoe, "reason": "x".repeat(301) })
        )
        .await,
        unprocessable("reason_too_long")
    );

    // One of them is closed, done, somebody else's, a draft or unknown: none moves.
    let last = all[49];
    let nothing_moved = async || {
        assert_eq!(
            t.w.n(
                "select count(*) from app.comment_assignments a join app.users u \
                   on u.id = a.assignee_id where u.display_name = 'Arun'"
            )
            .await
                + i64::from(t.holder(last).await != Some(t.arun.as_uuid())),
            50
        );
        assert_eq!(t.member(t.mia).await, None, "no access either");
    };
    let done = format!("/api/projects/{}/comments/{last}/done", t.w.p1);
    let put = async |on: bool| {
        let r =
            t.w.call(Method::PUT, &done, &t.w.arun_s, Some(json!({ "done": on })));
        assert_eq!(r.await.0, StatusCode::NO_CONTENT);
    };
    put(true).await;
    assert_eq!(
        t.pass(&t.w.arun_s, all, t.mia).await,
        unprocessable("comment_closed")
    );
    assert_eq!(t.w.n("select count(*) from app.comment_done").await, 1);
    nothing_moved().await;
    put(false).await;
    sqlx::query("update app.comment_assignments set assignee_id = $1 where comment_id = $2")
        .bind(t.w.lena.as_uuid())
        .bind(last)
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(
        t.pass(&t.w.arun_s, all, t.mia).await,
        unprocessable("not_yours_anymore")
    );
    nothing_moved().await;
    let draft = t.w.draft(t.w.items[0], t.w.kiran).await;
    for hidden in [draft, Uuid::now_v7()] {
        let mut ids = all[..49].to_vec();
        ids.push(hidden);
        assert_eq!(
            t.pass(&t.w.arun_s, &ids, t.mia).await.0,
            StatusCode::NOT_FOUND
        );
        nothing_moved().await;
    }

    // A Lead may, whoever has them.
    assert_eq!(t.pass(&t.w.lena_s, all, t.mia).await, moved(50));
    for c in all {
        assert_eq!(t.holder(*c).await, Some(t.mia.as_uuid()));
    }
    assert_eq!(
        t.w.n("select count(*) from app.audit_events where action = 'comment.assigned'")
            .await,
        50
    );
    assert_eq!(
        t.w.n("select count(*) from app.audit_events where action = 'comments.handed_over'")
            .await,
        1
    );
    // Again changes nothing.
    assert_eq!(t.pass(&t.w.lena_s, all, t.mia).await, moved(0));

    sqlx::query("update app.projects set archived_at = now()")
        .execute(&t.w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(
        t.pass(&t.w.lena_s, all, t.arun).await,
        unprocessable("project_archived")
    );
}

/// Who has it, why, and who was let in: nothing a client reads changes, nor do their hints.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_over_never_reaches_a_client(pool: PgPool) {
    let t = t(pool, 2).await;
    let reads = async || {
        let mut all = Vec::new();
        for s in [&t.w.riya_s, &t.w.kiran_s] {
            for uri in [
                t.w.v("comments"),
                t.w.rounds(),
                format!("/api/projects/{}/history", t.w.p1),
                format!("/api/projects/{}/progress", t.w.p1),
                format!("/api/projects/{}", t.w.p1),
            ] {
                let (status, body) = t.w.call(Method::GET, &uri, s, None).await;
                assert_eq!(status, StatusCode::OK, "{uri}");
                all.push(body.to_string());
            }
        }
        all
    };
    let before = reads().await;
    let client_hints = "select count(*) from app.live_events where audience in ('client', 'both')";
    let hints = t.w.n(client_hints).await;
    let reason = "Out on Friday";
    assert_eq!(
        t.post(
            &t.w.arun_s,
            json!({ "comment_ids": t.comments, "to": t.mia, "reason": reason })
        )
        .await,
        moved(2)
    );
    assert_eq!(reads().await, before, "byte for byte");
    assert_eq!(t.w.n(client_hints).await, hints);
    assert!(before.iter().all(|b| !b.contains("guest")));
    // The studio's pages hear: the project's comments, and both people's work.
    for who in [t.arun, t.mia] {
        let sql = format!(
            "select count(*) from app.live_events where audience = 'user' and topic = 'work' \
             and user_id = '{who}'"
        );
        assert!(t.w.n(&sql).await >= 1, "{who}");
    }
    // The reason is in the studio's audit log, which no client reads.
    assert_eq!(
        t.w.n("select count(*) from app.audit_events where data ->> 'reason' = 'Out on Friday'")
            .await,
        3
    );
    // A passed-on comment closes the round to late ones (D6).
    assert_eq!(t.w.panel(&t.w.kiran_s).await["joins_round"], Value::Null);
}

// ---------------------------------------------------------------------------------------------
// Races (Review Focus 3)
// ---------------------------------------------------------------------------------------------

/// Both requests queue on the project lock in the order given; each runs whole.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_hand_overs_at_once_have_one_winner(pool: PgPool) {
    let t = t(pool, 1).await;
    for _ in 0..3 {
        let (a, b) = tokio::join!(
            t.pass(&t.w.arun_s, &t.comments, t.mia),
            t.pass(&t.w.arun_s, &t.comments, t.w.lena),
        );
        let mut got = [a, b];
        got.sort_by_key(|r| r.0);
        assert_eq!(got, [moved(1), unprocessable("not_yours_anymore")]);
        assert_eq!(
            t.w.n("select count(*) from app.comment_assignments").await,
            1
        );
        sqlx::query("update app.comment_assignments set assignee_id = $1, assigned_by = $1")
            .bind(t.arun.as_uuid())
            .execute(&t.w.h.db.admin)
            .await
            .unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_over_against_done_loses_no_status(pool: PgPool) {
    let t = t(pool, 1).await;
    let c = t.comments[0];
    let done = format!("/api/projects/{}/comments/{c}/done", t.w.p1);
    for _ in 0..4 {
        let (a, b) = tokio::join!(
            t.pass(&t.w.arun_s, &t.comments, t.mia),
            t.w.call(
                Method::PUT,
                &done,
                &t.w.arun_s,
                Some(json!({ "done": true }))
            ),
        );
        let marks = t.w.n("select count(*) from app.comment_done").await;
        if a == moved(1) {
            // Passed on first: no longer theirs to finish, and the new holder starts with it open.
            assert_eq!(b.0, StatusCode::NOT_FOUND);
            assert_eq!(t.holder(c).await, Some(t.mia.as_uuid()));
            assert_eq!(marks, 0);
        } else {
            // Finished first: it stays finished, and theirs.
            assert_eq!(a, unprocessable("comment_closed"));
            assert_eq!(b.0, StatusCode::NO_CONTENT);
            assert_eq!(t.holder(c).await, Some(t.arun.as_uuid()));
            assert_eq!(marks, 1);
        }
        sqlx::raw_sql("delete from app.comment_done")
            .execute(&t.w.h.db.admin)
            .await
            .unwrap();
        sqlx::query("update app.comment_assignments set assignee_id = $1, assigned_by = $1")
            .bind(t.arun.as_uuid())
            .execute(&t.w.h.db.admin)
            .await
            .unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_over_against_a_leads_assignment_leaves_the_leads(pool: PgPool) {
    let t = t(pool, 1).await;
    let c = t.comments[0];
    let uri = format!("/api/projects/{}/comments/{c}/assignee", t.w.p1);
    for _ in 0..3 {
        let (a, b) = tokio::join!(
            t.pass(&t.w.arun_s, &t.comments, t.mia),
            t.w.call(
                Method::PUT,
                &uri,
                &t.w.lena_s,
                Some(json!({ "user_id": t.w.lena }))
            ),
        );
        assert_eq!(b.0, StatusCode::NO_CONTENT);
        assert!(
            a == moved(1) || a == unprocessable("not_yours_anymore"),
            "{a:?}"
        );
        // Whichever came first, the Lead's word stands and there is one holder.
        assert_eq!(t.holder(c).await, Some(t.w.lena.as_uuid()));
        sqlx::query("update app.comment_assignments set assignee_id = $1, assigned_by = $1")
            .bind(t.arun.as_uuid())
            .execute(&t.w.h.db.admin)
            .await
            .unwrap();
    }
}

// ---------------------------------------------------------------------------------------------
// Guests (D8) and Undo
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guest_sees_the_project_until_the_last_work_is_closed(pool: PgPool) {
    let t = t(pool, 2).await;
    assert!(!t.sees_project(&t.mia_s).await);
    assert_eq!(t.pass(&t.w.arun_s, &t.comments, t.mia).await, moved(2));
    assert_eq!(t.member(t.mia).await, Some(("active".into(), true)));
    assert!(t.sees_project(&t.mia_s).await);
    let (_, work) = t.w.call(Method::GET, "/api/me/work", &t.mia_s, None).await;
    assert!(
        work.to_string().contains(&t.comments[0].to_string()),
        "{work}"
    );

    t.close(t.comments[0]).await;
    assert_eq!(t.run_release(3600).await, 0, "one is still open");
    assert!(t.sees_project(&t.mia_s).await);
    // Finished but not yet with the client: still open work.
    let done = format!("/api/projects/{}/comments/{}/done", t.w.p1, t.comments[1]);
    t.w.call(Method::PUT, &done, &t.mia_s, Some(json!({ "done": true })))
        .await;
    assert_eq!(t.run_release(3600).await, 0);
    t.close(t.comments[1]).await;
    assert_eq!(t.run_release(3600).await, 1);
    assert_eq!(t.run_release(3600).await, 0, "once");
    assert!(!t.sees_project(&t.mia_s).await);
    assert_eq!(t.member(t.mia).await, Some(("removed".into(), true)));
    assert_eq!(
        t.w.n("select count(*) from app.comment_assignments").await,
        0
    );
    assert_eq!(
        t.w.n(
            "select count(*) from app.audit_events where action = 'project_member.released' \
               and actor_user_id is null and data ->> 'reason' = 'guest_work_done'"
        )
        .await,
        1
    );
    // A normal member with nothing to do stays, as today.
    assert_eq!(t.member(t.arun).await, Some(("active".into(), false)));
    assert!(t.sees_project(&t.w.arun_s).await);
    // Nobody can run the sweep as themself, nor end a guest of a project they do not see.
    for (who, sql) in [
        (t.arun, "select app.release_spent_guests(now())".to_string()),
        (
            t.mia,
            format!(
                "select app.release_spent_guests(now(), '{}', '{}')",
                t.w.p1, t.mia
            ),
        ),
        (
            t.w.riya,
            format!(
                "select app.release_spent_guests(now(), '{}', '{}')",
                t.w.p1, t.mia
            ),
        ),
        (
            t.w.riya,
            format!("select app.ensure_guest('{}', '{}', now())", t.w.p1, t.mia),
        ),
        (
            t.mia,
            format!("select app.ensure_guest('{}', '{}', now())", t.w.p1, t.mia),
        ),
    ] {
        let r: Result<(), sqlx::Error> = db::tx::with_user(&t.w.h.db.app, who, async |c| {
            sqlx::query(&sql).execute(c).await.map(|_| ())
        })
        .await;
        assert!(r.unwrap_err().to_string().contains("not_allowed"), "{sql}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_milestone_keeps_a_guest_and_open_comments_outlive_it(pool: PgPool) {
    let t = t(pool, 1).await;
    assert_eq!(t.pass(&t.w.arun_s, &t.comments, t.mia).await, moved(1));
    let assign = async |users: Vec<UserId>| {
        let r = db::tx::with_user(&t.w.h.db.app, t.w.lena, async |c| {
            db::milestones::set_assignees_consented(
                c,
                t.w.ms,
                &users,
                false,
                d(12, 1),
                t.w.lena,
                t0(),
            )
            .await
        })
        .await
        .unwrap();
        assert!(matches!(r, db::milestones::AssignOutcome::Applied), "{r:?}");
    };
    // The milestone goes while the comment is open: no question, and they stay.
    assign(vec![t.mia]).await;
    assign(vec![]).await;
    assert!(t.sees_project(&t.mia_s).await);
    assert_eq!(t.holder(t.comments[0]).await, Some(t.mia.as_uuid()));
    // The comment is closed while they have the milestone: they stay.
    assign(vec![t.mia]).await;
    t.close(t.comments[0]).await;
    assert_eq!(t.run_release(3600).await, 0);
    assert!(t.sees_project(&t.mia_s).await);
}

/// An ended freelancer, or one who was a member once, is not brought back by a hand-over.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_cannot_be_brought_back(pool: PgPool) {
    let t = t(pool, 1).await;
    for (name, ends) in [("Old", d(11, 30)), ("Away", d(12, 31))] {
        let f =
            t.w.h
                .studio
                .freelancer(
                    name,
                    &format!("{name}@mail.com").to_lowercase(),
                    t.w.h.roles.freelancer,
                    ends,
                )
                .await
                .unwrap();
        t.w.h
            .studio
            .member(t.w.p1, f, None, db::testing::MemberStatus::Removed)
            .await
            .unwrap();
        for s in [&t.w.arun_s, &t.w.lena_s] {
            assert_eq!(
                t.pass(s, &t.comments, f).await,
                unprocessable("not_available"),
                "{name}"
            );
        }
        assert_eq!(t.member(f).await, Some(("removed".into(), false)));
        let r: Result<bool, sqlx::Error> = db::tx::with_user(&t.w.h.db.app, t.w.lena, async |c| {
            db::hand_over::ensure_guest(c, t.w.p1, f, t.w.lena, t0()).await
        })
        .await;
        assert!(r.is_err(), "nor by the function itself");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_goes_back_and_ends_the_access_it_gave(pool: PgPool) {
    let t = t(pool, 2).await;
    let c = &t.comments;
    assert_eq!(t.pass(&t.w.arun_s, c, t.mia).await, moved(2));
    // Back to the first person only, by the one who passed it on.
    assert_eq!(
        t.pass(&t.w.arun_s, c, t.w.lena).await,
        unprocessable("not_yours_anymore")
    );
    t.tick(20);
    assert_eq!(t.pass(&t.w.arun_s, c, t.arun).await, moved(2));
    assert_eq!(t.holder(c[0]).await, Some(t.arun.as_uuid()));
    assert_eq!(t.member(t.mia).await, Some(("removed".into(), true)));
    assert!(!t.sees_project(&t.mia_s).await);
    // An Undo is not undone by whom it was taken from.
    assert_eq!(t.pass(&t.mia_s, c, t.mia).await.0, StatusCode::NOT_FOUND);

    // Too late.
    assert_eq!(t.pass(&t.w.arun_s, c, t.mia).await, moved(2));
    t.tick(31);
    assert_eq!(
        t.pass(&t.w.arun_s, c, t.arun).await,
        unprocessable("not_yours_anymore")
    );
    // The new holder hands it back: the same, and their access ends at once.
    assert_eq!(t.pass(&t.mia_s, &c[..1], t.arun).await, moved(1));
    assert!(t.sees_project(&t.mia_s).await, "one is left");
    assert_eq!(t.pass(&t.mia_s, &c[1..], t.arun).await, moved(1));
    assert!(!t.sees_project(&t.mia_s).await);

    // The new holder started: no Undo behind their back.
    assert_eq!(t.pass(&t.w.arun_s, c, t.mia).await, moved(2));
    t.tick(5);
    let start = format!("/api/projects/{}/comments/{}/status", t.w.p1, c[0]);
    let (status, body) =
        t.w.call(
            Method::POST,
            &start,
            &t.mia_s,
            Some(json!({ "action": "start" })),
        )
        .await;
    assert!(status.is_success(), "{status} {body}");
    assert_eq!(
        t.pass(&t.w.arun_s, c, t.arun).await,
        unprocessable("not_yours_anymore")
    );
}

/// A guest who passes on their last comment can still undo it; the sweep waits for that.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_sweep_waits_for_an_undo(pool: PgPool) {
    let t = t(pool, 1).await;
    assert_eq!(t.pass(&t.w.arun_s, &t.comments, t.mia).await, moved(1));
    assert_eq!(t.pass(&t.mia_s, &t.comments, t.w.lena).await, moved(1));
    assert_eq!(t.run_release(10).await, 0);
    assert_eq!(t.pass(&t.mia_s, &t.comments, t.mia).await, moved(1));
    assert_eq!(t.pass(&t.mia_s, &t.comments, t.w.lena).await, moved(1));
    assert_eq!(t.run_release(600).await, 1);
    assert!(!t.sees_project(&t.mia_s).await);
    assert_eq!(
        t.holder(t.comments[0]).await,
        Some(t.w.lena.as_uuid()),
        "what they passed on stays where it is"
    );
}

/// The database's own refusal of a comment that is not one of the project.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_projects_comment_is_not_found(pool: PgPool) {
    let t = t(pool, 1).await;
    let co = t.w.h.studio.client_company("Other").await.unwrap();
    let p2 = t.w.h.studio.project(co, "OTH-1", "Beta").await.unwrap();
    let r = db::tx::with_user(&t.w.h.db.app, t.w.lena, async |c| {
        db::hand_over::hand_over(
            c,
            p2,
            &[CommentId(t.comments[0])],
            t.arun,
            None,
            t.w.lena,
            true,
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(r, db::versions::Outcome::NotFound);
}
