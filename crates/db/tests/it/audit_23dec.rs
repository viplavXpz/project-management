//! The studio fixes of the 23 Dec 2026 audit in the database (0142): guests hold a freelancer's
//! rights (D2), only a project's lead shares on it (D1), and client contacts and company details
//! stay with those who may see them (D14).

use chrono::NaiveDate;
use db::roles::{GUEST_CAPS, LEAD_CAPS, seed_builtin_roles};
use db::testing::{MemberStatus, TestDb};
use db::tx::with_user;
use domain::ids::{ProjectId, UserId};
use sqlx::PgPool;
use uuid::Uuid;

async fn has_cap(db: &TestDb, user: UserId, project: ProjectId, cap: &str) -> bool {
    with_user(&db.app, user, async |c| {
        sqlx::query_scalar("select app.current_user_has_project_cap($1, $2)")
            .bind(project.as_uuid())
            .bind(cap)
            .fetch_one(c)
            .await
    })
    .await
    .unwrap()
}

async fn count(db: &TestDb, user: UserId, sql: &str) -> i64 {
    with_user(&db.app, user, async |c| {
        sqlx::query_scalar(sql).fetch_one(c).await
    })
    .await
    .unwrap()
}

/// The guest list in SQL is the guest list in Rust: the freelancer's, less brief files (round 6,
/// 6.6).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn guest_caps_are_the_freelancers(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let mut sql: Vec<String> = sqlx::query_scalar("select unnest(app.guest_caps())")
        .fetch_all(&db.admin)
        .await
        .unwrap();
    sql.sort();
    let mut rust: Vec<String> = GUEST_CAPS.iter().map(|c| c.key().to_string()).collect();
    rust.sort();
    assert_eq!(sql, rust);
    assert!(!sql.contains(&"brief.upload".to_string()));
}

/// The Lead's powers in SQL are the Lead's powers in Rust (B16, round 5; B19, round 6).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_caps_are_the_same_in_sql_and_rust(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let mut sql: Vec<String> = sqlx::query_scalar("select unnest(app.lead_caps())")
        .fetch_all(&db.admin)
        .await
        .unwrap();
    sql.sort();
    let mut rust: Vec<String> = LEAD_CAPS.iter().map(|c| c.key().to_string()).collect();
    rust.sort();
    assert_eq!(sql, rust);
    for b19 in [
        "date_change.request",
        "studio_note.post",
        "watermark.manage",
    ] {
        assert!(sql.contains(&b19.to_string()), "{b19}");
    }
}

/// D1 and D2: an artist holds `version.share` on the project they created or are the contact of,
/// not on a colleague's; a guest holds a freelancer's rights only; a Lead Artist is not narrowed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_a_projects_lead_shares_and_guests_hold_a_freelancers_rights(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", roles.lead)
        .await
        .unwrap();
    let maker = s
        .staff("Arun Artist", "arun@xperie.nz", roles.artist)
        .await
        .unwrap();
    let other = s
        .staff("Omar Artist", "omar@xperie.nz", roles.artist)
        .await
        .unwrap();
    let guest = s
        .staff("Gita Guest", "gita@xperie.nz", roles.artist)
        .await
        .unwrap();
    let company = s.client_company("Brightleaf").await.unwrap();
    let p = s.project(company, "BRI-1", "Lumen film").await.unwrap();
    sqlx::query("update app.projects set created_by = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(maker.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    s.assign(p, maker).await.unwrap();
    s.assign(p, other).await.unwrap();
    sqlx::query(
        "insert into app.project_members (project_id, user_id, studio_id, role_id, status, guest) \
         values ($1, $2, $3, null, 'active', true)",
    )
    .bind(p.as_uuid())
    .bind(guest.as_uuid())
    .bind(s.id.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();

    assert!(has_cap(&db, maker, p, "version.share").await, "the creator");
    assert!(
        !has_cap(&db, other, p, "version.share").await,
        "a colleague"
    );
    // B16: the other Lead powers follow; the day-to-day work stays.
    assert!(
        !has_cap(&db, other, p, "client.invite").await,
        "a colleague"
    );
    assert!(has_cap(&db, maker, p, "client.invite").await, "the creator");
    assert!(
        has_cap(&db, other, p, "task.assign").await,
        "the rest stays"
    );
    assert!(
        has_cap(&db, lead, p, "version.share").await,
        "a Lead Artist"
    );
    assert!(has_cap(&db, guest, p, "version.upload").await);
    assert!(has_cap(&db, guest, p, "comment.create").await);
    for cap in [
        "version.share",
        "client.invite",
        "project.archive",
        "client_decision.record",
        "people.view_client_contacts",
    ] {
        assert!(!has_cap(&db, guest, p, cap).await, "a guest: {cap}");
    }
    // The contact leads too.
    sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(other.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    assert!(has_cap(&db, other, p, "version.share").await, "the contact");

    // The loaders say the same.
    for (user, project_share) in [(maker, true), (guest, false), (lead, true)] {
        let principal = with_user(&db.app, user, async |c| {
            db::principal_loader::load_principal(
                c,
                user,
                &domain::clock::FixedClock::new(chrono::Utc::now()),
            )
            .await
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            domain::can::can(&principal, domain::capability::Cap::VersionShare, Some(p)),
            project_share,
            "{user:?}"
        );
    }
}

/// D14: a freelancer reads the client people and the company of their own projects only, never
/// the studio's other clients; an artist (who makes projects and sees client contacts) reads all.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_contacts_and_companies_stay_with_who_may_see_them(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let artist = s
        .staff("Arun Artist", "arun@xperie.nz", roles.artist)
        .await
        .unwrap();
    let ends = NaiveDate::from_ymd_opt(2099, 1, 1).unwrap();
    let free = s
        .freelancer("Fay Free", "fay@freelance.com", roles.freelancer, ends)
        .await
        .unwrap();
    let mine = s.client_company("Brightleaf").await.unwrap();
    let theirs = s.client_company("Kestrel").await.unwrap();
    let p = s.project(mine, "BRI-1", "Lumen film").await.unwrap();
    let q = s.project(theirs, "KES-1", "Hero film").await.unwrap();
    let riya = s.client(mine, "Riya", "riya@brightleaf.com").await.unwrap();
    let kai = s.client(theirs, "Kai", "kai@kestrel.com").await.unwrap();
    s.member(p, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.member(q, kai, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.assign(p, free).await.unwrap();
    s.assign(q, artist).await.unwrap();

    let clients = "select count(*) from app.users where side = 'client'";
    let companies = "select count(*) from app.companies";
    assert_eq!(count(&db, free, clients).await, 1, "only Riya");
    assert_eq!(count(&db, free, companies).await, 1, "only Brightleaf");
    let seen: Option<Uuid> = with_user(&db.app, free, async |c| {
        sqlx::query_scalar("select id from app.users where id = $1")
            .bind(kai.as_uuid())
            .fetch_optional(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(seen, None, "another client's person is absent");
    // The freelancer still reads their own project with its company.
    assert_eq!(
        count(
            &db,
            free,
            "select count(*) from app.projects p join app.companies c on c.id = p.client_company_id"
        )
        .await,
        1
    );
    assert_eq!(count(&db, artist, clients).await, 2);
    assert_eq!(count(&db, artist, companies).await, 2);
}

/// Round 2 (0145): Lena (Lead Artist), Arun who created the project, Omar a colleague on it and
/// Gita on it only as a guest. The project's artists share their own drafts.
struct Round2 {
    db: TestDb,
    s: db::testing::StudioFixture,
    lena: UserId,
    arun: UserId,
    omar: UserId,
    gita: UserId,
    p: ProjectId,
}

async fn round2(pool: PgPool) -> Round2 {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lena = s
        .staff("Lena Lead", "lena@xperie.nz", roles.lead)
        .await
        .unwrap();
    let arun = s
        .staff("Arun Artist", "arun@xperie.nz", roles.artist)
        .await
        .unwrap();
    let omar = s
        .staff("Omar Artist", "omar@xperie.nz", roles.artist)
        .await
        .unwrap();
    let gita = s
        .staff("Gita Guest", "gita@xperie.nz", roles.artist)
        .await
        .unwrap();
    let company = s.client_company("Brightleaf").await.unwrap();
    let p = s.project(company, "BRI-1", "Lumen film").await.unwrap();
    sqlx::query("update app.projects set created_by = $2, contact_user_id = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(arun.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    s.assign(p, arun).await.unwrap();
    s.assign(p, omar).await.unwrap();
    sqlx::query(
        "insert into app.project_members (project_id, user_id, studio_id, role_id, status, guest) \
         values ($1, $2, $3, null, 'active', true)",
    )
    .bind(p.as_uuid())
    .bind(gita.as_uuid())
    .bind(s.id.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    Round2 {
        db,
        s,
        lena,
        arun,
        omar,
        gita,
        p,
    }
}

/// A ready review draft made by `by` on a new review milestone of the project.
async fn draft(w: &Round2, by: UserId, position: i32) -> Uuid {
    use db::testing::{NewFile, NewVersion};
    use domain::planning::MilestoneKind;
    let day = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
    let m =
        w.s.milestone(
            w.p,
            position,
            &format!("Look {position}"),
            MilestoneKind::Review,
            day,
            day,
        )
        .await
        .unwrap();
    let slot = w.s.slot(m, 1, "Shot", by).await.unwrap();
    let file =
        w.s.file(NewFile::ready(w.p, "review", "shot.mp4", by))
            .await
            .unwrap();
    w.s.version(NewVersion {
        items: &[(slot, file)],
        ..NewVersion::internal(m, 1, by)
    })
    .await
    .unwrap()
}

async fn set_contact(w: &Round2, by: UserId, to: UserId) -> Result<(), sqlx::Error> {
    with_user(&w.db.app, by, async |c| {
        sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
            .bind(w.p.as_uuid())
            .bind(to.as_uuid())
            .execute(c)
            .await
            .map(|_| ())
    })
    .await
}

/// 3.1: the database refuses a contact change by anyone but the project's Lead (its creator, its
/// contact, an Admin or a Lead Artist), as the API does.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_a_lead_changes_the_contact_in_the_database(pool: PgPool) {
    let w = round2(pool).await;
    for who in [w.omar, w.gita] {
        let err = set_contact(&w, who, who).await.unwrap_err();
        let code = err
            .as_database_error()
            .and_then(|e| e.code())
            .map(|c| c.to_string());
        assert_eq!(code.as_deref(), Some("42501"), "{who:?}: {err}");
    }
    // The creator hands it to a Lead Artist, who may change it again.
    set_contact(&w, w.arun, w.lena).await.unwrap();
    set_contact(&w, w.lena, w.arun).await.unwrap();
}

/// B3 and 3.5: a guest never shares, not even a draft they made; a colleague shares their own
/// draft, so it is not the Lead's row; a guest's draft is.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guest_never_shares_and_a_colleagues_draft_is_not_the_leads(pool: PgPool) {
    let w = round2(pool).await;
    let omars = draft(&w, w.omar, 1).await;
    let gitas = draft(&w, w.gita, 2).await;
    let aruns = draft(&w, w.arun, 3).await;
    let may = async |user: UserId, version: Uuid| -> bool {
        with_user(&w.db.app, w.lena, async |c| {
            sqlx::query_scalar("select app.artist_may_share($1, $2)")
                .bind(version)
                .bind(user.as_uuid())
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };
    assert!(may(w.omar, omars).await, "the colleague who made it");
    assert!(!may(w.gita, gitas).await, "B3: a guest, even their own");
    let leads: Vec<Uuid> = with_user(&w.db.app, w.lena, async |c| {
        sqlx::query_scalar("select app.not_for_artists($1)")
            .bind(vec![omars, gitas, aruns])
            .fetch_all(c)
            .await
    })
    .await
    .unwrap();
    let mut want = vec![gitas, aruns];
    want.sort();
    let mut got = leads;
    got.sort();
    assert_eq!(
        got, want,
        "Omar shares his own; Gita's and the creator's are the Lead's"
    );
}

fn sqlstate(err: &sqlx::Error) -> Option<String> {
    err.as_database_error()
        .and_then(|e| e.code())
        .map(|c| c.to_string())
}

/// Round 6 (6.4): 0142's narrowing of the "own jobs only" and "no brief files" policies holds a
/// staff guest in the database itself, not only in the API. Gita (an artist on the project only
/// as a guest) cannot add a draft to a milestone she has no work on, add a brief file, or change
/// or remove the items of a draft she has no work on, though she reads them; Omar (a full member)
/// passes the same row rules.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_staff_guest_is_held_by_the_database_too(pool: PgPool) {
    let w = round2(pool).await;
    let aruns = draft(&w, w.arun, 1).await;
    let m: Uuid = sqlx::query_scalar("select milestone_id from app.versions where id = $1")
        .bind(aruns)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let add_draft = async |who: UserId| {
        with_user(&w.db.app, who, async |c| {
            sqlx::query(
                "insert into app.versions (studio_id, project_id, milestone_id, kind, number, created_by) \
                 select studio_id, project_id, id, 'review', 9, $2 from app.milestones where id = $1",
            )
            .bind(m)
            .bind(who.as_uuid())
            .execute(c)
            .await
            .map(|r| r.rows_affected())
        })
        .await
    };
    let add_brief = async |who: UserId| {
        let id = Uuid::now_v7();
        let key = format!("s/{}/p/{}/f/{id}/original", w.s.id.as_uuid(), w.p.as_uuid());
        with_user(&w.db.app, who, async |c| {
            sqlx::query(
                "insert into app.files (id, studio_id, project_id, purpose, media_kind, \
                 source_format, original_name, content_type, size_bytes, object_key, uploaded_by) \
                 values ($1, $2, $3, 'brief', 'document', 'pdf', 'x.pdf', 'application/pdf', 10, \
                 $4, $5)",
            )
            .bind(id)
            .bind(w.s.id.as_uuid())
            .bind(w.p.as_uuid())
            .bind(&key)
            .bind(who.as_uuid())
            .execute(c)
            .await
            .map(|r| r.rows_affected())
        })
        .await
    };
    let items = async |who: UserId, sql: &str| -> u64 {
        with_user(&w.db.app, who, async |c| {
            sqlx::query(sql)
                .bind(aruns)
                .execute(c)
                .await
                .map(|r| r.rows_affected())
        })
        .await
        .unwrap()
    };

    let err = add_draft(w.gita).await.unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("42501"),
        "a guest's draft: {err}"
    );
    let err = add_brief(w.gita).await.unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("42501"),
        "a guest's brief: {err}"
    );
    let seen: i64 = count_with(&w, w.gita, aruns).await;
    assert!(seen > 0, "she reads the draft's items");
    assert_eq!(
        items(
            w.gita,
            "update app.version_items set position = position where version_id = $1"
        )
        .await,
        0,
        "a guest changes no item of a draft she has no work on"
    );
    assert_eq!(
        items(
            w.gita,
            "delete from app.version_items where version_id = $1"
        )
        .await,
        0,
        "a guest removes no item of a draft she has no work on"
    );
    assert_eq!(count_with(&w, w.gita, aruns).await, seen, "nothing changed");

    // A full member passes the same row rules.
    match add_draft(w.omar).await {
        Ok(n) => assert_eq!(n, 1),
        Err(e) => assert_ne!(sqlstate(&e).as_deref(), Some("42501"), "{e}"),
    }
    assert_eq!(add_brief(w.omar).await.unwrap(), 1, "a full member's brief");
}

async fn count_with(w: &Round2, who: UserId, version: Uuid) -> i64 {
    with_user(&w.db.app, who, async |c| {
        sqlx::query_scalar("select count(*) from app.version_items where version_id = $1")
            .bind(version)
            .fetch_one(c)
            .await
    })
    .await
    .unwrap()
}

/// Round 6 (6.1, owner B16): only the project's Lead takes a colleague off it, also when the
/// colleague's last assignment goes. Omar (an artist assigned to Arun's project, who may assign
/// its tasks) is not its Lead: `app.release_or_keep_unassigned` releases nobody else for him, and
/// a direct write cannot end another's membership; he may still release himself. Arun (its
/// creator) and Lena (a Lead Artist) lead it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_the_lead_releases_a_colleague_when_their_last_assignment_goes(pool: PgPool) {
    let w = round2(pool).await;
    let artist: Uuid = sqlx::query_scalar(
        "select id from app.roles where studio_id = $1 and builtin_key = 'artist'",
    )
    .bind(w.s.id.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    let carl =
        w.s.staff(
            "Carl Colleague",
            "carl@xperie.nz",
            domain::ids::RoleId(artist),
        )
        .await
        .unwrap();
    w.s.assign(w.p, carl).await.unwrap();
    let leads = async |who: UserId| -> bool {
        with_user(&w.db.app, who, async |c| {
            sqlx::query_scalar("select app.current_user_leads_project($1)")
                .bind(w.p.as_uuid())
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };
    assert!(leads(w.arun).await, "the creator");
    assert!(leads(w.lena).await, "a Lead Artist");
    assert!(!leads(w.omar).await, "an assigned artist");
    assert!(!leads(w.gita).await, "a guest");

    let release = async |who: UserId, people: Vec<Uuid>| -> Vec<(Uuid, bool)> {
        with_user(&w.db.app, who, async |c| {
            sqlx::query_as("select person, kept from app.release_or_keep_unassigned($1, $2, now())")
                .bind(w.p.as_uuid())
                .bind(people)
                .fetch_all(c)
                .await
        })
        .await
        .unwrap()
    };
    let active = async |user: UserId| -> bool {
        sqlx::query_scalar(
            "select exists (select 1 from app.project_members \
                            where project_id = $1 and user_id = $2 and status = 'active')",
        )
        .bind(w.p.as_uuid())
        .bind(user.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
    };

    // Omar releases nobody else, through the definer or by a direct write.
    assert!(release(w.omar, vec![carl.as_uuid()]).await.is_empty());
    assert!(active(carl).await, "Carl stays");
    let err = with_user(&w.db.app, w.omar, async |c| {
        sqlx::query(
            "update app.project_members set status = 'removed' \
             where project_id = $1 and user_id = $2",
        )
        .bind(w.p.as_uuid())
        .bind(carl.as_uuid())
        .execute(c)
        .await
    })
    .await
    .unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{err}");
    assert!(active(carl).await, "Carl still stays");

    // He may release himself, and the Lead may release Carl.
    assert_eq!(
        release(w.omar, vec![w.omar.as_uuid(), carl.as_uuid()]).await,
        vec![(w.omar.as_uuid(), false)]
    );
    assert!(!active(w.omar).await, "Omar released himself");
    assert_eq!(
        release(w.arun, vec![carl.as_uuid()]).await,
        vec![(carl.as_uuid(), false)]
    );
    assert!(!active(carl).await, "the creator released Carl");
}
