//! Plan 8 H5: personal-data export, erasure as anonymisation, note redaction and its re-apply
//! after a restore. Under the real `xp_app` login, with the built-in roles.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::privacy::{EraseInput, EraseOutcome, erase, export_person};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, NewUser, StudioFixture, TestDb, UserStatus};
use db::tx::with_user;
use domain::ids::{OnBehalfId, ProjectId, UserId};
use domain::principal::Side;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 6, 0, 0).single().unwrap()
}

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

/// One `app.privacy_requests` row as restore.sh carries it.
type LedgerRow = (
    Uuid,
    Uuid,
    String,
    Option<Uuid>,
    Vec<Uuid>,
    DateTime<Utc>,
    Uuid,
    String,
);

const REDACTED: &str = "[Removed at the person's request on 2 Dec 2026]";

struct World {
    db: TestDb,
    s: StudioFixture,
    roles: BuiltinRoles,
    admin: UserId,
    lead: UserId,
    artist: UserId,
    ravi: UserId,
    p1: ProjectId,
    p2: ProjectId,
    /// A note on p1 naming Ravi; the record is in the audit and history too.
    named: Uuid,
    /// A note on p1 not naming him.
    plain: Uuid,
    /// A note on p2, where Ravi is not a member.
    elsewhere: Uuid,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    drop(conn);
    let admin = s
        .staff("Asha", "asha@xperie.nz", roles.admin)
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let artist = s
        .staff("Arun", "arun@xperie.nz", roles.artist)
        .await
        .unwrap();
    let company = s.client_company("Lumen").await.unwrap();
    let ravi = s
        .user(NewUser {
            side: Side::Client,
            display_name: "Ravi Kumar",
            email: Some("ravi@lumen.in"),
            phone: Some("+919812345678"),
            google_sub: None,
            status: UserStatus::Active,
        })
        .await
        .unwrap();
    s.link_client(ravi, company).await.unwrap();
    let p1 = s.project(company, "LUM-1", "Lobby").await.unwrap();
    let p2 = s.project(company, "LUM-2", "Tower").await.unwrap();
    s.member(p1, ravi, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.assign(p1, artist).await.unwrap();

    let subject = Uuid::now_v7();
    let named = s
        .on_behalf(
            p1,
            "plan_confirmation",
            subject,
            "call",
            d(11, 30),
            "Ravi Kumar agreed on the call (ravi@lumen.in)",
            lead,
        )
        .await
        .unwrap();
    let plain = s
        .on_behalf(
            p1,
            "plan_confirmation",
            Uuid::now_v7(),
            "email",
            d(11, 29),
            "Agreed by email",
            lead,
        )
        .await
        .unwrap();
    let elsewhere = s
        .on_behalf(
            p2,
            "plan_confirmation",
            Uuid::now_v7(),
            "call",
            d(11, 28),
            "Ravi Kumar said yes",
            lead,
        )
        .await
        .unwrap();
    // The record's copies: the audit entry and the history row.
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at) \
         values ($1, $2, 'plan.confirmation_recorded', 'plan_snapshot', $3, $4, now())",
    )
    .bind(s.id.as_uuid())
    .bind(lead.as_uuid())
    .bind(subject)
    .bind(json!({"project": p1, "on_behalf": {"id": named, "via": "call", "agreed_on": "2026-11-30",
                  "note": "Ravi Kumar agreed on the call (ravi@lumen.in)"}}))
    .execute(&db.admin)
    .await
    .unwrap();
    s.history_row(
        p1,
        "plan_confirmed",
        "studio",
        Some(lead),
        Some(named),
        subject,
        d(11, 30),
        json!({"version": 1}),
    )
    .await
    .unwrap();
    // Ravi's own decision in the portal, with his name copied.
    s.history_row(
        p1,
        "plan_confirmed",
        "client",
        Some(ravi),
        None,
        Uuid::now_v7(),
        d(11, 20),
        json!({"version": 0, "actor_name": "Ravi Kumar"}),
    )
    .await
    .unwrap();
    // An audit entry carrying his contact.
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at) \
         values ($1, $2, 'user.contact_changed', 'user', $3, $4, now())",
    )
    .bind(s.id.as_uuid())
    .bind(admin.as_uuid())
    .bind(ravi.as_uuid())
    .bind(json!({"before": {"email": "RAVI@lumen.in", "phone": "+919812345678"},
                 "after": {"display_name": "Ravi Kumar"}, "other": {"email": "x@y.in"}}))
    .execute(&db.admin)
    .await
    .unwrap();
    // Sign-in state: a session, a code challenge and the send log.
    sqlx::query(
        "insert into app.sessions (studio_id, user_id, token_hash, expires_at, last_seen_at) \
         values ($1, $2, decode(repeat('ab', 32), 'hex'), now() + interval '1 day', now())",
    )
    .bind(s.id.as_uuid())
    .bind(ravi.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.otp_challenges (studio_id, identifier, channel, code_hash, browser_binding, expires_at) \
         values ($1, 'ravi@lumen.in', 'email', '\\x00', '\\x00', now())",
    )
    .bind(s.id.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.otp_send_log (studio_id, identifier, sent_at) values ($1, '+919812345678', now())",
    )
    .bind(s.id.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    World {
        db,
        s,
        roles,
        admin,
        lead,
        artist,
        ravi,
        p1,
        p2,
        named,
        plain,
        elsewhere,
    }
}

fn input(w: &World, redact: &[Uuid]) -> EraseInput {
    EraseInput {
        user: w.ravi,
        confirm_name: "Ravi Kumar".into(),
        reason: "Client asked by email on 1 Dec".into(),
        redact: redact.iter().copied().map(OnBehalfId).collect(),
    }
}

async fn erase_as(w: &World, by: UserId, i: EraseInput) -> Result<EraseOutcome, sqlx::Error> {
    with_user(&w.db.app, by, async |c| erase(c, by, &i, t0()).await).await
}

async fn note_of(w: &World, id: Uuid) -> String {
    sqlx::query_scalar("select note from app.on_behalf_records where id = $1")
        .bind(id)
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn export_has_every_section(pool: PgPool) {
    let w = world(pool).await;
    let out = with_user(&w.db.app, w.admin, async |c| export_person(c, w.ravi).await)
        .await
        .unwrap()
        .expect("visible");
    let keys: Vec<&str> = out
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for k in [
        "profile",
        "studio_membership",
        "project_memberships",
        "invitations",
        "sessions",
        "comments_authored",
        "plan_questions_asked",
        "qc_requests",
        "decisions_in_portal",
        "hand_over_reasons",
        "notes_mentioning",
        "audit_as_actor",
        "downloads",
    ] {
        assert!(keys.contains(&k), "missing section {k}: {keys:?}");
    }
    assert_eq!(out["profile"]["email"], "ravi@lumen.in");
    assert_eq!(out["project_memberships"][0]["project_code"], "LUM-1");
    assert_eq!(out["sessions"]["signed_in_sessions"], 1);
    assert_eq!(out["decisions_in_portal"].as_array().unwrap().len(), 1);
    // Never a token, never a code hash.
    let text = out.to_string();
    assert!(
        !text.contains("token") && !text.contains("code_hash"),
        "{text}"
    );
    // An unknown person is None.
    let none = with_user(&w.db.app, w.admin, async |c| {
        export_person(c, UserId(Uuid::now_v7())).await
    })
    .await
    .unwrap();
    assert!(none.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn notes_mentioning_finds_name_email_phone(pool: PgPool) {
    let w = world(pool).await;
    // A third note naming him only by phone, without the plus.
    let by_phone =
        w.s.on_behalf(
            w.p1,
            "plan_confirmation",
            Uuid::now_v7(),
            "whatsapp",
            d(11, 27),
            "Confirmed from 919812345678",
            w.lead,
        )
        .await
        .unwrap();
    let out = with_user(&w.db.app, w.admin, async |c| export_person(c, w.ravi).await)
        .await
        .unwrap()
        .unwrap();
    let ids: Vec<String> = out["notes_mentioning"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["record_id"].as_str().unwrap().to_string())
        .collect();
    assert!(ids.contains(&w.named.to_string()));
    assert!(ids.contains(&by_phone.to_string()));
    // Not the plain note, and not a note on a project he is not on.
    assert!(!ids.contains(&w.plain.to_string()));
    assert!(!ids.contains(&w.elsewhere.to_string()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erase_anonymises_and_ends_sessions(pool: PgPool) {
    let w = world(pool).await;
    let out = erase_as(&w, w.admin, input(&w, &[])).await.unwrap();
    assert_eq!(out, EraseOutcome::Erased { redacted: 0 });
    let (name, email, phone, status, erased): (String, Option<String>, Option<String>, String, bool) =
        sqlx::query_as(
            "select display_name, email::text, phone, status, erased_at is not null from app.users where id = $1",
        )
        .bind(w.ravi.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(name, "Former client member");
    assert_eq!((email, phone), (None, None));
    assert_eq!(status, "deactivated");
    assert!(erased);
    for (table, cond) in [
        ("app.sessions", "user_id = $1"),
        (
            "app.otp_challenges",
            "identifier = 'ravi@lumen.in' and $1 is not null",
        ),
        (
            "app.otp_send_log",
            "identifier = '+919812345678' and $1 is not null",
        ),
        ("app.invitations", "user_id = $1"),
    ] {
        let n: i64 = sqlx::query_scalar(&format!("select count(*) from {table} where {cond}"))
            .bind(w.ravi.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
        assert_eq!(n, 0, "{table} still holds the person");
    }
    // An erased person can never be made active again.
    let back =
        sqlx::query("update app.users set status = 'active', deactivated_at = null where id = $1")
            .bind(w.ravi.as_uuid())
            .execute(&w.db.admin)
            .await;
    assert!(back.is_err(), "an erased person was reactivated");
    // A second erasure is refused.
    let again = erase_as(
        &w,
        w.admin,
        EraseInput {
            confirm_name: "Former client member".into(),
            ..input(&w, &[])
        },
    )
    .await
    .unwrap();
    assert_eq!(again, EraseOutcome::Refused("already_erased"));
    // The audit has the erasure, ids only.
    let data: Value = sqlx::query_scalar(
        "select data from app.audit_events where action = 'privacy.erased' and target_id = $1",
    )
    .bind(w.ravi.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(data, json!({"redacted": []}));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erase_refusals(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(
        erase_as(
            &w,
            w.admin,
            EraseInput {
                confirm_name: "Ravi".into(),
                ..input(&w, &[])
            }
        )
        .await
        .unwrap(),
        EraseOutcome::Refused("confirm_mismatch")
    );
    assert_eq!(
        erase_as(
            &w,
            w.admin,
            EraseInput {
                user: w.admin,
                confirm_name: "Asha".into(),
                ..input(&w, &[])
            }
        )
        .await
        .unwrap(),
        EraseOutcome::Refused("cannot_erase_self")
    );
    assert_eq!(
        erase_as(
            &w,
            w.admin,
            EraseInput {
                reason: "Ravi Kumar asked".into(),
                ..input(&w, &[])
            }
        )
        .await
        .unwrap(),
        EraseOutcome::Refused("reason_has_personal_data")
    );
    assert_eq!(
        erase_as(&w, w.admin, input(&w, &[w.elsewhere]))
            .await
            .unwrap(),
        EraseOutcome::Refused("not_on_their_projects")
    );
    // The only Admin, erased by a second Admin-class person who is not counted (a freelancer
    // would not be): make a second admin, then erase the first, then the second cannot go.
    let asha2 =
        w.s.staff("Bea", "bea@xperie.nz", w.roles.admin)
            .await
            .unwrap();
    assert!(matches!(
        erase_as(
            &w,
            asha2,
            EraseInput {
                user: w.admin,
                confirm_name: "Asha".into(),
                ..input(&w, &[])
            }
        )
        .await
        .unwrap(),
        EraseOutcome::Erased { .. }
    ));
    // Now Bea is the last Admin: someone else with users.manage cannot erase her.
    let people =
        w.s.role(
            Side::Studio,
            "People",
            Some(domain::principal::ProjectScope::All),
            &[
                domain::capability::Cap::UsersManage,
                domain::capability::Cap::ProjectView,
            ],
        )
        .await
        .unwrap();
    let hr = w.s.staff("Hari", "hari@xperie.nz", people).await.unwrap();
    assert_eq!(
        erase_as(
            &w,
            hr,
            EraseInput {
                user: asha2,
                confirm_name: "Bea".into(),
                ..input(&w, &[])
            }
        )
        .await
        .unwrap(),
        EraseOutcome::Refused("last_admin")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erase_rewrites_history_actor_name(pool: PgPool) {
    let w = world(pool).await;
    erase_as(&w, w.admin, input(&w, &[])).await.unwrap();
    let names: Vec<String> = sqlx::query_scalar(
        "select facts ->> 'actor_name' from app.project_history where actor_id = $1",
    )
    .bind(w.ravi.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(names, vec!["Former client member".to_string()]);
    // The history reads still work for the studio (the decision stays).
    let rows = with_user(&w.db.app, w.lead, async |c| {
        db::history::list(c, w.p1, 50).await
    })
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erase_scrubs_contact_values_in_audit_data(pool: PgPool) {
    let w = world(pool).await;
    erase_as(&w, w.admin, input(&w, &[])).await.unwrap();
    let data: Value = sqlx::query_scalar(
        "select data from app.audit_events where action = 'user.contact_changed'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        data,
        json!({"before": {"email": "[erased]", "phone": "[erased]"},
               "after": {"display_name": "Former client member"}, "other": {"email": "x@y.in"}})
    );
    // Contact values under contact keys are gone everywhere; an agreement note quoting them
    // changes only when the Admin picks it for redaction (the next test).
    let all: Vec<String> =
        sqlx::query_scalar("select data::text from app.audit_events where not data ? 'on_behalf'")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    for t in all {
        assert!(
            !t.to_lowercase().contains("ravi@lumen.in") && !t.contains("+919812345678"),
            "{t}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn redaction_updates_audit_and_history_copies(pool: PgPool) {
    let w = world(pool).await;
    let out = erase_as(&w, w.admin, input(&w, &[w.named])).await.unwrap();
    assert_eq!(out, EraseOutcome::Erased { redacted: 1 });
    assert_eq!(note_of(&w, w.named).await, REDACTED);
    assert_eq!(note_of(&w, w.plain).await, "Agreed by email");
    assert_eq!(note_of(&w, w.elsewhere).await, "Ravi Kumar said yes");
    let audit_note: String = sqlx::query_scalar(
        "select data -> 'on_behalf' ->> 'note' from app.audit_events where action = 'plan.confirmation_recorded'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(audit_note, REDACTED);
    // The redaction is audited (ids only) and the history read shows the replacement.
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'privacy.note_redacted' and target_id = $1 and data = '{}'",
    )
    .bind(w.named)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(n, 1);
    let rows = with_user(&w.db.app, w.lead, async |c| {
        db::history::list(c, w.p1, 50).await
    })
    .await
    .unwrap();
    let recorded = rows.iter().find_map(|r| r.on_behalf.as_ref()).unwrap();
    assert_eq!(recorded.note, REDACTED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn redaction_is_admin_only_and_note_only(pool: PgPool) {
    let w = world(pool).await;
    let call = async |who: UserId, sql: &'static str| {
        with_user(&w.db.app, who, async |c| {
            sqlx::query(sql)
                .bind(w.named)
                .bind(w.ravi.as_uuid())
                .bind(t0())
                .execute(c)
                .await
        })
        .await
    };
    let redact = "select app.privacy_redact_note($2, $1, $3, 'asked')";
    let erase_fn = "select app.privacy_erase_user($2, $3, 'asked', array[$1::uuid])";
    for who in [w.ravi, w.artist, w.lead] {
        for sql in [redact, erase_fn] {
            let e = call(who, sql).await.expect_err("refused");
            assert_eq!(
                e.as_database_error().and_then(|d| d.code()).as_deref(),
                Some("42501"),
                "{sql} by {who:?}"
            );
        }
    }
    // Without a context at all.
    let e = sqlx::query("select app.privacy_redact_note($2, $1, now(), 'x')")
        .bind(w.named)
        .bind(w.ravi.as_uuid())
        .execute(&w.db.app)
        .await
        .expect_err("refused");
    assert_eq!(
        e.as_database_error().and_then(|d| d.code()).as_deref(),
        Some("42501")
    );
    // A forged id (another project's note) through the erasure is refused.
    let forged = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query("select app.privacy_erase_user($1, $2, 'asked', array[$3::uuid])")
            .bind(w.ravi.as_uuid())
            .bind(t0())
            .bind(w.elsewhere)
            .execute(c)
            .await
    })
    .await
    .expect_err("refused");
    assert_eq!(
        forged.as_database_error().and_then(|d| d.code()).as_deref(),
        Some("42501")
    );
    // The internal cores are not callable by the app at all.
    for sql in [
        "select app.privacy_redact_core($1, now()) where $2::uuid is not null and $3::timestamptz is not null",
        "select app.privacy_erase_core($2, $3) where $1::uuid is not null",
        "select app.privacy_reapply() where $1::uuid is not null and $2::uuid is not null and $3::timestamptz is not null",
    ] {
        let e = call(w.admin, sql).await.expect_err("not executable");
        assert_eq!(
            e.as_database_error().and_then(|d| d.code()).as_deref(),
            Some("42501"),
            "{sql}"
        );
    }
    let before: (String, String, NaiveDate, Uuid) = sqlx::query_as(
        "select subject_kind, via, agreed_on, recorded_by from app.on_behalf_records where id = $1",
    )
    .bind(w.named)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    // The Admin's redaction changes the note to the fixed text and nothing else.
    call(w.admin, redact).await.unwrap();
    assert_eq!(note_of(&w, w.named).await, REDACTED);
    let after: (String, String, NaiveDate, Uuid) = sqlx::query_as(
        "select subject_kind, via, agreed_on, recorded_by from app.on_behalf_records where id = $1",
    )
    .bind(w.named)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(before, after);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn append_only_still_refused_for_everything_else(pool: PgPool) {
    let w = world(pool).await;
    for sql in [
        "update app.on_behalf_records set note = 'changed' where id = $1",
        "update app.on_behalf_records set via = 'other' where id = $1",
        "delete from app.on_behalf_records where id = $1",
        "update app.project_history set facts = '{}' where on_behalf_id = $1",
        "delete from app.project_history where on_behalf_id = $1",
        "update app.audit_events set data = '{}' where data -> 'on_behalf' ->> 'id' = $1::text",
        "delete from app.audit_events where data -> 'on_behalf' ->> 'id' = $1::text",
        "update app.privacy_requests set reason = 'x' where $1::uuid is not null",
        "insert into app.privacy_requests (studio_id, kind, subject_user, at, by_user, reason) \
         select studio_id, 'erasure', id, now(), id, 'x' from app.users where id <> $1",
    ] {
        let res = with_user(&w.db.app, w.admin, async |c| {
            sqlx::query(sql).bind(w.named).execute(c).await
        })
        .await;
        match res {
            Err(_) => {}
            Ok(r) => assert_eq!(r.rows_affected(), 0, "{sql} changed rows"),
        }
    }
    assert_eq!(
        note_of(&w, w.named).await,
        "Ravi Kumar agreed on the call (ravi@lumen.in)"
    );
    // After an erasure the ledger is still append-only for the app.
    erase_as(&w, w.admin, input(&w, &[w.named])).await.unwrap();
    let r = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query("delete from app.privacy_requests")
            .execute(c)
            .await
    })
    .await;
    assert!(r.is_err() || r.unwrap().rows_affected() == 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reapply_after_restore_is_idempotent(pool: PgPool) {
    let w = world(pool).await;
    // "Dump": the database as it is. Erase in a transaction, keep the ledger the erasure
    // wrote (restore.sh carries the ledger across), then roll back: the old values are back,
    // as after restoring the dump.
    let mut tx = w.db.app.begin().await.unwrap();
    db::tx::set_local_user(&mut tx, w.admin).await.unwrap();
    let i = input(&w, &[w.named]);
    erase(&mut tx, w.admin, &i, t0()).await.unwrap();
    let ledger: Vec<LedgerRow> =
        sqlx::query_as(
            "select id, studio_id, kind, subject_user, record_ids, at, by_user, reason from app.privacy_requests",
        )
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(
        note_of(&w, w.named).await,
        "Ravi Kumar agreed on the call (ravi@lumen.in)"
    );

    // The restore: put the ledger back (as restore.sh does) and re-apply, twice.
    for (id, studio, kind, subject, records, at, by, reason) in &ledger {
        sqlx::query(
            "insert into app.privacy_requests (id, studio_id, kind, subject_user, record_ids, at, by_user, reason) \
             values ($1, $2, $3, $4, $5, $6, $7, $8) on conflict (id) do nothing",
        )
        .bind(id).bind(studio).bind(kind).bind(subject).bind(records).bind(at).bind(by).bind(reason)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    let snapshot = async || -> (String, Option<String>, String, String, i64, i64) {
        sqlx::query_as(
            "select u.display_name, u.email::text, u.status, \
                    (select note from app.on_behalf_records where id = $2), \
                    (select count(*) from app.sessions where user_id = u.id), \
                    (select count(*) from app.audit_events where data::text like '%ravi@lumen.in%') \
             from app.users u where u.id = $1",
        )
        .bind(w.ravi.as_uuid())
        .bind(w.named)
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
    };
    let n: i32 = sqlx::query_scalar("select app.privacy_reapply()")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 1);
    let first = snapshot().await;
    assert_eq!(
        first,
        (
            "Former client member".into(),
            None,
            "deactivated".into(),
            REDACTED.into(),
            0,
            0
        )
    );
    sqlx::query("select app.privacy_reapply()")
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(snapshot().await, first);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn privacy_requests_hold_no_personal_data(pool: PgPool) {
    let w = world(pool).await;
    with_user(&w.db.app, w.admin, async |c| {
        db::privacy::log_export(c, w.ravi, t0()).await
    })
    .await
    .unwrap();
    erase_as(&w, w.admin, input(&w, &[w.named])).await.unwrap();
    let rows: Vec<String> =
        sqlx::query_scalar("select row_to_json(r)::text from app.privacy_requests r")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(rows.len(), 2);
    for r in rows {
        let l = r.to_lowercase();
        for needle in ["ravi", "lumen.in", "919812345678", "agreed on the call"] {
            assert!(!l.contains(needle), "{needle} in {r}");
        }
    }
    // The ledger is readable by users.manage only.
    let lead_sees: i64 = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query_scalar("select count(*) from app.privacy_requests")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(lead_sees, 0);
    let _ = (w.p2, w.plain);
}

/// Plan 7 x 8 (C7-3): the export has a `notifications` section (preferences, the WhatsApp
/// profile and consent history, the last 90 days of deliveries without their text, the in-app
/// notices without their text), and erasure forgets preferences, deliveries, notices, the
/// profile and the person's inbound WhatsApp replies, keeping only a hash of an opted-out
/// number so it is never messaged again (a new person with that number counts as opted out).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn notifications_are_exported_and_forgotten(pool: PgPool) {
    let w = world(pool).await;
    let sid = w.s.id.as_uuid();
    let ravi = w.ravi.as_uuid();
    for sql in [
        "insert into app.notify_prefs (user_id, studio_id, category, channel, enabled) \
         values ($2, $1, 'reviews', 'email', false)",
        "insert into app.notify_profiles (user_id, studio_id, whatsapp_opted_out_at, \
            whatsapp_opt_out_source) values ($2, $1, now(), 'whatsapp_reply')",
        "insert into app.whatsapp_consent (studio_id, user_id, event, source, at) \
         values ($1, $2, 'opted_out', 'whatsapp_reply', now())",
        "insert into app.notifications (studio_id, user_id, event, category, title, body, created_at) \
         values ($1, $2, 'review_ready', 'reviews', 'Lobby: Lighting V3 is ready', 'secret body', now())",
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, \
            send_after, payload) values ($1, 'review_ready', $2, 'email', 'k:' || $2::text, 'queued', \
            now(), '{\"email_text\": \"secret body\"}'::jsonb)",
        "insert into app.notify_outbox (studio_id, source, action, data, at, dedupe_key) \
         values ($1, 'inbound', 'whatsapp_reply', \
                 '{\"from\": \"+919812345678\", \"text\": \"call me\"}'::jsonb, now(), 'in:1')",
    ] {
        sqlx::query(sql)
            .bind(sid)
            .bind(ravi)
            .execute(&w.db.admin)
            .await
            .unwrap();
    }

    let out = with_user(&w.db.app, w.admin, async |c| export_person(c, w.ravi).await)
        .await
        .unwrap()
        .unwrap();
    let n = &out["notifications"];
    assert_eq!(n["preferences"][0]["category"], "reviews");
    assert_eq!(n["preferences"][0]["enabled"], false);
    assert_eq!(n["whatsapp"]["opted_out_source"], "whatsapp_reply");
    assert_eq!(n["consent"][0]["event"], "opted_out");
    assert_eq!(n["deliveries"][0]["channel"], "email");
    assert_eq!(n["notices"][0]["event"], "review_ready");
    assert!(!out.to_string().contains("secret body"), "{n}");

    assert_eq!(
        erase_as(&w, w.admin, input(&w, &[])).await.unwrap(),
        EraseOutcome::Erased { redacted: 0 }
    );
    for (table, cond) in [
        ("app.notify_prefs", "user_id = $1"),
        ("app.notify_profiles", "user_id = $1"),
        ("app.notifications", "user_id = $1"),
        ("app.notify_sends", "user_id = $1"),
        (
            "app.notify_outbox",
            "source = 'inbound' and data ->> 'from' = '+919812345678' and $1 is not null",
        ),
    ] {
        let n: i64 = sqlx::query_scalar(&format!("select count(*) from {table} where {cond}"))
            .bind(ravi)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
        assert_eq!(n, 0, "{table} still holds the person");
    }
    // The number stays opted out for whoever has it next.
    let next =
        w.s.user(NewUser {
            side: Side::Client,
            display_name: "New Person",
            email: Some("new@lumen.in"),
            phone: Some("+919812345678"),
            google_sub: None,
            status: UserStatus::Active,
        })
        .await
        .unwrap();
    let mut conn = w.db.notifier_pool().await.unwrap().acquire().await.unwrap();
    let c = db::notify_side::contacts(&mut conn, &[next], t0())
        .await
        .unwrap();
    assert!(
        c[0].whatsapp_opted_out,
        "the tombstone keeps the number opted out"
    );
    let stored: Vec<String> =
        sqlx::query_scalar("select phone_sha256 from app.notify_whatsapp_tombstones")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(stored.len(), 1);
    assert!(!stored[0].contains("9812345678"));
}

/// Rows the notification system keeps about OTHER people, mentioning Ravi (SEC-5 / DATA-3):
/// the outbox data of an audit event, a notice to the Lead, a queued email, and a forwarded
/// WhatsApp reply (the notice body and the composed send).
async fn seed_notification_copies(w: &World) -> (Uuid, Uuid) {
    let sid = w.s.id.as_uuid();
    let lead = w.lead.as_uuid();
    let reply_outbox: Uuid = sqlx::query_scalar(
        "insert into app.notify_outbox (studio_id, source, action, data, at, dedupe_key) \
         values ($1, 'inbound', 'whatsapp_reply', \
                 '{\"from\": \"+919812345678\", \"text\": \"please call me about the lobby\"}'::jsonb, \
                 now(), 'in:fx8') returning id",
    )
    .bind(sid)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    let audit_outbox: Uuid = sqlx::query_scalar(
        "insert into app.notify_outbox (studio_id, source, action, data, at, dedupe_key) \
         values ($1, 'audit', 'user.contact_changed', \
                 '{\"before\": {\"note\": \"Ravi Kumar (ravi@lumen.in, +91 98123 45678)\"}, \"who\": \"RAVI KUMAR\"}'::jsonb, \
                 now(), 'au:fx8') returning id",
    )
    .bind(sid)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    let notice: Uuid = sqlx::query_scalar(
        "insert into app.notifications (studio_id, user_id, event, category, title, body, created_at) \
         values ($1, $2, 'client_decision', 'client_answers', 'Ravi Kumar confirmed the plan', \
                 'Reach him on ravi@lumen.in or +919812345678.', now()) returning id",
    )
    .bind(sid)
    .bind(lead)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    let wa_notice: Uuid = sqlx::query_scalar(
        "insert into app.notifications (studio_id, outbox_id, user_id, event, category, title, body, created_at) \
         values ($1, $3, $2, 'whatsapp_reply', 'client_answers', 'WhatsApp from Ravi Kumar (Lobby)', \
                 '\"please call me about the lobby\"', now()) returning id",
    )
    .bind(sid)
    .bind(lead)
    .bind(reply_outbox)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.notify_sends (studio_id, outbox_id, event, user_id, channel, idempotency_key, status, \
            send_after, payload) values ($1, $3, 'whatsapp_reply', $2, 'email', 'k:wa:fx8', 'queued', now(), \
            '{\"email_text\": \"WhatsApp from Ravi Kumar: please call me about the lobby\"}'::jsonb)",
    )
    .bind(sid)
    .bind(lead)
    .bind(reply_outbox)
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, \
            send_after, payload) values ($1, 'client_decision', $2, 'email', 'k:cd:fx8', 'queued', now(), \
            '{\"email_text\": \"Ravi Kumar confirmed (ravi@lumen.in)\"}'::jsonb)",
    )
    .bind(sid)
    .bind(lead)
    .execute(&w.db.admin)
    .await
    .unwrap();
    let _ = (wa_notice, notice);
    (audit_outbox, reply_outbox)
}

/// Everything that still mentions Ravi anywhere in the notification tables.
async fn notification_leaks(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "select t from ( \
           select 'outbox:' || data::text as t from app.notify_outbox \
           union all select 'notice:' || title || '|' || body from app.notifications \
           union all select 'send:' || coalesce(payload::text, '') || batch_items::text from app.notify_sends \
         ) x where t ~* '(ravi|9812345678|98123 45678|lumen\\.in|call me about)'",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erase_scrubs_notification_copies_of_others(pool: PgPool) {
    let w = world(pool).await;
    seed_notification_copies(&w).await;
    assert!(!notification_leaks(&w.db.admin).await.is_empty());
    assert_eq!(
        erase_as(&w, w.admin, input(&w, &[])).await.unwrap(),
        EraseOutcome::Erased { redacted: 0 }
    );
    let leaks = notification_leaks(&w.db.admin).await;
    assert!(leaks.is_empty(), "still there: {leaks:?}");
    // The other people's rows stay, scrubbed.
    let titles: Vec<String> =
        sqlx::query_scalar("select title from app.notifications order by title")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert!(
        titles.contains(&"Former client member confirmed the plan".to_string()),
        "{titles:?}"
    );
    let reply_send: Option<String> = sqlx::query_scalar(
        "select status from app.notify_sends where idempotency_key = 'k:wa:fx8'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(reply_send.as_deref(), Some("cancelled"));
    let body: String =
        sqlx::query_scalar("select body from app.notifications where event = 'whatsapp_reply'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(body, REDACTED);
}

/// DATA-4: after a restore brings the old values back, `privacy_reapply()` also forgets the
/// notification profile, preferences and notices, and scrubs the others' copies again.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reapply_replays_notification_forgetting(pool: PgPool) {
    let w = world(pool).await;
    let sid = w.s.id.as_uuid();
    let ravi = w.ravi.as_uuid();
    for sql in [
        "insert into app.notify_prefs (user_id, studio_id, category, channel, enabled) \
         values ($2, $1, 'reviews', 'email', false)",
        "insert into app.notify_profiles (user_id, studio_id, whatsapp_opted_out_at, \
            whatsapp_opt_out_source) values ($2, $1, now(), 'whatsapp_reply')",
        "insert into app.notifications (studio_id, user_id, event, category, title, body, created_at) \
         values ($1, $2, 'review_ready', 'reviews', 'Lobby: V3 ready', 'x', now())",
    ] {
        sqlx::query(sql)
            .bind(sid)
            .bind(ravi)
            .execute(&w.db.admin)
            .await
            .unwrap();
    }
    // Erase inside a transaction, keep the ledger, roll back: the dump's old values are back.
    let mut tx = w.db.app.begin().await.unwrap();
    db::tx::set_local_user(&mut tx, w.admin).await.unwrap();
    erase(&mut tx, w.admin, &input(&w, &[]), t0())
        .await
        .unwrap();
    let ledger: Vec<LedgerRow> = sqlx::query_as(
        "select id, studio_id, kind, subject_user, record_ids, at, by_user, reason from app.privacy_requests",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.rollback().await.unwrap();
    seed_notification_copies(&w).await; // after the "dump": the old values are back
    for (id, studio, kind, subject, records, at, by, reason) in &ledger {
        sqlx::query(
            "insert into app.privacy_requests (id, studio_id, kind, subject_user, record_ids, at, by_user, reason) \
             values ($1, $2, $3, $4, $5, $6, $7, $8) on conflict (id) do nothing",
        )
        .bind(id).bind(studio).bind(kind).bind(subject).bind(records).bind(at).bind(by).bind(reason)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    assert!(!notification_leaks(&w.db.admin).await.is_empty());
    for _ in 0..2 {
        sqlx::query("select app.privacy_reapply()")
            .execute(&w.db.admin)
            .await
            .unwrap();
        for (table, cond) in [
            ("app.notify_prefs", "user_id = $1"),
            ("app.notify_profiles", "user_id = $1"),
            ("app.notifications", "user_id = $1"),
        ] {
            let n: i64 = sqlx::query_scalar(&format!("select count(*) from {table} where {cond}"))
                .bind(ravi)
                .fetch_one(&w.db.admin)
                .await
                .unwrap();
            assert_eq!(n, 0, "{table} came back after the reapply");
        }
        let leaks = notification_leaks(&w.db.admin).await;
        assert!(leaks.is_empty(), "still there: {leaks:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// XSEC-4: an erasure takes out the person's own name and contacts, and nothing else
// ---------------------------------------------------------------------------------------------

/// Text and links that hold the letters of "Ram", "Ani", "Dev", "Al", ... but not the person.
const BYSTANDERS: &str = "frame Program animation development Also Final +9198123456101 \
     https://portal.test/n/Ram/Ani/Dev/Al?t=xRam-Ani.Dev-Al \
     Ram@other.test Ani@other.test Dev.Al@other.test zz-mail10@other.test.in tok_Ram_Ani_Dev_Al_9 \
     Ramona Ram-Lal Anil";

/// One client of p1 called `name`, with a mail address, a phone, and text about them in other
/// people's notices, sends and outbox rows. Every text also holds [`BYSTANDERS`].
async fn named_client(w: &World, name: &str, n: usize) -> UserId {
    let company: Uuid =
        sqlx::query_scalar("select client_company_id from app.projects where id = $1")
            .bind(w.p1.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    let email = format!("mail{n}@other.test");
    let phone = format!("+9198123456{n:02}");
    let user =
        w.s.user(NewUser {
            side: Side::Client,
            display_name: name,
            email: Some(&email),
            phone: Some(&phone),
            google_sub: None,
            status: UserStatus::Active,
        })
        .await
        .unwrap();
    w.s.link_client(user, domain::ids::ClientCompanyId(company))
        .await
        .unwrap();
    w.s.member(w.p1, user, Some(w.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    user
}

/// The rows about the person (a fresh copy each call): a notice, a queued email with its HTML,
/// a batch, and an audit outbox row.
async fn copies_about(w: &World, user: UserId, name: &str, n: usize) {
    let html_name = domain::notify::wording::escape_html(name);
    let email = format!("mail{n}@other.test");
    let digits = format!("98123456{n:02}");
    let spaced = format!("+91 {} {}", &digits[..5], &digits[5..]);
    let text = format!(
        "{name} confirmed. {name}'s note ({name}) to {}, {spaced}, +91{digits}. {BYSTANDERS}",
        email.to_uppercase()
    );
    let outbox: Uuid = sqlx::query_scalar(
        "insert into app.notify_outbox (studio_id, source, action, project_id, actor_id, data, at) \
         values ($1, 'audit', 'plan.confirmed', $2, $3, $4, now()) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(user.as_uuid())
    .bind(json!({"note": text, "kind": name, "actor_name": name, "deep": [{"reason": text}]}))
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.notifications (studio_id, outbox_id, user_id, event, category, project_id, title, body, target, created_at) \
         values ($1, $2, $3, 'client_decision', 'client_answers', $4, $5, $6, '/projects/Ram/Ani/Dev', now())",
    )
    .bind(w.s.id.as_uuid())
    .bind(outbox)
    .bind(w.lead.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(format!("{name} confirmed the plan"))
    .bind(&text)
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.notify_sends (studio_id, outbox_id, event, user_id, channel, project_id, \
            idempotency_key, status, send_after, payload, batch_items) \
         values ($1, $2, 'client_decision', $3, 'email', $4, $5, 'queued', now(), $6, $7)",
    )
    .bind(w.s.id.as_uuid())
    .bind(outbox)
    .bind(w.lead.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(format!("k:{}", Uuid::now_v7()))
    .bind(json!({
        "title": text, "body": text, "email_subject": text, "email_text": text,
        "email_html": format!(
            "<p>{html_name} confirmed</p><a href=\"https://portal.test/n/Ram\">Ram@other.test</a> {}",
            domain::notify::wording::escape_html(&text)
        ),
        "whatsapp": {"template": "xp_Ram", "params": [name, text]},
        "first_name": "Lena",
    }))
    .bind(json!([{"key": "task:Ram", "kind": "Ram", "id": "Ram", "item": text}]))
    .execute(&w.db.admin)
    .await
    .unwrap();
}

/// Every stored string of the notification tables, decoded (no JSON escapes).
async fn notification_strings(w: &World) -> Vec<(String, String)> {
    fn walk(path: &str, v: &Value, out: &mut Vec<(String, String)>) {
        match v {
            Value::String(s) => out.push((path.to_string(), s.clone())),
            Value::Array(a) => a.iter().for_each(|x| walk(path, x, out)),
            Value::Object(o) => o.iter().for_each(|(k, x)| walk(k, x, out)),
            _ => {}
        }
    }
    let rows: Vec<Value> = sqlx::query_scalar(
        "select jsonb_build_object('data', data) from app.notify_outbox \
         union all select jsonb_build_object('title', title, 'body', body, 'target', target) from app.notifications \
         union all select jsonb_build_object('payload', payload, 'batch', batch_items) from app.notify_sends",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    let mut out = Vec::new();
    rows.iter().for_each(|r| walk("", r, &mut out));
    out
}

async fn assert_only_they_are_gone(w: &World, name: &str, n: usize) {
    const TECHNICAL: [&str; 5] = ["kind", "key", "id", "template", "target"];
    let html_name = domain::notify::wording::escape_html(name);
    let html_by = domain::notify::wording::escape_html(BYSTANDERS);
    let strings = notification_strings(w).await;
    assert!(strings.len() > 12, "the other people's rows stay");
    for (key, s) in &strings {
        if TECHNICAL.contains(&key.as_str()) {
            assert!(!s.contains("Former"), "{name}: {key} changed: {s}");
            continue;
        }
        if s.contains("frame") {
            assert!(
                s.contains(BYSTANDERS) || s.contains(&html_by),
                "{name}: {key} lost something that is not theirs: {s}"
            );
        }
        let rest = s
            .replace(BYSTANDERS, "")
            .replace(&html_by, "")
            .replace("https://portal.test/n/Ram\">Ram@other.test", "");
        for mine in [
            name.to_string(),
            html_name.clone(),
            format!("98123456{n:02}"),
            format!("98123 456{n:02}"),
        ] {
            assert!(
                !rest.contains(&mine),
                "{name}: {key} still says {mine}: {s}"
            );
        }
        assert!(
            !rest.to_lowercase().contains(&format!("mail{n}@other.test")),
            "{name}: {key}: {s}"
        );
    }
    assert!(
        strings
            .iter()
            .any(|(k, s)| k == "title" && s == "Former client member confirmed the plan"),
        "{name}: {strings:?}"
    );
}

const NAMES: [&str; 11] = [
    "Ram",
    "Ani",
    "Dev",
    "Al",
    "D'Ani",
    "Kit \"Ani\" O'Brien",
    "José Ñandú",
    "प्रिया",
    "Ram & Co <x>",
    "Ravi (R.) \\ Rao*",
    "Zoë",
];

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasure_replaces_whole_names_and_contacts_only(pool: PgPool) {
    let w = world(pool).await;
    for (n, name) in NAMES.iter().enumerate() {
        let user = named_client(&w, name, n + 10).await;
        copies_about(&w, user, name, n + 10).await;
        let i = EraseInput {
            user,
            confirm_name: name.to_string(),
            reason: "Asked by email".into(),
            redact: vec![],
        };
        assert_eq!(
            erase_as(&w, w.admin, i).await.unwrap(),
            EraseOutcome::Erased { redacted: 0 },
            "{name}"
        );
        assert_only_they_are_gone(&w, name, n + 10).await;
        for t in ["notify_sends", "notifications", "notify_outbox"] {
            sqlx::query(&format!("delete from app.{t}"))
                .execute(&w.db.admin)
                .await
                .unwrap();
        }
    }
}

/// Erase, restore an older dump (the values and the copies are back), reapply, twice.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reapply_replaces_whole_names_and_contacts_only(pool: PgPool) {
    let w = world(pool).await;
    for (n, name) in NAMES.iter().enumerate() {
        let user = named_client(&w, name, n + 10).await;
        copies_about(&w, user, name, n + 10).await;
        let mut tx = w.db.app.begin().await.unwrap();
        db::tx::set_local_user(&mut tx, w.admin).await.unwrap();
        let i = EraseInput {
            user,
            confirm_name: name.to_string(),
            reason: "Asked by email".into(),
            redact: vec![],
        };
        erase(&mut tx, w.admin, &i, t0()).await.unwrap();
        tx.rollback().await.unwrap();
        // The ledger restore.sh carries over the restore.
        sqlx::query(
            "insert into app.privacy_requests (studio_id, kind, subject_user, record_ids, at, by_user, reason) \
             values ($1, 'erasure', $2, '{}', $3, $4, 'Asked by email')",
        )
        .bind(w.s.id.as_uuid())
        .bind(user.as_uuid())
        .bind(t0())
        .bind(w.admin.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
        for _ in 0..2 {
            sqlx::query("select app.privacy_reapply()")
                .execute(&w.db.admin)
                .await
                .unwrap();
            assert_only_they_are_gone(&w, name, n + 10).await;
        }
        for t in ["notify_sends", "notifications", "notify_outbox"] {
            sqlx::query(&format!("delete from app.{t}"))
                .execute(&w.db.admin)
                .await
                .unwrap();
        }
    }
}

/// The replacement is longer than the name: text near the column limits is clipped, not refused.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasure_survives_text_at_the_column_limits(pool: PgPool) {
    let w = world(pool).await;
    let user = named_client(&w, "Ram", 10).await;
    for (title, body) in [
        ("Ram ".repeat(125), "Ram ".repeat(1000)),
        (
            format!("{}Ram", "x ".repeat(248)),
            format!("{} Ram", "é".repeat(3996)),
        ),
    ] {
        sqlx::query(
            "insert into app.notifications (studio_id, user_id, event, category, project_id, title, body, created_at) \
             values ($1, $2, 'client_decision', 'client_answers', $3, $4, $5, now())",
        )
        .bind(w.s.id.as_uuid())
        .bind(w.lead.as_uuid())
        .bind(w.p1.as_uuid())
        .bind(title)
        .bind(body)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    let i = EraseInput {
        user,
        confirm_name: "Ram".into(),
        reason: "Asked by email".into(),
        redact: vec![],
    };
    assert_eq!(
        erase_as(&w, w.admin, i).await.unwrap(),
        EraseOutcome::Erased { redacted: 0 }
    );
    let (left, longest, longest_body): (i64, i32, i32) = sqlx::query_as(
        "select count(*) filter (where title ~ 'Ram' or body ~ 'Ram'), max(char_length(title)), \
                max(char_length(body)) from app.notifications",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!((left, longest, longest_body), (0, 500, 4000));
}

/// A one-word name is common: it is taken out only of rows linked to the person, and never out
/// of somebody else's longer name or a project's name. Contacts are theirs alone: anywhere.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasure_leaves_other_people_and_projects_alone(pool: PgPool) {
    let w = world(pool).await;
    let user = named_client(&w, "Ram", 10).await;
    w.s.staff("Ram Kumar", "ram.kumar@xperie.nz", w.roles.artist)
        .await
        .unwrap();
    sqlx::query("update app.projects set name = 'Ram Mandir film' where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    for (p, title) in [
        (w.p1, "Ram Mandir film: Ram Kumar answered Ram"),
        (w.p2, "Ram confirmed the plan, mail10@other.test"),
    ] {
        sqlx::query(
            "insert into app.notifications (studio_id, user_id, event, category, project_id, title, created_at) \
             values ($1, $2, 'client_decision', 'client_answers', $3, $4, now())",
        )
        .bind(w.s.id.as_uuid())
        .bind(w.lead.as_uuid())
        .bind(p.as_uuid())
        .bind(title)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    let i = EraseInput {
        user,
        confirm_name: "Ram".into(),
        reason: "Asked by email".into(),
        redact: vec![],
    };
    erase_as(&w, w.admin, i).await.unwrap();
    let titles: Vec<String> =
        // Byte order: the cluster's own collation would put "Ram c…" and "Ram M…" either way.
        sqlx::query_scalar("select title from app.notifications order by title collate \"C\"")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        titles,
        [
            "Ram Mandir film: Ram Kumar answered Former client member",
            "Ram confirmed the plan, [erased]",
        ]
    );
}

// ---------------------------------------------------------------------------------------------
// XSEC-4 leftovers: other letter case, national phone forms. NEW-1: a big studio
// ---------------------------------------------------------------------------------------------

/// Erasing "Ram" also takes out "RAM" and "ram" as words (not "program"), and the phone number
/// in the forms people write it, with or without the country code.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasure_covers_other_letter_case_and_national_phone_forms(pool: PgPool) {
    let w = world(pool).await;
    let company: Uuid =
        sqlx::query_scalar("select client_company_id from app.projects where id = $1")
            .bind(w.p1.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    let user =
        w.s.user(NewUser {
            side: Side::Client,
            display_name: "Ram",
            email: Some("ram@other.test"),
            phone: Some("+14155550123"),
            google_sub: None,
            status: UserStatus::Active,
        })
        .await
        .unwrap();
    w.s.link_client(user, domain::ids::ClientCompanyId(company))
        .await
        .unwrap();
    w.s.member(w.p1, user, Some(w.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let phones = [
        "+14155550123",
        "+1 415 555 0123",
        "1-415-555-0123",
        "415-555-0123",
        "(415) 555-0123",
        "415.555.0123",
        "4155550123",
    ];
    let text = format!(
        "RAM confirmed. ram said ok, Ram too, RAM's note. Call {}. program and Programs stay. \
         Not theirs: 415-555-0199 and +14155550124.",
        phones.join(" or ")
    );
    sqlx::query(
        "insert into app.notifications (studio_id, user_id, event, category, project_id, title, body, created_at) \
         values ($1, $2, 'client_decision', 'client_answers', $3, 'RAM confirmed', $4, now())",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.lead.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(&text)
    .execute(&w.db.admin)
    .await
    .unwrap();
    let i = EraseInput {
        user,
        confirm_name: "Ram".into(),
        reason: "Asked by email".into(),
        redact: vec![],
    };
    assert_eq!(
        erase_as(&w, w.admin, i).await.unwrap(),
        EraseOutcome::Erased { redacted: 0 }
    );
    let (title, body): (String, String) =
        sqlx::query_as("select title, body from app.notifications")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(title, "Former client member confirmed");
    // "program" and "Programs" keep their letters; no other "ram" is left.
    assert!(
        !body.to_lowercase().replace("program", "").contains("ram"),
        "{body}"
    );
    assert!(
        !body.contains("555 0123") && !body.contains("555-0123") && !body.contains("5550123"),
        "{body}"
    );
    assert!(body.contains("program and Programs stay"), "{body}");
    assert!(
        body.contains("415-555-0199") && body.contains("+14155550124"),
        "other people's numbers stay: {body}"
    );
}

/// NEW-1: erasing a person in a studio with about 100 000 notices and 3 000 queued messages
/// finishes well inside the 20 second statement limit (here: ten), also for a name without
/// ASCII letters, which no cheap letter probe can pre-filter.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasure_in_a_busy_studio_stays_inside_the_time_limit(pool: PgPool) {
    let w = world(pool).await;
    let user = named_client(&w, "राम शर्मा", 10).await;
    sqlx::query(
        "insert into app.notify_outbox (studio_id, source, action, project_id, data, at, status) \
         select $1, 'audit', 'plan.confirmed', case when g % 2 = 0 then $2 end, \
                jsonb_build_object('title', 'Lobby film: plan confirmed ' || g, \
                    'by', case when g % 20 = 0 then 'राम शर्मा (mail10@other.test)' else 'someone' end), \
                now(), 'done' \
         from generate_series(1, 100000) g",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.notifications (studio_id, outbox_id, user_id, event, category, project_id, title, body, created_at) \
         select $1, o.id, $3, 'plan_confirmed', 'reviews', o.project_id, \
                'Lobby film: V' || o.n || ' ready for review', \
                case when o.n % 20 = 0 then 'राम शर्मा confirmed the plan, call +91 98123 45610 or mail10@other.test' \
                     else 'Please review the new version of the lobby film and send your notes by Friday ' || o.n end, \
                now() \
         from (select id, project_id, row_number() over () n from app.notify_outbox) o",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, send_after, payload) \
         select $1, 'client_decision', $2, 'email', 'k:perf:' || g, 'queued', now(), \
                jsonb_build_object('email_text', case when g % 2 = 0 then 'राम शर्मा confirmed (mail10@other.test)' \
                                                      else 'Plan confirmed for the lobby film' end) \
         from generate_series(1, 3000) g",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let i = EraseInput {
        user,
        confirm_name: "राम शर्मा".into(),
        reason: "Asked by email".into(),
        redact: vec![],
    };
    let started = std::time::Instant::now();
    let out = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query("set local statement_timeout = '10s'")
            .execute(&mut *c)
            .await?;
        erase(c, w.admin, &i, t0()).await
    })
    .await
    .expect("the erasure is not rolled back by the statement timeout");
    eprintln!("erasure of a busy studio took {:?}", started.elapsed());
    assert_eq!(out, EraseOutcome::Erased { redacted: 0 });
    let left: i64 = sqlx::query_scalar(
        "select count(*) from app.notifications where body like '%राम%' or body like '%mail10@%'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

/// Where the reason of a hand-over is kept.
async fn reason_copies(w: &World, text: &str) -> Vec<String> {
    sqlx::query_scalar(
        "select 'audit' from app.audit_events where data::text like '%' || $1 || '%' \
         union all select 'assignment' from app.comment_assignments where reason like '%' || $1 || '%' \
         union all select 'outbox' from app.notify_outbox where data::text like '%' || $1 || '%' \
         union all select 'notice' from app.notifications where body like '%' || $1 || '%' \
         union all select 'send' from app.notify_sends \
                   where coalesce(payload::text, '') || batch_items::text like '%' || $1 || '%' \
         order by 1",
    )
    .bind(text)
    .fetch_all(&w.db.admin)
    .await
    .unwrap()
}

/// The reason of a hand-over goes everywhere once its actor, its old or its new holder is
/// forgotten, also after a restore; a hand-over between other people keeps its own.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasure_covers_the_reason_of_a_hand_over(pool: PgPool) {
    let w = world(pool).await;
    let ms =
        w.s.milestone(
            w.p1,
            1,
            "Look",
            domain::planning::MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let slot = w.s.slot(ms, 0, "Hero", w.lead).await.unwrap();
    let file =
        w.s.file(db::testing::NewFile::ready(w.p1, "review", "a.png", w.lead))
            .await
            .unwrap();
    let v =
        w.s.version(db::testing::NewVersion {
            shared_as: Some(1),
            items: &[(slot, file)],
            ..db::testing::NewVersion::internal(ms, 1, w.lead)
        })
        .await
        .unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(v)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    // Three hand-overs; a different part of each is erased.
    let mut all: Vec<[UserId; 3]> = vec![];
    for n in 0..3 {
        let mut three = vec![];
        for part in ["actor", "old", "new"] {
            let name = format!("{part} Person{n}");
            let mail = format!("{part}{n}@xperie.nz");
            three.push(w.s.staff(&name, &mail, w.roles.artist).await.unwrap());
        }
        let [actor, old, new] = [three[0], three[1], three[2]];
        let c =
            w.s.comment(db::testing::NewComment::draft(item, w.ravi))
                .await
                .unwrap();
        let text = format!("Because{n} of home");
        let at = t0() + chrono::Duration::minutes(n);
        sqlx::query(
            "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, \
             assigned_by, assigned_at, passed_from, handed_over_at, reason) \
             values ($1, $2, $3, $4, $5, $6, $7, $6, $8)",
        )
        .bind(c)
        .bind(w.s.id.as_uuid())
        .bind(w.p1.as_uuid())
        .bind(new.as_uuid())
        .bind(actor.as_uuid())
        .bind(at)
        .bind(old.as_uuid())
        .bind(&text)
        .execute(&w.db.admin)
        .await
        .unwrap();
        // The trigger writes the outbox row.
        let audit: i64 = sqlx::query_scalar(
            "insert into app.audit_events (studio_id, actor_user_id, action, target_type, \
             target_id, data, at) values ($1, $2, 'comments.handed_over', 'comment', $3, $4, $5) \
             returning id",
        )
        .bind(w.s.id.as_uuid())
        .bind(actor.as_uuid())
        .bind(c)
        .bind(
            json!({ "project": w.p1, "comments": [c], "before": { "assignees": [old] },
                      "after": { "assignee": new }, "reason": text }),
        )
        .bind(at)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
        // What was said to the Lead; and to somebody else whose message holds it (their batch).
        for (event, category) in [("handed_over", "feedback"), ("assigned_to_you", "my_work")] {
            sqlx::query(
                "insert into app.notifications (studio_id, user_id, event, category, project_id, \
                 title, body, created_at) values ($1, $2, $3, $4, $5, 'Passed on', $6, $7)",
            )
            .bind(w.s.id.as_uuid())
            .bind(w.lead.as_uuid())
            .bind(event)
            .bind(category)
            .bind(w.p1.as_uuid())
            .bind(format!("“{text}”"))
            .bind(at)
            .execute(&w.db.admin)
            .await
            .unwrap();
        }
        sqlx::query(
            "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, \
             status, send_after, payload, batch_items) \
             values ($1, 'assigned_to_you', $2, 'email', $3, 'queued', now(), $4, $5)",
        )
        .bind(w.s.id.as_uuid())
        .bind(w.lead.as_uuid())
        .bind(format!("k{n}"))
        .bind(json!({ "body": text }))
        .bind(json!([{ "key": "comment:x", "hand_over": audit.to_string(), "note": text }]))
        .execute(&w.db.admin)
        .await
        .unwrap();
        all.push([actor, old, new]);
    }
    let everywhere = ["assignment", "audit", "notice", "notice", "outbox", "send"];
    for n in 0..3 {
        assert_eq!(reason_copies(&w, &format!("Because{n} ")).await, everywhere);
    }
    // The export names what the person wrote.
    let out = with_user(&w.db.app, w.admin, async |c| {
        export_person(c, all[0][0]).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(out["hand_over_reasons"][0]["text"], "Because0 of home");
    assert_eq!(out["hand_over_reasons"].as_array().unwrap().len(), 1);

    for (n, part) in ["actor", "old", "new"].iter().enumerate() {
        let i = EraseInput {
            user: all[n][n],
            confirm_name: format!("{part} Person{n}"),
            reason: "Asked by email".into(),
            redact: vec![],
        };
        assert_eq!(
            erase_as(&w, w.admin, i).await.unwrap(),
            EraseOutcome::Erased { redacted: 0 }
        );
        for m in 0..3 {
            let left = reason_copies(&w, &format!("Because{m} ")).await;
            if m <= n {
                assert!(left.is_empty(), "{part} {m}: {left:?}");
            } else {
                assert_eq!(left, everywhere, "{part} {m}");
            }
        }
    }
    assert_eq!(
        reason_copies(&w, REDACTED).await.len(),
        3 * 4 + 2,
        "said to be removed; the new holder's assignment went with them"
    );

    // A restore brings the first one back; replaying the ledger takes it out again.
    sqlx::raw_sql(
        "update app.audit_events set data = jsonb_set(data, '{reason}', '\"Because0 of home\"') \
           where action = 'comments.handed_over' and data ->> 'reason' is not null; \
         update app.notifications set body = 'Because0 of home' where event = 'handed_over'; \
         update app.comment_assignments set reason = 'Because0 of home';",
    )
    .execute(&w.db.admin)
    .await
    .unwrap();
    assert!(!reason_copies(&w, "Because0 ").await.is_empty());
    sqlx::query("select app.privacy_reapply()")
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(reason_copies(&w, "Because0 ").await, Vec::<String>::new());
}
