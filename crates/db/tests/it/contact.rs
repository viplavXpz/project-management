//! Plan 6 S2: the project's client contact (`app.project_contact`, the creator default, the
//! backfill) and the studio note's `send_to_client` flag. Under the real `xp_app` login.
//! Owner override (1 Dec 2026): no WhatsApp, so the function returns a name and an email only.

use chrono::{DateTime, TimeZone, Utc};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, StudioFixture, TestDb, UserStatus};
use db::tx::with_user;
use domain::ids::{ClientCompanyId, ProjectId, UserId};
use sqlx::PgPool;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).single().unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    roles: BuiltinRoles,
    lena: UserId,
    riya: UserId,
    other_client: UserId,
    kestrel: ClientCompanyId,
    project: ProjectId,
}

/// Lead Lena; client lead Riya on Alpha; a client of another company on another project.
async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut c = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut c, s.id).await.unwrap()
    };
    let lena = s
        .staff("Lena Lead", "lena@xperie.nz", roles.lead)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let project = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    s.member(project, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let falcon = s.client_company("Falcon").await.unwrap();
    let other_client = s.client(falcon, "Omar", "omar@falcon.com").await.unwrap();
    let p2 = s.project(falcon, "FAL-1", "Beta").await.unwrap();
    s.member(
        p2,
        other_client,
        Some(roles.client_lead),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    World {
        db,
        s,
        roles,
        lena,
        riya,
        other_client,
        kestrel,
        project,
    }
}

async fn set_contact(w: &World, user: Option<UserId>) {
    sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
        .bind(w.project.as_uuid())
        .bind(user.map(|u| u.as_uuid()))
        .execute(&w.db.admin)
        .await
        .unwrap();
}

async fn contact_of(w: &World, project: ProjectId) -> Option<Uuid> {
    sqlx::query_scalar("select contact_user_id from app.projects where id = $1")
        .bind(project.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn read_as(w: &World, who: UserId) -> Option<db::contact::ContactRow> {
    with_user(&w.db.app, who, async |c| {
        db::contact::for_client(c, w.project).await
    })
    .await
    .unwrap()
}

/// The name the client reads. UX review 11.1 (migration 0101): with no eligible contact named,
/// the client sees whoever started the project, else an Admin (else any eligible studio-wide
/// person, Admins first): here that is Lena.
async fn name_read_as(w: &World, who: UserId) -> Option<String> {
    read_as(w, who).await.map(|c| c.name)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn contact_function_is_scoped(pool: PgPool) {
    let w = world(pool).await;
    set_contact(&w, Some(w.lena)).await;
    let got = read_as(&w, w.riya)
        .await
        .expect("the project's client reads it");
    assert_eq!(got.name, "Lena Lead");
    assert_eq!(got.email.as_deref(), Some("lena@xperie.nz"));
    // A client of another company reads nothing.
    assert_eq!(read_as(&w, w.other_client).await, None);
    // An unknown project is empty.
    let none = with_user(&w.db.app, w.riya, async |c| {
        db::contact::for_client(c, ProjectId(Uuid::now_v7())).await
    })
    .await
    .unwrap();
    assert_eq!(none, None);
    // The function returns exactly two columns: no id, no phone, no number.
    let cols: Vec<String> = sqlx::query_scalar(
        "select a.attname::text from pg_proc p \
         cross join lateral unnest(p.proargnames, p.proargmodes) as a(attname, mode) \
         where p.proname = 'project_contact' and a.mode = 't' order by 1",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(cols, vec!["display_name".to_string(), "email".to_string()]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivated_contact_disappears(pool: PgPool) {
    let w = world(pool).await;
    set_contact(&w, Some(w.lena)).await;
    assert!(read_as(&w, w.riya).await.is_some());
    w.s.set_user_status(w.lena, UserStatus::Deactivated)
        .await
        .unwrap();
    assert_eq!(read_as(&w, w.riya).await, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn freelancer_never_returned(pool: PgPool) {
    let w = world(pool).await;
    // A freelancer in a role that even holds studio_note.post.
    let fl =
        w.s.freelancer(
            "Fay Freelance",
            "fay@example.com",
            w.roles.lead,
            chrono::NaiveDate::from_ymd_opt(2027, 1, 31).unwrap(),
        )
        .await
        .unwrap();
    set_contact(&w, Some(fl)).await;
    // Never the freelancer: the client reads the fallback (UX review 11.1).
    assert_eq!(name_read_as(&w, w.riya).await.as_deref(), Some("Lena Lead"));
    let ok: bool = sqlx::query_scalar("select app.contact_eligible_raw($1, $2)")
        .bind(fl.as_uuid())
        .bind(w.s.id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert!(!ok);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn default_contact_is_the_creator(pool: PgPool) {
    let w = world(pool).await;
    // An artist (no studio_note.post) creating a project gives no default; a Lead does.
    let artist =
        w.s.staff("Ari Artist", "ari@xperie.nz", w.roles.artist)
            .await
            .unwrap();
    let mut made = Vec::new();
    for (who, code) in [(w.lena, "KES-2"), (artist, "KES-3")] {
        let id = Uuid::now_v7();
        // Creating needs a role that reaches every project; the Artist's insert is refused by
        // the insert policy, so this part of the test uses the owner connection with the
        // context user set, which is what the trigger reads.
        let mut tx = w.db.admin.begin().await.unwrap();
        sqlx::query("select set_config('app.user_id', $1, true)")
            .bind(who.as_uuid().to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(
            "insert into app.projects (id, studio_id, client_company_id, code, name) \
             values ($1, $2, $3, $4, $4)",
        )
        .bind(id)
        .bind(w.s.id.as_uuid())
        .bind(w.kestrel.as_uuid())
        .bind(code)
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        made.push(contact_of(&w, ProjectId(id)).await);
    }
    assert_eq!(made, vec![Some(w.lena.as_uuid()), None]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn backfill_from_audit(pool: PgPool) {
    let w = world(pool).await;
    let artist =
        w.s.staff("Ari Artist", "ari@xperie.nz", w.roles.artist)
            .await
            .unwrap();
    // Projects created "before the migration": by the Lead, by the artist, and one whose earliest
    // `project.created` entry is the artist's (the earliest entry wins).
    let mut ids = Vec::new();
    for (code, actors) in [
        ("OLD-1", vec![(w.lena, 1)]),
        ("OLD-2", vec![(artist, 1)]),
        ("OLD-3", vec![(w.lena, 5), (artist, 2)]),
    ] {
        let id = w.s.project(w.kestrel, code, code).await.unwrap();
        for (actor, hour) in actors {
            sqlx::query(
                "insert into app.audit_events \
                 (studio_id, actor_user_id, action, target_type, target_id, at) \
                 values ($1, $2, 'project.created', 'project', $3, $4)",
            )
            .bind(w.s.id.as_uuid())
            .bind(actor.as_uuid())
            .bind(id.as_uuid())
            .bind(t0() + chrono::Duration::hours(hour))
            .execute(&w.db.admin)
            .await
            .unwrap();
        }
        ids.push(id);
    }
    // Run the migration's own backfill statement (text taken from the file).
    let sql = include_str!("../../migrations/0026_client_home.sql");
    let start = sql.find("update app.projects p").unwrap();
    let end = start + sql[start..].find(";\n").unwrap() + 1;
    sqlx::query(&sql[start..end])
        .execute(&w.db.admin)
        .await
        .unwrap();
    let mut got = Vec::new();
    for id in &ids {
        got.push(contact_of(&w, *id).await);
    }
    assert_eq!(got, vec![Some(w.lena.as_uuid()), None, None]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_flag_needs_a_body_in_sql(pool: PgPool) {
    let w = world(pool).await;
    let empty = with_user(&w.db.app, w.lena, async |c| {
        db::notes::post(c, w.project, "", w.lena, t0(), true).await
    })
    .await;
    let e = empty.expect_err("an empty note cannot be flagged");
    assert_eq!(
        e.as_database_error().and_then(|d| d.constraint()),
        Some("studio_notes_send_needs_body")
    );
    let id = with_user(&w.db.app, w.lena, async |c| {
        db::notes::post(c, w.project, "Cut 2 is up", w.lena, t0(), true).await
    })
    .await
    .unwrap();
    let flag: bool =
        sqlx::query_scalar("select send_to_client from app.studio_notes where id = $1")
            .bind(id)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert!(flag);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_logins_counts_active_members_only(pool: PgPool) {
    let w = world(pool).await;
    let count = |w: &World| {
        let (db, project, lena) = (w.db.app.clone(), w.project, w.lena);
        async move {
            with_user(&db, lena, async |c| {
                db::contact::client_logins(c, project).await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(count(&w).await, 1);
    for (name, email, status, deactivate) in [
        ("Removed", "r@kestrel.com", MemberStatus::Removed, false),
        ("Invited", "i@kestrel.com", MemberStatus::Invited, false),
        ("Gone", "g@kestrel.com", MemberStatus::Active, true),
    ] {
        let u = w.s.client(w.kestrel, name, email).await.unwrap();
        w.s.member(w.project, u, Some(w.roles.client_reviewer), status)
            .await
            .unwrap();
        if deactivate {
            w.s.set_user_status(u, UserStatus::Deactivated)
                .await
                .unwrap();
        }
    }
    assert_eq!(count(&w).await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_cannot_change_the_contact(pool: PgPool) {
    let w = world(pool).await;
    let r = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
            .bind(w.project.as_uuid())
            .bind(w.lena.as_uuid())
            .execute(&mut *c)
            .await
    })
    .await;
    // Either no row is updatable for a client outside a change window, or the guard refuses;
    // in no case does the contact change.
    let _ = r;
    assert_eq!(contact_of(&w, w.project).await, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn eligibility_question_is_studio_only(pool: PgPool) {
    let w = world(pool).await;
    let ask = |who: UserId| {
        let (db, lena, studio) = (w.db.app.clone(), w.lena, w.s.id);
        async move {
            with_user(&db, who, async |c| {
                sqlx::query_scalar::<_, bool>("select app.contact_eligible($1, $2)")
                    .bind(lena.as_uuid())
                    .bind(studio.as_uuid())
                    .fetch_one(&mut *c)
                    .await
            })
            .await
            .unwrap()
        }
    };
    assert!(ask(w.lena).await, "a studio person may ask");
    assert!(!ask(w.riya).await, "a client always gets false");
    // The client cannot reach the internal form at all.
    let r = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar::<_, bool>("select app.contact_eligible_raw($1, $2)")
            .bind(w.lena.as_uuid())
            .bind(w.s.id.as_uuid())
            .fetch_one(&mut *c)
            .await
    })
    .await;
    assert!(r.is_err(), "contact_eligible_raw is not granted");
}

/// A studio role limited to assigned projects that still holds `studio_note.post`.
async fn assigned_poster(w: &World) -> UserId {
    use domain::capability::Cap;
    use domain::principal::{ProjectScope, Side};
    let role =
        w.s.role(
            Side::Studio,
            "Project lead",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView, Cap::StudioNotePost],
        )
        .await
        .unwrap();
    w.s.staff("Pia Project", "pia@xperie.nz", role)
        .await
        .unwrap()
}

/// Gate C-3 (ruling): only studio-wide roles are eligible, even for a person assigned to the
/// project whose role holds `studio_note.post`. The picker (`candidates`), the eligibility
/// question and the client's read all agree.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_studio_wide_roles_are_eligible(pool: PgPool) {
    let w = world(pool).await;
    let pia = assigned_poster(&w).await;
    w.s.assign(w.project, pia).await.unwrap();
    set_contact(&w, Some(pia)).await;
    assert_eq!(
        name_read_as(&w, w.riya).await.as_deref(),
        Some("Lena Lead"),
        "the client reads the fallback (UX review 11.1), never Pia"
    );
    let (eligible, candidates) = with_user(&w.db.app, w.lena, async |c| {
        let e: bool = sqlx::query_scalar("select app.contact_eligible($1, $2)")
            .bind(pia.as_uuid())
            .bind(w.s.id.as_uuid())
            .fetch_one(&mut *c)
            .await?;
        Ok::<_, sqlx::Error>((e, db::contact::candidates(c).await?))
    })
    .await
    .unwrap();
    assert!(!eligible);
    let ids: Vec<UserId> = candidates.iter().map(|(id, _)| *id).collect();
    assert!(!ids.contains(&pia), "{candidates:?}");
    assert!(
        ids.contains(&w.lena),
        "a Lead (studio-wide) stays a candidate"
    );
    // `set()` refuses too, even with a capability check that would pass.
    let clock = domain::clock::FixedClock::new(t0());
    let o = with_user(&w.db.app, w.lena, async |c| {
        db::contact::set(c, w.project, Some(pia), &clock, |_| true).await
    })
    .await
    .unwrap();
    assert_eq!(o, db::contact::SetOutcome::NotEligible);
}

/// Gate S-3: the contact must still reach the project (a studio-wide role, or an active
/// assignment). Asked of the internal helper directly, since with the C-3 ruling an eligible
/// contact is always studio-wide.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn contact_must_reach_the_project(pool: PgPool) {
    let w = world(pool).await;
    let pia = assigned_poster(&w).await;
    let reaches = |who: UserId| {
        let (admin, project) = (w.db.admin.clone(), w.project);
        async move {
            sqlx::query_scalar::<_, bool>("select app.contact_reaches_raw($1, $2)")
                .bind(who.as_uuid())
                .bind(project.as_uuid())
                .fetch_one(&admin)
                .await
                .unwrap()
        }
    };
    assert!(
        reaches(w.lena).await,
        "a studio-wide Lead reaches every project"
    );
    assert!(!reaches(pia).await, "not assigned");
    w.s.assign(w.project, pia).await.unwrap();
    assert!(reaches(pia).await, "assigned");
    w.s.set_member_status(w.project, pia, MemberStatus::Removed)
        .await
        .unwrap();
    assert!(!reaches(pia).await, "taken off the project");
    // A client's session cannot call it.
    let r = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar::<_, bool>("select app.contact_reaches_raw($1, $2)")
            .bind(w.lena.as_uuid())
            .bind(w.project.as_uuid())
            .fetch_one(&mut *c)
            .await
    })
    .await;
    assert!(r.is_err(), "contact_reaches_raw is not granted");
    // And the client's read: a Lead contact shows; the assigned poster, removed, never does.
    set_contact(&w, Some(w.lena)).await;
    assert!(read_as(&w, w.riya).await.is_some());
    set_contact(&w, Some(pia)).await;
    assert_eq!(
        name_read_as(&w, w.riya).await.as_deref(),
        Some("Lena Lead"),
        "the fallback (UX review 11.1)"
    );
}

/// Review of the lead page (also noted): the last fallback, "an Admin of the studio, else any
/// eligible studio-wide person" (0101), asks that person to reach the project too, as the named
/// contact and the creator must (0027's S-3 rule: the reach check stays explicit so a later change
/// to eligibility cannot reopen it). Simulated here by loosening eligibility in this test's own
/// database to any role that posts studio notes, assigned ones included.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_last_fallback_reaches_the_project_too(pool: PgPool) {
    let w = world(pool).await;
    let pia = assigned_poster(&w).await;
    sqlx::query(
        "create or replace function app.contact_eligible_raw(p_user uuid, p_studio uuid) \
         returns boolean language sql stable security definer set search_path = app, pg_temp as $$ \
             select exists (select 1 from app.users u \
                 join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id \
                 join app.role_capabilities rc on rc.role_id = m.role_id and rc.studio_id = m.studio_id \
                 where u.id = p_user and u.studio_id = p_studio and u.side = 'studio' \
                   and u.status = 'active' and not m.is_freelancer \
                   and rc.cap_key = 'studio_note.post') $$",
    )
    .execute(&w.db.admin)
    .await
    .unwrap();
    // Lena (studio-wide) is gone; Pia posts studio notes but is not on the project.
    w.s.set_user_status(w.lena, UserStatus::Deactivated)
        .await
        .unwrap();
    set_contact(&w, None).await;
    let raw: Option<Uuid> = sqlx::query_scalar("select app.contact_person_raw($1)")
        .bind(w.project.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(raw, None, "never someone who does not reach the project");
    // Once assigned, she does.
    w.s.assign(w.project, pia).await.unwrap();
    let raw: Option<Uuid> = sqlx::query_scalar("select app.contact_person_raw($1)")
        .bind(w.project.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(raw, Some(pia.as_uuid()));
}

/// Gate S-2: inside a change window a client may update project rows; the guard still refuses a
/// changed contact with 42501 and nothing changes.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn guard_refuses_a_client_inside_the_change_window(pool: PgPool) {
    let w = world(pool).await;
    set_contact(&w, Some(w.lena)).await;
    let r = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
            .execute(&mut *c)
            .await?;
        // The window is open: an ordinary update reaches the row (the guard is what stops it).
        let touched =
            sqlx::query("update app.projects set contact_user_id = contact_user_id where id = $1")
                .bind(w.project.as_uuid())
                .execute(&mut *c)
                .await?
                .rows_affected();
        assert_eq!(
            touched, 1,
            "the change window lets the client reach the row"
        );
        sqlx::query("update app.projects set contact_user_id = null where id = $1")
            .bind(w.project.as_uuid())
            .execute(&mut *c)
            .await
    })
    .await;
    let e = r.expect_err("the guard refuses");
    assert_eq!(
        e.as_database_error().and_then(|d| d.code()).as_deref(),
        Some("42501"),
        "{e}"
    );
    assert_eq!(contact_of(&w, w.project).await, Some(w.lena.as_uuid()));
}
