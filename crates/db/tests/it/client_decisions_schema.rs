//! Plan 3B migration 0021: on-behalf records, the client-safe project history, the decision
//! backstop (`app.guard_client_decision`), append-only guards, withdrawable releases ("ever
//! released" rules), the new role defaults and the backfills. Checked in SQL as `xp_app`
//! (through `with_user`) and as the owner, plus the `db::on_behalf` / `db::history` primitive.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, NewFile, NewVersion, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::on_behalf::{Agreement, Channel, SubjectKind};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::json;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

fn t(month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, month, day, hour, minute, 0)
        .unwrap()
}

fn sqlstate(err: &sqlx::Error) -> Option<String> {
    err.as_database_error()
        .and_then(|e| e.code())
        .map(|c| c.into_owned())
}

fn message(err: &sqlx::Error) -> String {
    err.as_database_error()
        .map(|e| e.message().to_string())
        .unwrap_or_else(|| err.to_string())
}

#[track_caller]
fn assert_raises(res: Result<u64, sqlx::Error>, expected: &str, what: &str) {
    match res {
        Ok(n) => panic!("{what}: expected {expected}, got Ok({n})"),
        Err(e) => assert_eq!(message(&e), expected, "{what}: {e}"),
    }
}

#[track_caller]
fn assert_refused(res: Result<u64, sqlx::Error>, what: &str) {
    match res {
        Ok(n) => panic!("{what}: expected a refusal, got Ok({n})"),
        Err(e) => assert!(e.as_database_error().is_some(), "{what}: {e}"),
    }
}

#[track_caller]
fn assert_policy_refused(res: Result<u64, sqlx::Error>, what: &str) {
    match res {
        Ok(n) => panic!("{what}: expected a policy refusal, got Ok({n})"),
        Err(e) => assert_eq!(sqlstate(&e).as_deref(), Some("42501"), "{what}: {e}"),
    }
}

/// Run one statement as `user` (optionally inside the agreed-change window); rows affected.
async fn run(
    w: &World,
    user: UserId,
    window: bool,
    sql: &str,
    binds: &[Uuid],
) -> Result<u64, sqlx::Error> {
    with_user(&w.db.app, user, async |c| {
        if window {
            sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
                .execute(&mut *c)
                .await?;
        }
        let mut q = sqlx::query(sql);
        for b in binds {
            q = q.bind(*b);
        }
        q.execute(c).await.map(|r| r.rows_affected())
    })
    .await
}

/// Run one statement as the owner in its own transaction (rolled back when `commit` is false).
async fn owner(db: &TestDb, commit: bool, sql: &str, binds: &[Uuid]) -> Result<u64, sqlx::Error> {
    let mut tx = db.admin.begin().await?;
    let mut q = sqlx::query(sql);
    for b in binds {
        q = q.bind(*b);
    }
    let n = q.execute(&mut *tx).await?.rows_affected();
    if commit {
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    Ok(n)
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    admin: UserId,
    artist: UserId,
    riya: UserId,
    omar: UserId,
    p1: ProjectId,
    p2: ProjectId,
    m1: MilestoneId,
    delivery: MilestoneId,
    snapshot: Uuid,
    request: Uuid,
    released: Uuid,
}

/// A Lead, an Admin, an artist on P1, a client lead on P1, a client on P2; P1 with a sent plan,
/// a pending date-change request on an agreed milestone, and a released final.
async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles: BuiltinRoles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", roles.lead)
        .await
        .unwrap();
    let admin = s
        .staff("Asha Admin", "asha@xperie.nz", roles.admin)
        .await
        .unwrap();
    let artist = s
        .staff("Arjun Artist", "arjun@xperie.nz", roles.artist)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let falcon = s.client_company("Falcon").await.unwrap();
    let riya = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let omar = s.client(falcon, "Omar", "omar@falcon.com").await.unwrap();
    let p1 = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    let p2 = s.project(falcon, "FAL-1", "Beta").await.unwrap();
    s.assign(p1, artist).await.unwrap();
    s.member(p1, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.member(p2, omar, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let m1 = s
        .milestone(
            p1,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    s.agree(m1, d(12, 5)).await.unwrap();
    let delivery = s
        .milestone(
            p1,
            2,
            "Delivery",
            MilestoneKind::Delivery,
            d(12, 6),
            d(12, 15),
        )
        .await
        .unwrap();
    let snapshot: Uuid = sqlx::query_scalar(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '{}'::jsonb, $3, now()) returning id",
    )
    .bind(s.id.as_uuid())
    .bind(p1.as_uuid())
    .bind(lead.as_uuid())
    .fetch_one(&db.admin)
    .await
    .unwrap();
    let request: Uuid = sqlx::query_scalar(
        "insert into app.date_change_requests \
         (studio_id, project_id, milestone_id, from_date, to_date, reason, requested_by, requested_at) \
         values ($1, $2, $3, '2026-12-05', '2026-12-08', 'Assets arrived late', $4, now()) returning id",
    )
    .bind(s.id.as_uuid())
    .bind(p1.as_uuid())
    .bind(m1.as_uuid())
    .bind(lead.as_uuid())
    .fetch_one(&db.admin)
    .await
    .unwrap();
    let released = s.released_final(delivery, 1, 1, lead).await.unwrap();
    World {
        db,
        s,
        lead,
        admin,
        artist,
        riya,
        omar,
        p1,
        p2,
        m1,
        delivery,
        snapshot,
        request,
        released,
    }
}

const CONFIRM: &str = "update app.plan_snapshots set status = 'confirmed', confirmed_by = $2, \
                       confirmed_at = now() where id = $1";
const CONFIRM_RECORDED: &str = "update app.plan_snapshots set status = 'confirmed', \
                                confirmed_by = $2, confirmed_at = now(), on_behalf_id = $3 where id = $1";
const APPROVE: &str = "update app.date_change_requests set status = 'approved', decided_by = $2, \
                       decided_at = now() where id = $1";
const APPROVE_RECORDED: &str = "update app.date_change_requests set status = 'approved', \
                                decided_by = $2, decided_at = now(), on_behalf_id = $3 where id = $1";

fn agreement() -> Agreement {
    Agreement {
        via: Channel::Call,
        agreed_on: d(11, 30),
        note: "Agreed on the Monday call".to_string(),
    }
}

// ---------------------------------------------------------------- the backstop

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_cannot_decide_without_a_record_in_sql(pool: PgPool) {
    let w = world(pool).await;
    assert_raises(
        run(&w, w.lead, false, CONFIRM, &[w.snapshot, w.lead.as_uuid()]).await,
        "client_decision_unrecorded",
        "studio confirmation without a record",
    );
    assert_raises(
        run(&w, w.lead, false, APPROVE, &[w.request, w.lead.as_uuid()]).await,
        "client_decision_unrecorded",
        "studio approval without a record",
    );
    // A decided request inserted directly by the studio needs a record too.
    assert_raises(
        run(
            &w,
            w.lead,
            false,
            "insert into app.date_change_requests (studio_id, project_id, milestone_id, from_date, \
             to_date, reason, status, requested_by, requested_at, decided_by, decided_at) \
             select studio_id, project_id, id, '2026-12-15', '2026-12-18', 'x', 'approved', $2, now(), $2, now() \
             from app.milestones where id = $1",
            &[w.delivery.as_uuid(), w.lead.as_uuid()],
        )
        .await,
        "client_decision_unrecorded",
        "studio inserts an approved request",
    );

    // With a matching record inserted first (through the primitive), both succeed.
    let (snapshot, request, lead, p1) = (w.snapshot, w.request, w.lead, w.p1);
    with_user(&w.db.app, w.lead, async |c| {
        let now = Utc::now();
        let rec = db::on_behalf::insert(
            &mut *c,
            p1,
            SubjectKind::PlanConfirmation,
            snapshot,
            &agreement(),
            lead,
            now,
        )
        .await?;
        let n = sqlx::query(CONFIRM_RECORDED)
            .bind(snapshot)
            .bind(lead.as_uuid())
            .bind(rec.as_uuid())
            .execute(&mut *c)
            .await?
            .rows_affected();
        assert_eq!(n, 1);
        let rec = db::on_behalf::insert(
            &mut *c,
            p1,
            SubjectKind::DateChangeDecision,
            request,
            &agreement(),
            lead,
            now,
        )
        .await?;
        let n = sqlx::query(APPROVE_RECORDED)
            .bind(request)
            .bind(lead.as_uuid())
            .bind(rec.as_uuid())
            .execute(&mut *c)
            .await?
            .rows_affected();
        assert_eq!(n, 1);
        Ok::<_, sqlx::Error>(())
    })
    .await
    .unwrap();
    let linked: (Option<Uuid>, Option<Uuid>) = sqlx::query_as(
        "select (select on_behalf_id from app.plan_snapshots where id = $1), \
                (select on_behalf_id from app.date_change_requests where id = $2)",
    )
    .bind(w.snapshot)
    .bind(w.request)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert!(linked.0.is_some() && linked.1.is_some());

    // A linked record is fixed afterwards.
    assert_raises(
        run(
            &w,
            w.lead,
            false,
            "update app.plan_snapshots set on_behalf_id = null where id = $1",
            &[w.snapshot],
        )
        .await,
        "on_behalf_fixed",
        "unlinking a record",
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_must_match_the_subject(pool: PgPool) {
    let w = world(pool).await;
    let other_snapshot = Uuid::now_v7();
    // A record of another subject, of another kind, of another project.
    let other_subject =
        w.s.on_behalf(
            w.p1,
            "plan_confirmation",
            other_snapshot,
            "call",
            d(11, 30),
            "x",
            w.lead,
        )
        .await
        .unwrap();
    let other_kind =
        w.s.on_behalf(
            w.p1,
            "date_change_decision",
            w.snapshot,
            "call",
            d(11, 30),
            "x",
            w.lead,
        )
        .await
        .unwrap();
    let other_project =
        w.s.on_behalf(
            w.p2,
            "plan_confirmation",
            w.snapshot,
            "call",
            d(11, 30),
            "x",
            w.lead,
        )
        .await
        .unwrap();
    for (rec, what) in [
        (other_subject, "another subject"),
        (other_kind, "another kind"),
        (other_project, "another project"),
    ] {
        assert_refused(
            run(
                &w,
                w.lead,
                false,
                CONFIRM_RECORDED,
                &[w.snapshot, w.lead.as_uuid(), rec],
            )
            .await,
            what,
        );
    }
    assert_raises(
        run(
            &w,
            w.lead,
            false,
            CONFIRM_RECORDED,
            &[w.snapshot, w.lead.as_uuid(), other_subject],
        )
        .await,
        "client_decision_unrecorded",
        "record of another subject",
    );
    // A plan-confirmation record does not decide a date change.
    let plan_rec =
        w.s.on_behalf(
            w.p1,
            "plan_confirmation",
            w.request,
            "call",
            d(11, 30),
            "x",
            w.lead,
        )
        .await
        .unwrap();
    assert_raises(
        run(
            &w,
            w.lead,
            false,
            APPROVE_RECORDED,
            &[w.request, w.lead.as_uuid(), plan_rec],
        )
        .await,
        "client_decision_unrecorded",
        "record of another kind on a request",
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_attach_a_record(pool: PgPool) {
    let w = world(pool).await;
    let rec =
        w.s.on_behalf(
            w.p1,
            "plan_confirmation",
            w.snapshot,
            "call",
            d(11, 30),
            "x",
            w.lead,
        )
        .await
        .unwrap();
    assert_raises(
        run(
            &w,
            w.riya,
            true,
            CONFIRM_RECORDED,
            &[w.snapshot, w.riya.as_uuid(), rec],
        )
        .await,
        "client_decision_forged",
        "client attaches a record",
    );
    assert_raises(
        run(&w, w.riya, true, CONFIRM, &[w.snapshot, w.lead.as_uuid()]).await,
        "client_decision_forged",
        "client names the Lead as the confirmer",
    );
    assert_raises(
        run(&w, w.riya, true, APPROVE, &[w.request, w.lead.as_uuid()]).await,
        "client_decision_forged",
        "client names the Lead as the decider",
    );
    assert_eq!(
        run(&w, w.riya, true, CONFIRM, &[w.snapshot, w.riya.as_uuid()])
            .await
            .unwrap(),
        1,
        "the client's own plain confirmation"
    );
    assert_eq!(
        run(&w, w.riya, true, APPROVE, &[w.request, w.riya.as_uuid()])
            .await
            .unwrap(),
        1,
        "the client's own plain approval"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_insert_records(pool: PgPool) {
    let w = world(pool).await;
    let insert = "insert into app.on_behalf_records (studio_id, project_id, subject_kind, subject_id, \
                  via, agreed_on, note, recorded_by, recorded_at) \
                  select studio_id, id, 'plan_confirmation', $2, 'call', '2026-11-30', 'x', $3, now() \
                  from app.projects where id = $1";
    for window in [false, true] {
        assert_policy_refused(
            run(
                &w,
                w.riya,
                window,
                insert,
                &[w.p1.as_uuid(), w.snapshot, w.riya.as_uuid()],
            )
            .await,
            "client inserts a record",
        );
    }
    // A studio user records only as themself, and the artist of P1 can (the capability is
    // the application's check); nobody records on a project they cannot see.
    assert_policy_refused(
        run(
            &w,
            w.lead,
            false,
            insert,
            &[w.p1.as_uuid(), w.snapshot, w.admin.as_uuid()],
        )
        .await,
        "studio records as someone else",
    );
    assert_eq!(
        run(
            &w,
            w.lead,
            false,
            insert,
            &[w.p1.as_uuid(), w.snapshot, w.lead.as_uuid()]
        )
        .await
        .unwrap(),
        1
    );
    assert_eq!(
        run(
            &w,
            w.artist,
            false,
            insert,
            &[w.p2.as_uuid(), Uuid::now_v7(), w.artist.as_uuid()]
        )
        .await
        .unwrap(),
        0,
        "the artist cannot see P2"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn records_and_history_are_immutable(pool: PgPool) {
    let w = world(pool).await;
    let rec =
        w.s.on_behalf(
            w.p1,
            "plan_confirmation",
            w.snapshot,
            "call",
            d(11, 30),
            "x",
            w.lead,
        )
        .await
        .unwrap();
    let hist =
        w.s.history_row(
            w.p1,
            "plan_confirmed",
            "studio",
            Some(w.lead),
            Some(rec),
            w.snapshot,
            d(11, 30),
            json!({ "version": 1 }),
        )
        .await
        .unwrap();
    for (table, id) in [("on_behalf_records", rec), ("project_history", hist)] {
        let column = if table == "on_behalf_records" {
            "note = 'changed'"
        } else {
            "facts = '{}'::jsonb"
        };
        for user in [w.lead, w.admin, w.riya] {
            let update = format!("update app.{table} set {column} where id = $1");
            let delete = format!("delete from app.{table} where id = $1");
            for sql in [&update, &delete] {
                match run(&w, user, true, sql, &[id]).await {
                    Ok(n) => assert_eq!(n, 0, "{sql}: changed a row"),
                    Err(e) => assert!(
                        sqlstate(&e).as_deref() == Some("42501") || message(&e) == "append_only",
                        "{sql}: {e}"
                    ),
                }
            }
        }
        let still: i64 =
            sqlx::query_scalar(&format!("select count(*) from app.{table} where id = $1"))
                .bind(id)
                .fetch_one(&w.db.admin)
                .await
                .unwrap();
        assert_eq!(still, 1, "{table}: row survived");
        // The trigger is in place for every non-owner, and the owner may still maintain rows.
        let triggers: i64 = sqlx::query_scalar(
            "select count(*) from pg_trigger where tgrelid = ('app.' || $1)::regclass \
             and tgfoid = 'app.guard_append_only'::regproc and not tgisinternal",
        )
        .bind(table)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
        assert_eq!(triggers, 1, "{table}: append-only trigger");
        assert_eq!(
            owner(
                &w.db,
                false,
                &format!("update app.{table} set {column} where id = $1"),
                &[id]
            )
            .await
            .unwrap(),
            1
        );
        let mut tx = w.db.admin.begin().await.unwrap();
        if table == "on_behalf_records" {
            sqlx::query("delete from app.project_history where on_behalf_id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await
                .unwrap();
        }
        let n = sqlx::query(&format!("delete from app.{table} where id = $1"))
            .bind(id)
            .execute(&mut *tx)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(n, 1, "{table}: the owner deletes");
        tx.rollback().await.unwrap();
    }
    // The trigger itself refuses a non-owner (here xp_app with the owner's row view).
    let mut tx = w.db.admin.begin().await.unwrap();
    sqlx::query("grant update on app.project_history to xp_app")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "create policy test_update on app.project_history for update to xp_app using (true)",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("select set_config('app.user_id', $1, true)")
        .bind(w.lead.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("set local role xp_app")
        .execute(&mut *tx)
        .await
        .unwrap();
    let err = sqlx::query("update app.project_history set facts = '{}'::jsonb where id = $1")
        .bind(hist)
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(message(&err), "append_only");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn history_insert_rules(pool: PgPool) {
    let w = world(pool).await;
    let insert = "insert into app.project_history (studio_id, project_id, kind, at, happened_on, \
                  actor_side, actor_id, on_behalf_id, subject_id) \
                  select studio_id, id, 'plan_confirmed', now(), '2026-11-30', $2, $3, $4, $5 \
                  from app.projects where id = $1";
    // `$2` is text and `$4` nullable, so this test binds them itself.
    async fn ins(
        w: &World,
        user: UserId,
        window: bool,
        sql: &str,
        side: &str,
        actor: UserId,
        rec: Option<Uuid>,
    ) -> Result<u64, sqlx::Error> {
        let (p1, snapshot) = (w.p1, w.snapshot);
        with_user(&w.db.app, user, async |c| {
            if window {
                sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
                    .execute(&mut *c)
                    .await?;
            }
            sqlx::query(sql)
                .bind(p1.as_uuid())
                .bind(side)
                .bind(actor.as_uuid())
                .bind(rec)
                .bind(snapshot)
                .execute(c)
                .await
                .map(|r| r.rows_affected())
        })
        .await
    }
    assert_policy_refused(
        ins(&w, w.lead, false, insert, "client", w.riya, None).await,
        "studio writes a client event",
    );
    assert_policy_refused(
        ins(&w, w.riya, false, insert, "client", w.riya, None).await,
        "client outside the change window",
    );
    assert_policy_refused(
        ins(&w, w.riya, true, insert, "client", w.lead, None).await,
        "client names someone else",
    );
    assert_policy_refused(
        ins(&w, w.riya, true, insert, "studio", w.lead, None).await,
        "client writes a studio event",
    );
    let rec =
        w.s.on_behalf(
            w.p1,
            "plan_confirmation",
            w.snapshot,
            "call",
            d(11, 30),
            "x",
            w.lead,
        )
        .await
        .unwrap();
    assert_refused(
        ins(&w, w.riya, true, insert, "client", w.riya, Some(rec)).await,
        "client event with a record",
    );
    assert_eq!(
        ins(&w, w.riya, true, insert, "client", w.riya, None)
            .await
            .unwrap(),
        1,
        "client's own event inside the window"
    );
    assert_eq!(
        ins(&w, w.lead, false, insert, "studio", w.lead, Some(rec))
            .await
            .unwrap(),
        1,
        "studio event"
    );
    // A client of another project does not even see P1 to write into it.
    assert_eq!(
        ins(&w, w.omar, true, insert, "client", w.omar, None)
            .await
            .unwrap(),
        0,
        "client of another project"
    );
    let direct = with_user(&w.db.app, w.omar, async |c| {
        sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
            .execute(&mut *c)
            .await?;
        sqlx::query(
            "insert into app.project_history (studio_id, project_id, kind, at, happened_on, \
             actor_side, actor_id, subject_id) \
             values ($1, $2, 'plan_confirmed', now(), '2026-11-30', 'client', $3, $4)",
        )
        .bind(w.s.id.as_uuid())
        .bind(w.p1.as_uuid())
        .bind(w.omar.as_uuid())
        .bind(w.snapshot)
        .execute(c)
        .await
        .map(|r| r.rows_affected())
    })
    .await;
    assert_policy_refused(direct, "client of another project, by id");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_reads_history_and_records_of_own_projects_only(pool: PgPool) {
    let w = world(pool).await;
    let p2_subject = Uuid::now_v7();
    let rec1 =
        w.s.on_behalf(
            w.p1,
            "plan_confirmation",
            w.snapshot,
            "call",
            d(11, 30),
            "p1",
            w.lead,
        )
        .await
        .unwrap();
    let rec2 =
        w.s.on_behalf(
            w.p2,
            "plan_confirmation",
            p2_subject,
            "email",
            d(11, 30),
            "p2",
            w.lead,
        )
        .await
        .unwrap();
    let h1 =
        w.s.history_row(
            w.p1,
            "plan_confirmed",
            "studio",
            Some(w.lead),
            Some(rec1),
            w.snapshot,
            d(11, 30),
            json!({}),
        )
        .await
        .unwrap();
    let h2 =
        w.s.history_row(
            w.p2,
            "plan_confirmed",
            "studio",
            Some(w.lead),
            Some(rec2),
            p2_subject,
            d(11, 30),
            json!({}),
        )
        .await
        .unwrap();
    let seen = async |user: UserId| -> (Vec<Uuid>, Vec<Uuid>) {
        with_user(&w.db.app, user, async |c| {
            let recs: Vec<Uuid> =
                sqlx::query_scalar("select id from app.on_behalf_records order by id")
                    .fetch_all(&mut *c)
                    .await?;
            let hist: Vec<Uuid> =
                sqlx::query_scalar("select id from app.project_history order by id")
                    .fetch_all(&mut *c)
                    .await?;
            Ok::<_, sqlx::Error>((recs, hist))
        })
        .await
        .unwrap()
    };
    assert_eq!(seen(w.riya).await, (vec![rec1], vec![h1]));
    assert_eq!(seen(w.omar).await, (vec![rec2], vec![h2]));
    assert_eq!(seen(w.artist).await, (vec![rec1], vec![h1]));
    let mut both = (vec![rec1, rec2], vec![h1, h2]);
    both.0.sort();
    both.1.sort();
    assert_eq!(seen(w.lead).await, both);
}

// ---------------------------------------------------------------- withdrawable releases

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdrawal_columns_rules(pool: PgPool) {
    let w = world(pool).await;
    let v = w.released;
    let lead = w.lead.as_uuid();
    let ever: bool = sqlx::query_scalar("select ever_released from app.versions where id = $1")
        .bind(v)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert!(
        ever,
        "a release written the Plan 3 way marks the version ever released"
    );

    let withdraw = "update app.versions set released_at = null, released_by = null, \
                    withdrawn_at = now(), withdrawn_by = $2, withdraw_reason = 'Wrong grade' where id = $1";
    let rerelease = "update app.versions set released_at = now(), released_by = $2, \
                     withdrawn_at = null, withdrawn_by = null, withdraw_reason = null where id = $1";
    // Withdrawn while still released.
    assert_refused(
        owner(
            &w.db,
            false,
            "update app.versions set withdrawn_at = now(), withdrawn_by = $2, \
             withdraw_reason = 'x' where id = $1",
            &[v, lead],
        )
        .await,
        "withdrawn while released",
    );
    // Withdrawn without a reason; with a blank reason.
    assert_refused(
        owner(
            &w.db,
            false,
            "update app.versions set released_at = null, released_by = null, \
             withdrawn_at = now(), withdrawn_by = $2 where id = $1",
            &[v, lead],
        )
        .await,
        "withdrawn without a reason",
    );
    assert_refused(
        owner(
            &w.db,
            false,
            "update app.versions set released_at = null, released_by = null, \
             withdrawn_at = now(), withdrawn_by = $2, withdraw_reason = '  ' where id = $1",
            &[v, lead],
        )
        .await,
        "withdrawn with a blank reason",
    );
    // Unreleased without a withdrawal.
    assert_raises(
        owner(
            &w.db,
            false,
            "update app.versions set released_at = null, released_by = null where id = $1",
            &[v],
        )
        .await,
        "version_released",
        "unreleased without a withdrawal",
    );
    // A proper withdrawal (committed).
    assert_eq!(owner(&w.db, true, withdraw, &[v, lead]).await.unwrap(), 1);
    // ever_released true -> false.
    assert_raises(
        owner(
            &w.db,
            false,
            "update app.versions set ever_released = false where id = $1",
            &[v],
        )
        .await,
        "version_ever_released",
        "ever_released back to false",
    );
    // The withdrawal itself is fixed except by a re-release.
    assert_raises(
        owner(
            &w.db,
            false,
            "update app.versions set withdraw_reason = 'Other' where id = $1",
            &[v],
        )
        .await,
        "version_released",
        "editing the withdrawal",
    );
    // Released again without clearing the withdrawal.
    assert_refused(
        owner(
            &w.db,
            false,
            "update app.versions set released_at = now(), released_by = $2 where id = $1",
            &[v, lead],
        )
        .await,
        "re-released without clearing withdrawn_*",
    );
    // A proper re-release keeps the client number and ever_released.
    assert_eq!(owner(&w.db, true, rerelease, &[v, lead]).await.unwrap(), 1);
    let row: (Option<i32>, bool, bool) = sqlx::query_as(
        "select client_number, ever_released, withdrawn_at is null from app.versions where id = $1",
    )
    .bind(v)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(row, (Some(1), true, true));

    // A review version is never ever_released.
    let review =
        w.s.version(NewVersion::internal(w.m1, 1, w.lead))
            .await
            .unwrap();
    assert_refused(
        owner(
            &w.db,
            false,
            "update app.versions set ever_released = true where id = $1",
            &[review],
        )
        .await,
        "review version ever released",
    );
    // Nor is an unreleased final marked by hand.
    let draft_final =
        w.s.version(NewVersion {
            kind: "final",
            ..NewVersion::internal(w.delivery, 2, w.lead)
        })
        .await
        .unwrap();
    assert_raises(
        owner(
            &w.db,
            false,
            "update app.versions set ever_released = true where id = $1",
            &[draft_final],
        )
        .await,
        "version_ever_released",
        "ever_released without a release",
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdrawn_final_items_stay_frozen(pool: PgPool) {
    let w = world(pool).await;
    let slot =
        w.s.slot(w.delivery, 1, "Master 16:9", w.lead)
            .await
            .unwrap();
    let slot2 =
        w.s.slot(w.delivery, 2, "Master 9:16", w.lead)
            .await
            .unwrap();
    let file =
        w.s.file(NewFile::ready(w.p1, "final", "master.mov", w.lead))
            .await
            .unwrap();
    let file2 =
        w.s.file(NewFile::ready(w.p1, "final", "master_vertical.mov", w.lead))
            .await
            .unwrap();
    let v =
        w.s.version(NewVersion {
            kind: "final",
            items: &[(slot, file)],
            ..NewVersion::internal(w.delivery, 2, w.lead)
        })
        .await
        .unwrap();
    owner(
        &w.db,
        true,
        "update app.versions set client_number = 2, released_at = now(), released_by = created_by \
         where id = $1",
        &[v],
    )
    .await
    .unwrap();
    owner(
        &w.db,
        true,
        "update app.versions set released_at = null, released_by = null, withdrawn_at = now(), \
         withdrawn_by = created_by, withdraw_reason = 'Wrong grade' where id = $1",
        &[v],
    )
    .await
    .unwrap();

    assert_raises(
        run(
            &w,
            w.lead,
            false,
            "insert into app.version_items (studio_id, project_id, version_id, slot_id, file_id, position) \
             select studio_id, project_id, id, $2, $3, 2 from app.versions where id = $1",
            &[v, slot2, file2],
        )
        .await,
        "version_frozen",
        "item insert into a withdrawn final",
    );
    assert_raises(
        run(
            &w,
            w.lead,
            false,
            "delete from app.version_items where version_id = $1",
            &[v],
        )
        .await,
        "version_frozen",
        "item delete from a withdrawn final",
    );
    let deleted: bool = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query_scalar("select app.soft_delete_version($1, now())")
            .bind(v)
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert!(!deleted, "a withdrawn final is never deleted");
    // Even were the version gone, its slot stays: it held masters a client received.
    owner(
        &w.db,
        true,
        "update app.versions set deleted_at = now(), deleted_by = created_by where id = $1",
        &[v],
    )
    .await
    .unwrap();
    let slot_deleted: bool = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query_scalar("select app.soft_delete_slot($1, now())")
            .bind(slot)
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert!(!slot_deleted, "the slot of a withdrawn final stays");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn agreed_date_trigger_still_guards(pool: PgPool) {
    let w = world(pool).await;
    assert_raises(
        run(
            &w,
            w.lead,
            false,
            "update app.milestones set agreed_date = '2026-12-09' where id = $1",
            &[w.m1.as_uuid()],
        )
        .await,
        "agreed_date_locked",
        "Lead moves an agreed date outside the window",
    );
    // A recorded approval alone opens nothing: the window is still the only way.
    let rec =
        w.s.on_behalf(
            w.p1,
            "date_change_decision",
            w.request,
            "call",
            d(11, 30),
            "x",
            w.lead,
        )
        .await
        .unwrap();
    let res = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query(APPROVE_RECORDED)
            .bind(w.request)
            .bind(w.lead.as_uuid())
            .bind(rec)
            .execute(&mut *c)
            .await?;
        sqlx::query("update app.milestones set agreed_date = '2026-12-08' where id = $1")
            .bind(w.m1.as_uuid())
            .execute(&mut *c)
            .await
            .map(|r| r.rows_affected())
    })
    .await;
    assert_raises(
        res,
        "agreed_date_locked",
        "recorded approval without the window",
    );
}

// ---------------------------------------------------------------- the migration on existing data

/// A fresh database at migration 0020 (from `template0`, so the migrated test template does not
/// apply), for checking what 0021 does to existing data.
struct PreDb {
    db: TestDb,
    name: String,
    main: PgPool,
}

async fn pre_0021(main: &PgPool) -> PreDb {
    let name = format!("xp_pre0021_{}", Uuid::now_v7().simple());
    sqlx::query(&format!(
        "create database {name} template template0 owner xp_migrator"
    ))
    .execute(main)
    .await
    .unwrap();
    let opts = (*main.connect_options()).clone().database(&name);
    let admin = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(opts)
        .await
        .unwrap();
    for m in db::MIGRATOR.iter().filter(|m| m.version <= 20) {
        sqlx::raw_sql(m.sql.as_ref())
            .execute(&admin)
            .await
            .unwrap_or_else(|e| panic!("migration {}: {e}", m.version));
    }
    PreDb {
        db: TestDb::new(admin).await.unwrap(),
        name,
        main: main.clone(),
    }
}

impl PreDb {
    async fn apply_0021(&self) {
        let m = db::MIGRATOR
            .iter()
            .find(|m| m.version == 21)
            .expect("migration 0021 exists");
        sqlx::raw_sql(m.sql.as_ref())
            .execute(&self.db.admin)
            .await
            .unwrap();
    }

    async fn drop(self) {
        self.db.app.close().await;
        self.db.admin.close().await;
        sqlx::query(&format!("drop database {} with (force)", self.name))
            .execute(&self.main)
            .await
            .unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn backfill_matches_existing_decisions(pool: PgPool) {
    let pre = pre_0021(&pool).await;
    let db = &pre.db;
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", roles.lead)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let p = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    s.member(p, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let m = s
        .milestone(
            p,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let delivery = s
        .milestone(
            p,
            2,
            "Delivery",
            MilestoneKind::Delivery,
            d(12, 6),
            d(12, 15),
        )
        .await
        .unwrap();
    // Two confirmations: v1 (later superseded) and v2. 20:00 UTC is the next day in IST.
    let mut snapshots = Vec::new();
    for (version, status, at) in [
        (1, "superseded", t(11, 20, 20, 0)),
        (2, "confirmed", t(11, 25, 6, 0)),
    ] {
        let id: Uuid = sqlx::query_scalar(
            "insert into app.plan_snapshots (studio_id, project_id, version, status, content, \
             sent_by, sent_at, confirmed_by, confirmed_at) \
             values ($1, $2, $3, $4, '{}'::jsonb, $5, $6, $7, $6) returning id",
        )
        .bind(s.id.as_uuid())
        .bind(p.as_uuid())
        .bind(version)
        .bind(status)
        .bind(lead.as_uuid())
        .bind(at)
        .bind(riya.as_uuid())
        .fetch_one(&db.admin)
        .await
        .unwrap();
        snapshots.push(id);
    }
    // One approved and one declined request.
    let mut requests = Vec::new();
    for (status, at, to) in [
        ("approved", t(11, 26, 19, 0), d(12, 8)),
        ("declined", t(11, 27, 4, 0), d(12, 9)),
    ] {
        let id: Uuid = sqlx::query_scalar(
            "insert into app.date_change_requests (studio_id, project_id, milestone_id, from_date, \
             to_date, reason, status, requested_by, requested_at, decided_by, decided_at) \
             values ($1, $2, $3, '2026-12-05', $4, 'Late assets', $5, $6, $7, $8, $7) returning id",
        )
        .bind(s.id.as_uuid())
        .bind(p.as_uuid())
        .bind(m.as_uuid())
        .bind(to)
        .bind(status)
        .bind(lead.as_uuid())
        .bind(at)
        .bind(riya.as_uuid())
        .fetch_one(&db.admin)
        .await
        .unwrap();
        requests.push(id);
    }
    // One release.
    let released = s.released_final(delivery, 1, 1, lead).await.unwrap();
    sqlx::query("update app.versions set label = 'Masters' where id = $1")
        .bind(released)
        .execute(&db.admin)
        .await
        .unwrap();
    pre.apply_0021().await;

    let rows: Vec<(
        String,
        String,
        Option<Uuid>,
        Uuid,
        NaiveDate,
        serde_json::Value,
    )> = sqlx::query_as(
        "select kind, actor_side, actor_id, subject_id, happened_on, facts \
             from app.project_history order by at",
    )
    .fetch_all(&db.admin)
    .await
    .unwrap();
    let released_at_ist: NaiveDate = sqlx::query_scalar(
        "select (released_at at time zone 'Asia/Kolkata')::date from app.versions where id = $1",
    )
    .bind(released)
    .fetch_one(&db.admin)
    .await
    .unwrap();
    let riya_id = Some(riya.as_uuid());
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert_eq!(
        rows[..4]
            .iter()
            .map(|r| (r.0.as_str(), r.1.as_str(), r.2, r.3, r.4))
            .collect::<Vec<_>>(),
        vec![
            ("plan_confirmed", "client", riya_id, snapshots[0], d(11, 21)),
            ("plan_confirmed", "client", riya_id, snapshots[1], d(11, 25)),
            (
                "date_change_approved",
                "client",
                riya_id,
                requests[0],
                d(11, 27)
            ),
            (
                "date_change_declined",
                "client",
                riya_id,
                requests[1],
                d(11, 27)
            ),
        ]
    );
    assert_eq!(rows[0].5, json!({ "version": 1, "actor_name": "Riya" }));
    assert_eq!(
        rows[2].5,
        json!({ "change_kind": "move", "milestone_name": "Layout review",
                "from": "2026-12-05", "to": "2026-12-08", "actor_name": "Riya" })
    );
    let r = &rows[4];
    assert_eq!(
        (r.0.as_str(), r.1.as_str(), r.2, r.3, r.4),
        (
            "finals_released",
            "studio",
            Some(lead.as_uuid()),
            released,
            released_at_ist
        )
    );
    assert_eq!(r.5, json!({ "client_number": 1, "label": "Masters" }));
    pre.drop().await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn released_finals_stay_frozen_after_migration(pool: PgPool) {
    let pre = pre_0021(&pool).await;
    let db = &pre.db;
    let s = db.studio("Xperienz").await.unwrap();
    let lead_role = s
        .role(
            Side::Studio,
            "Lead",
            Some(ProjectScope::All),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let p = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    let delivery = s
        .milestone(
            p,
            1,
            "Delivery",
            MilestoneKind::Delivery,
            d(12, 6),
            d(12, 15),
        )
        .await
        .unwrap();
    let released = s.released_final(delivery, 1, 1, lead).await.unwrap();
    let draft = s
        .version(NewVersion {
            kind: "final",
            ..NewVersion::internal(delivery, 2, lead)
        })
        .await
        .unwrap();
    pre.apply_0021().await;
    let rows: Vec<(Uuid, bool)> =
        sqlx::query_as("select id, ever_released from app.versions order by number")
            .fetch_all(&db.admin)
            .await
            .unwrap();
    assert_eq!(rows, vec![(released, true), (draft, false)]);
    let deleted: bool = with_user(&db.app, lead, async |c| {
        sqlx::query_scalar("select app.soft_delete_version($1, now())")
            .bind(released)
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert!(!deleted);
    pre.drop().await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn existing_exr_files_keep_standard(pool: PgPool) {
    let pre = pre_0021(&pool).await;
    let db = &pre.db;
    let s = db.studio("Xperienz").await.unwrap();
    let role = s
        .role(
            Side::Studio,
            "Lead",
            Some(ProjectScope::All),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", role).await.unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let p = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    let image = |name: &'static str, format: &'static str| NewFile {
        media_kind: "image",
        source_format: format,
        content_type: "image/x-exr",
        ..NewFile::ready(p, "review", name, lead)
    };
    let old_exr = s.file(image("old.exr", "exr")).await.unwrap();
    let aces_exr = s.file(image("new.exr", "exr")).await.unwrap();
    let png = s.file(image("still.png", "png")).await.unwrap();
    sqlx::query("update app.files set exr_view = 'aces_sdr' where id = $1")
        .bind(aces_exr)
        .execute(&db.admin)
        .await
        .unwrap();
    pre.apply_0021().await;
    for (file, expected) in [
        (old_exr, Some("standard")),
        (aces_exr, Some("aces_sdr")),
        (png, None),
    ] {
        let view: Option<String> =
            sqlx::query_scalar("select exr_view from app.files where id = $1")
                .bind(file)
                .fetch_one(&db.admin)
                .await
                .unwrap();
        assert_eq!(view.as_deref(), expected);
    }
    pre.drop().await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn builtin_roles_gain_new_defaults_custom_roles_do_not(pool: PgPool) {
    let pre = pre_0021(&pool).await;
    let db = &pre.db;
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    // The studio as it was before Plan 3B: none of the new defaults.
    sqlx::query(
        "delete from app.role_capabilities where cap_key in ('client_decision.record', 'final.upload')",
    )
    .execute(&db.admin)
    .await
    .unwrap();
    let caps_of = async |role: domain::ids::RoleId| -> Vec<String> {
        sqlx::query_scalar(
            "select cap_key from app.role_capabilities where role_id = $1 order by cap_key",
        )
        .bind(role.as_uuid())
        .fetch_all(&db.admin)
        .await
        .unwrap()
    };
    let lead_caps: Vec<Cap> = caps_of(roles.lead)
        .await
        .iter()
        .map(|k| Cap::from_key(k).unwrap())
        .collect();
    let artist_caps: Vec<Cap> = caps_of(roles.artist)
        .await
        .iter()
        .map(|k| Cap::from_key(k).unwrap())
        .collect();
    let custom_lead = s
        .role(
            Side::Studio,
            "Senior lead",
            Some(ProjectScope::All),
            &lead_caps,
        )
        .await
        .unwrap();
    let custom_artist = s
        .role(
            Side::Studio,
            "Compositor",
            Some(ProjectScope::Assigned),
            &artist_caps,
        )
        .await
        .unwrap();
    pre.apply_0021().await;

    let has =
        async |role: domain::ids::RoleId, key: &str| caps_of(role).await.iter().any(|k| k == key);
    assert!(has(roles.lead, "client_decision.record").await);
    assert!(has(roles.admin, "client_decision.record").await);
    assert!(has(roles.artist, "final.upload").await);
    assert!(has(roles.freelancer, "final.upload").await);
    assert!(!has(roles.artist, "client_decision.record").await);
    assert!(!has(roles.client_lead, "client_decision.record").await);
    assert!(!has(roles.client_lead, "final.upload").await);
    for custom in [custom_lead, custom_artist] {
        assert!(!has(custom, "client_decision.record").await);
        assert!(!has(custom, "final.upload").await);
    }
    pre.drop().await;
}

// ---------------------------------------------------------------- the primitive

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn insert_and_list_through_the_primitive(pool: PgPool) {
    use db::history::{HistoryKind, NewHistory};
    let w = world(pool).await;
    let (p1, snapshot, request, lead, riya) = (w.p1, w.snapshot, w.request, w.lead, w.riya);
    let now = t(11, 30, 10, 0);
    let rec = with_user(&w.db.app, lead, async |c| {
        let created = db::on_behalf::project_created_ist(&mut *c, p1).await?;
        assert!(created.is_some());
        let rec = db::on_behalf::insert(
            &mut *c,
            p1,
            SubjectKind::PlanConfirmation,
            snapshot,
            &agreement(),
            lead,
            now,
        )
        .await?;
        db::history::append(
            &mut *c,
            p1,
            &NewHistory {
                kind: HistoryKind::PlanConfirmed,
                actor_side: Side::Studio,
                actor: lead,
                on_behalf: Some(rec),
                subject: snapshot,
                happened_on: d(11, 30),
                facts: json!({ "version": 1 }),
            },
            now,
        )
        .await?;
        Ok::<_, sqlx::Error>(rec)
    })
    .await
    .unwrap();
    // The client's own decision, inside its change window.
    with_user(&w.db.app, riya, async |c| {
        sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
            .execute(&mut *c)
            .await?;
        db::history::append(
            &mut *c,
            p1,
            &NewHistory {
                kind: HistoryKind::DateChangeDeclined,
                actor_side: Side::Client,
                actor: riya,
                on_behalf: None,
                subject: request,
                happened_on: d(11, 30),
                facts: json!({ "change_kind": "move" }),
            },
            now + chrono::Duration::minutes(5),
        )
        .await?;
        Ok::<_, sqlx::Error>(())
    })
    .await
    .unwrap();

    let row = with_user(&w.db.app, lead, async |c| db::on_behalf::get(c, rec).await)
        .await
        .unwrap()
        .expect("record visible to the studio");
    assert_eq!(row.subject_kind, SubjectKind::PlanConfirmation);
    assert_eq!(row.subject_id, snapshot);
    assert_eq!(row.via, Channel::Call);
    assert_eq!(row.note, "Agreed on the Monday call");
    assert_eq!(row.recorded_by, lead);
    assert_eq!(row.recorded_at, now);
    assert_eq!(
        db::on_behalf::audit_value(rec, &agreement()),
        json!({ "id": rec, "via": "call", "agreed_on": "2026-11-30", "note": "Agreed on the Monday call" })
    );

    for viewer in [lead, riya] {
        let list = with_user(&w.db.app, viewer, async |c| {
            db::history::list(c, p1, 50).await
        })
        .await
        .unwrap();
        assert_eq!(list.len(), 2);
        // Newest first.
        assert_eq!(list[0].kind, HistoryKind::DateChangeDeclined);
        assert_eq!(list[0].actor_side, Side::Client);
        assert_eq!(list[0].actor, Some(riya));
        assert_eq!(
            list[0].facts,
            json!({ "change_kind": "move", "actor_name": "Riya" })
        );
        assert!(list[0].on_behalf.is_none());
        assert_eq!(list[1].kind, HistoryKind::PlanConfirmed);
        assert_eq!(list[1].actor_side, Side::Studio);
        assert_eq!(list[1].happened_on, d(11, 30));
        assert_eq!(list[1].facts, json!({ "version": 1 }));
        assert_eq!(list[1].on_behalf.as_ref(), Some(&row));
    }
    // Another project's client sees nothing.
    let none = with_user(&w.db.app, w.omar, async |c| {
        db::history::list(c, p1, 50).await
    })
    .await
    .unwrap();
    assert!(none.is_empty());
}
