//! Pass on (the team runs itself, Task 4): who may be picked, all or nothing, races, guests, and
//! nothing of it at the client. `cargo test -p api --test it hand_over::`

use std::future::Future;

use axum::http::{Method, StatusCode};
use chrono::{Duration, NaiveDate};
use db::testing::{NewFile, NewVersion};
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
             assigned_by = $2",
        )
        .bind(me.as_uuid())
        .bind(t.w.lena.as_uuid())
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
    // UX 10.1: a role that reaches every project counts as "on" this one only with work here;
    // Lena's booked days are on another project.
    assert_eq!(row("Lena"), json!([null, 5, false, false]));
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
    // `checked_last` is for QC; UX 10.1 adds the role's name (a freelancer's last day only when
    // there is one).
    assert_eq!(keys.len(), 9, "{keys:?}");
    assert!(keys.iter().any(|k| *k == "role_name"), "{keys:?}");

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
    // The reason is in the studio's audit log once, which no client reads.
    assert_eq!(
        t.w.n("select count(*) from app.audit_events where data ->> 'reason' = 'Out on Friday'")
            .await,
        1
    );
    // A passed-on comment closes the round to late ones (D6).
    assert_eq!(t.w.panel(&t.w.kiran_s).await["joins_round"], Value::Null);
}

// ---------------------------------------------------------------------------------------------
// Races (Review Focus 3)
// ---------------------------------------------------------------------------------------------

impl T {
    /// Requests of this database waiting for a lock.
    async fn until_waiting(&self, n: i64) {
        for _ in 0..1000 {
            let waiting = "select count(*) from pg_stat_activity \
                           where datname = current_database() and wait_event_type = 'Lock'";
            if self.w.n(waiting).await >= n {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!("{n} requests never queued on the project lock");
    }
    /// Both requests queue on the project lock, `first` before `second`; the second decides on
    /// what the first committed.
    async fn in_order<A, B>(
        &self,
        first: impl Future<Output = A>,
        second: impl Future<Output = B>,
    ) -> (A, B) {
        let mut gate = self.w.h.db.admin.begin().await.unwrap();
        sqlx::query("select 1 from app.projects where id = $1 for update")
            .bind(self.w.p1.as_uuid())
            .execute(&mut *gate)
            .await
            .unwrap();
        tokio::join!(first, async {
            self.until_waiting(1).await;
            let (b, ()) = tokio::join!(second, async {
                self.until_waiting(2).await;
                gate.commit().await.unwrap();
            });
            b
        })
    }
    /// The comments are Arun's again, given by the Lead.
    async fn back_to_arun(&self) {
        sqlx::query(
            "update app.comment_assignments set assignee_id = $1, assigned_by = $2, \
             passed_from = null",
        )
        .bind(self.arun.as_uuid())
        .bind(self.w.lena.as_uuid())
        .execute(&self.w.h.db.admin)
        .await
        .unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_hand_overs_at_once_have_one_winner(pool: PgPool) {
    let t = t(pool, 1).await;
    for (a, b) in [(t.mia, t.w.lena), (t.w.lena, t.mia)] {
        let got = t
            .in_order(
                t.pass(&t.w.arun_s, &t.comments, a),
                t.pass(&t.w.arun_s, &t.comments, b),
            )
            .await;
        assert_eq!(got, (moved(1), unprocessable("not_yours_anymore")));
        assert_eq!(t.holder(t.comments[0]).await, Some(a.as_uuid()));
        t.back_to_arun().await;
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_over_against_done_loses_no_status(pool: PgPool) {
    let t = t(pool, 1).await;
    let c = t.comments[0];
    let uri = format!("/api/projects/{}/comments/{c}/done", t.w.p1);
    let done = || {
        t.w.call(
            Method::PUT,
            &uri,
            &t.w.arun_s,
            Some(json!({ "done": true })),
        )
    };
    // Passed on first: no longer theirs to finish, and the new holder starts with it open.
    let (a, b) = t
        .in_order(t.pass(&t.w.arun_s, &t.comments, t.mia), done())
        .await;
    assert_eq!((a, b.0), (moved(1), StatusCode::NOT_FOUND));
    assert_eq!(t.holder(c).await, Some(t.mia.as_uuid()));
    assert_eq!(t.w.n("select count(*) from app.comment_done").await, 0);
    // Finished first: it stays finished, and theirs.
    t.back_to_arun().await;
    let (b, a) = t
        .in_order(done(), t.pass(&t.w.arun_s, &t.comments, t.mia))
        .await;
    assert_eq!(
        (b.0, a),
        (StatusCode::NO_CONTENT, unprocessable("comment_closed"))
    );
    assert_eq!(t.holder(c).await, Some(t.arun.as_uuid()));
    assert_eq!(t.w.n("select count(*) from app.comment_done").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_over_against_a_leads_assignment_leaves_the_leads(pool: PgPool) {
    let t = t(pool, 1).await;
    let c = t.comments[0];
    let uri = format!("/api/projects/{}/comments/{c}/assignee", t.w.p1);
    let assign = || {
        t.w.call(
            Method::PUT,
            &uri,
            &t.w.lena_s,
            Some(json!({ "user_id": t.w.lena })),
        )
    };
    let pass = || t.pass(&t.w.arun_s, &t.comments, t.mia);
    let (a, b) = t.in_order(pass(), assign()).await;
    assert_eq!((a, b.0), (moved(1), StatusCode::NO_CONTENT));
    assert_eq!(t.holder(c).await, Some(t.w.lena.as_uuid()));
    t.back_to_arun().await;
    let (b, a) = t.in_order(assign(), pass()).await;
    assert_eq!(
        (b.0, a),
        (StatusCode::NO_CONTENT, unprocessable("not_yours_anymore"))
    );
    assert_eq!(t.holder(c).await, Some(t.w.lena.as_uuid()));
}

/// The person it goes to is deactivated at the same moment. Either way nobody who cannot sign in
/// keeps it, and no access is left behind.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_over_against_a_deactivation(pool: PgPool) {
    let t = t(pool, 1).await;
    let c = t.comments[0];
    let admin: Uuid = sqlx::query_scalar(
        "select m.user_id from app.studio_memberships m join app.roles r on r.id = m.role_id \
         where r.name = 'Admin' limit 1",
    )
    .fetch_one(&t.w.h.db.admin)
    .await
    .unwrap();
    let zoe =
        t.w.h
            .studio
            .staff("Zoe", "zoe@xperie.nz", t.w.h.roles.artist)
            .await
            .unwrap();

    // The deactivation is first: the hand-over waits for it and is refused.
    let mut tx = t.w.h.db.app.begin().await.unwrap();
    db::tx::set_local_user(&mut tx, UserId(admin))
        .await
        .unwrap();
    assert!(db::users::deactivate(&mut tx, t.mia, t0()).await.unwrap());
    let (got, ()) = tokio::join!(t.pass(&t.w.arun_s, &t.comments, t.mia), async {
        t.until_waiting(1).await;
        tx.commit().await.unwrap();
    });
    assert_eq!(got, unprocessable("not_available"));
    assert_eq!(t.holder(c).await, Some(t.arun.as_uuid()));
    assert_eq!(t.member(t.mia).await, None);

    // The hand-over is first: the deactivation waits, and takes the comment and the access away.
    let mut tx = t.w.h.db.app.begin().await.unwrap();
    db::tx::set_local_user(&mut tx, t.arun).await.unwrap();
    let r = db::hand_over::hand_over(
        &mut tx,
        t.w.p1,
        &[CommentId(c)],
        zoe,
        None,
        t.arun,
        false,
        t0(),
    )
    .await
    .unwrap();
    assert_eq!(r, db::versions::Outcome::Done(1));
    let off = db::tx::with_user(&t.w.h.db.app, UserId(admin), async |conn| {
        db::users::deactivate(conn, zoe, t0()).await
    });
    let (off, ()) = tokio::join!(off, async {
        t.until_waiting(1).await;
        tx.commit().await.unwrap();
    });
    assert!(off.unwrap());
    assert_eq!(t.holder(c).await, None, "the Lead's to give");
    assert_eq!(t.member(zoe).await, Some(("removed".into(), true)));
    assert_eq!(
        t.w.n(
            "select count(*) from app.audit_events where action = 'comment.unassigned' \
               and data ->> 'reason' = 'deactivated'"
        )
        .await,
        1
    );
}

/// An Undo by somebody who is being deactivated waits for that, and brings them nothing back. They
/// reach every project without being on it, so no lock of a project makes the two wait.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_undo_against_a_deactivation(pool: PgPool) {
    let t = t(pool, 1).await;
    let h = &t.w.h;
    let uma = h
        .studio
        .staff("Uma", "uma@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let uma_s = h.session_for(uma).await;
    sqlx::query("update app.comment_assignments set assignee_id = $1")
        .bind(uma.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(t.pass(&uma_s, &t.comments, t.mia).await, moved(1));
    let admin: Uuid = sqlx::query_scalar(
        "select m.user_id from app.studio_memberships m join app.roles r on r.id = m.role_id \
         where r.name = 'Admin' limit 1",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    let mut tx = h.db.app.begin().await.unwrap();
    db::tx::set_local_user(&mut tx, UserId(admin))
        .await
        .unwrap();
    assert!(db::users::deactivate(&mut tx, uma, t0()).await.unwrap());
    let undo = async {
        let got = t.pass(&uma_s, &t.comments, uma).await;
        (got, std::time::Instant::now())
    };
    let (got, committed) = tokio::join!(undo, async {
        // Long enough for an Undo that does not wait to be through.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let at = std::time::Instant::now();
        tx.commit().await.unwrap();
        at
    });
    assert!(got.1 > committed, "it waited");
    assert_eq!(got.0, unprocessable("not_available"));
    assert_eq!(t.holder(t.comments[0]).await, Some(t.mia.as_uuid()));
}

/// The same call again answers 0, also once it would be refused; the same for an Undo.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_call_again_moves_nothing(pool: PgPool) {
    let t = t(pool, 2).await;
    let (c, arun) = (&t.comments, &t.w.arun_s);
    assert_eq!(t.pass(arun, c, t.mia).await, moved(2));
    assert_eq!(t.pass(arun, c, t.mia).await, moved(0));
    assert_eq!(t.pass(arun, c, t.arun).await, moved(2), "Undo");
    assert_eq!(t.pass(arun, c, t.arun).await, moved(0));
    assert_eq!(
        t.w.n("select count(*) from app.audit_events where action = 'comments.handed_over'")
            .await,
        2
    );
    assert_eq!(t.pass(arun, c, t.mia).await, moved(2));
    t.tick(600);
    t.close(c[0]).await;
    assert_eq!(t.pass(arun, c, t.mia).await, moved(0));
    assert_eq!(
        t.pass(arun, c, t.w.lena).await,
        unprocessable("not_yours_anymore")
    );
}

/// Owner, 3 Dec: who gets the work sees from whom and why; so does who gives out work. Nobody else,
/// and only while that hand-over is what stands.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_new_holder_reads_why(pool: PgPool) {
    let t = t(pool, 1).await;
    let c = t.comments[0];
    let zoe =
        t.w.h
            .studio
            .staff("Zoe", "zoe@xperie.nz", t.w.h.roles.artist)
            .await
            .unwrap();
    t.w.h.studio.assign(t.w.p1, zoe).await.unwrap();
    let zoe_s = t.w.h.session_for(zoe).await;
    let one = format!("/api/projects/{}/comments/{c}", t.w.p1);
    let list = t.w.v("comments");
    // In the room, on the assignee; the same in the list and alone. The key is always there.
    let room = async |s: &str| {
        let (status, a) = t.w.call(Method::GET, &one, s, None).await;
        assert_eq!(status, StatusCode::OK, "{a}");
        let (_, l) = t.w.call(Method::GET, &list, s, None).await;
        assert_eq!(l["comments"][0]["assignee"], a["assignee"]);
        assert!(
            a["assignee"]
                .as_object()
                .unwrap()
                .contains_key("handed_over")
        );
        assert!(!a.as_object().unwrap().contains_key("handed_over"));
        a["assignee"]["handed_over"].clone()
    };
    let work = async |s: &str| {
        let (_, v) = t.w.call(Method::GET, "/api/me/work", s, None).await;
        v["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["fixes"].as_array().unwrap().clone())
            .find(|f| f["comment_id"] == json!(c))
            .map(|f| {
                assert!(f.as_object().unwrap().contains_key("handed_over"));
                f["handed_over"].clone()
            })
    };
    // It came by itself.
    assert_eq!(work(&t.w.arun_s).await, Some(Value::Null));
    assert_eq!(room(&t.w.lena_s).await, Value::Null);

    let reason = "Out on Friday";
    let body = json!({ "comment_ids": [c], "to": t.mia, "reason": reason });
    assert_eq!(t.post(&t.w.arun_s, body).await, moved(1));
    let told = json!({ "from_name": "Arun", "reason": reason });
    assert_eq!(work(&t.mia_s).await, Some(told.clone()));
    assert_eq!(room(&t.mia_s).await, told);
    assert_eq!(room(&t.w.lena_s).await, told);
    for s in [&t.w.arun_s, &zoe_s] {
        assert_eq!(room(s).await, Value::Null);
    }
    for s in [&t.w.riya_s, &t.w.kiran_s] {
        for uri in [&one, &list, &t.w.v("round"), &t.w.rounds()] {
            let (status, v) = t.w.call(Method::GET, uri, s, None).await;
            assert_eq!(status, StatusCode::OK);
            let text = v.to_string();
            assert!(
                !text.contains("handed_over") && !text.contains(reason),
                "{text}"
            );
        }
    }
    // Without a reason: from whom.
    assert_eq!(t.pass(&t.mia_s, &[c], zoe).await, moved(1));
    assert_eq!(room(&zoe_s).await, json!({ "from_name": "Mia" }));
    // Undone: as before it.
    assert_eq!(t.pass(&t.mia_s, &[c], t.mia).await, moved(1));
    assert_eq!(room(&t.mia_s).await, Value::Null);

    // A Lead assigns it by hand: gone, also when the release before this one does it.
    let body = json!({ "comment_ids": [c], "to": zoe, "reason": reason });
    assert_eq!(t.post(&t.w.lena_s, body.clone()).await, moved(1));
    assert_eq!(room(&zoe_s).await["reason"], reason);
    let assign = format!("{one}/assignee");
    let to = json!({ "user_id": t.arun });
    let (status, _) = t.w.call(Method::PUT, &assign, &t.w.lena_s, Some(to)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(room(&t.w.arun_s).await, Value::Null);
    assert_eq!(
        t.w.n("select count(*) from app.comment_assignments where reason is not null")
            .await,
        0
    );
    assert_eq!(t.post(&t.w.lena_s, body).await, moved(1));
    sqlx::query(
        "update app.comment_assignments set assignee_id = $1, \
         assigned_at = assigned_at + interval '1 second'",
    )
    .bind(t.arun.as_uuid())
    .execute(&t.w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(room(&t.w.arun_s).await, Value::Null);
    assert_eq!(work(&t.w.arun_s).await, Some(Value::Null));
}

/// Ruling M4: a comment that waits for the client's check is still a guest's; opened again, it
/// keeps its holder.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_comment_the_client_has_not_checked_keeps_the_guest(pool: PgPool) {
    let t = t(pool, 1).await;
    assert_eq!(t.pass(&t.w.arun_s, &t.comments, t.mia).await, moved(1));
    let set = async |sql: &str| {
        sqlx::raw_sql(sql).execute(&t.w.h.db.admin).await.unwrap();
    };
    set(&format!(
        "update app.comments set status = 'addressed', addressed_in_version_id = '{}'",
        t.w.v2().await
    ))
    .await;
    assert_eq!(t.run_release(86_400).await, 0);
    set("update app.comments set status = 'reopened'").await;
    assert_eq!(t.run_release(86_400).await, 0);
    assert!(t.sees_project(&t.mia_s).await);
    assert_eq!(t.holder(t.comments[0]).await, Some(t.mia.as_uuid()));
    set("update app.comments set status = 'verified'").await;
    assert_eq!(t.run_release(86_400).await, 1);
}

/// A freelancer whose access ends within the five days is listed, never suggested, and never free after
/// they are gone.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_leaving_freelancer_is_not_suggested(pool: PgPool) {
    let t = t(pool, 1).await;
    let s = &t.w.h.studio;
    let ms = s
        .milestone(
            t.w.p1,
            3,
            "Work",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 4),
        )
        .await
        .unwrap();
    for (n, (name, ends)) in [
        ("Fay", d(12, 4)),
        ("Gus", d(12, 4)),
        ("Hal", d(12, 5)),
        ("Ivy", d(12, 7)),
    ]
    .into_iter()
    .enumerate()
    {
        let mail = format!("{}@mail.com", name.to_lowercase());
        let f = s
            .freelancer(name, &mail, t.w.h.roles.freelancer, ends)
            .await
            .unwrap();
        s.assign(t.w.p1, f).await.unwrap();
        if name == "Gus" {
            s.task(ms, n as i32, "Busy", d(12, 1), d(12, 4), Some(f))
                .await
                .unwrap();
        }
    }
    let people = t.people(&t.w.arun_s).await;
    let row = |name: &str| {
        let p = people.iter().find(|p| p["name"] == name).unwrap();
        json!([p["free_from"], p["suggested"]])
    };
    assert_eq!(row("Fay"), json!(["2026-12-01", false]));
    assert_eq!(row("Gus"), json!([null, false]));
    // The last of the five days is within them too.
    assert_eq!(row("Hal"), json!(["2026-12-01", false]));
    assert_eq!(row("Ivy"), json!(["2026-12-01", true]));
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
    // The milestone goes while the comment is open: no question, and they stay, as a guest again
    // with a freelancer's rights (audit 23 Dec, round 3, 3.2).
    assign(vec![t.mia]).await;
    assert_eq!(t.member(t.mia).await, Some(("active".into(), false)));
    assign(vec![]).await;
    assert_eq!(t.member(t.mia).await, Some(("active".into(), true)));
    assert!(t.sees_project(&t.mia_s).await);
    assert_eq!(t.holder(t.comments[0]).await, Some(t.mia.as_uuid()));
    // The comment is closed while they have the milestone: they stay.
    assign(vec![t.mia]).await;
    t.close(t.comments[0]).await;
    assert_eq!(t.run_release(3600).await, 0);
    assert!(t.sees_project(&t.mia_s).await);
}

/// Audit 23 Dec, round 3, 3.2: a QC checker given a task, then taken off it, is a guest again:
/// nobody is asked, the check stays open and they can still open the draft, with a freelancer's
/// rights. When the check is answered, the access ends as usual.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_checker_given_a_task_and_taken_off_it_is_a_guest_again(pool: PgPool) {
    let t = t(pool, 0).await;
    let mut files = Vec::new();
    for name in ["a2.png", "b2.png"] {
        files.push(
            t.w.h
                .studio
                .file(NewFile {
                    media_kind: "image",
                    source_format: "png",
                    content_type: "image/png",
                    ..NewFile::ready(t.w.p1, "review", name, t.arun)
                })
                .await
                .unwrap(),
        );
    }
    let v =
        t.w.h
            .studio
            .version(NewVersion {
                items: &[(t.w.slots[0], files[0]), (t.w.slots[1], files[1])],
                ..NewVersion::internal(t.w.ms, 2, t.arun)
            })
            .await
            .unwrap();
    let (status, body) =
        t.w.call(
            Method::POST,
            &t.w.vv(v, "qc"),
            &t.w.arun_s,
            Some(json!({ "checker": t.mia })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let q: Uuid = body["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(t.member(t.mia).await, Some(("active".into(), true)));

    let task =
        t.w.h
            .studio
            .task(t.w.ms, 0, "Lighting", d(12, 2), d(12, 3), None)
            .await
            .unwrap();
    let uri = format!(
        "/api/projects/{}/milestones/{}/tasks/{task}",
        t.w.p1, t.w.ms
    );
    let (status, body) =
        t.w.call(
            Method::PATCH,
            &uri,
            &t.w.lena_s,
            Some(json!({ "assignee_user_id": t.mia })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(t.member(t.mia).await, Some(("active".into(), false)));
    // "Lighting" goes back to nobody: no question, since she keeps the project for the check.
    let (status, body) =
        t.w.call(
            Method::PATCH,
            &uri,
            &t.w.lena_s,
            Some(json!({ "assignee_user_id": null })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(t.member(t.mia).await, Some(("active".into(), true)));
    let state: String = sqlx::query_scalar("select state from app.qc_requests where id = $1")
        .bind(q)
        .fetch_one(&t.w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(state, "asked");
    let draft = format!("/api/projects/{}/versions/{v}", t.w.p1);
    assert_eq!(
        t.w.call(Method::GET, &draft, &t.mia_s, None).await.0,
        StatusCode::OK
    );
    let (_, me) = t.w.call(Method::GET, "/api/me", &t.mia_s, None).await;
    let caps = me["project_caps"][t.w.p1.to_string()].clone();
    assert!(caps.is_array(), "{me}");
    assert!(
        !caps.as_array().unwrap().iter().any(|k| k == "task.assign"),
        "a freelancer's rights: {caps}"
    );
    // She passes it: her part is done and the access ends with it.
    let (status, body) =
        t.w.call(
            Method::POST,
            &t.w.vv(v, &format!("qc/{q}/answer")),
            &t.mia_s,
            Some(json!({ "passed": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(t.member(t.mia).await, Some(("removed".into(), true)));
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
        let r: Option<bool> = db::tx::with_user(&t.w.h.db.app, t.w.lena, async |c| {
            sqlx::query_scalar("select app.ensure_guest($1, $2, $3)")
                .bind(t.w.p1.as_uuid())
                .bind(f.as_uuid())
                .bind(t0())
                .fetch_one(c)
                .await
        })
        .await
        .unwrap();
        assert_eq!(r, None, "nor by the function itself");
        assert_eq!(t.member(f).await, Some(("removed".into(), false)));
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
