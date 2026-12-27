//! UX redesign S2: `GET /api/home/studio`, `GET /api/projects/{id}/overview`, settling a client
//! delay, what clients read about lateness, and the client project page's new keys. On the
//! small client-home world (`db::testing_client_home`), a `FixedClock` at Tue 2026-12-01 14:30 IST.

use axum::http::{Method, StatusCode};
use chrono::{Duration, NaiveDate, TimeZone};
use db::testing::{
    MemberStatus, NewComment, NewFile, NewInvitation, NewUser, NewVersion, UserStatus,
};
use db::testing_client_home::{SmallWorld, small};
use domain::clock::Clock;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::{MilestoneKind, today_ist};
use domain::principal::Side;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

struct World {
    h: Harness,
    w: SmallWorld,
    lena: String,
    riya: String,
    asha_s: String,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let w = small(&h.studio, &h.db.app, h.clock.now()).await.unwrap();
    World {
        lena: h.session_for(w.lena).await,
        riya: h.session_for(w.riya).await,
        asha_s: h.session_for(asha).await,
        w,
        h,
    }
}

impl World {
    async fn call(
        &self,
        method: Method,
        uri: &str,
        session: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let res = self.h.call(method, uri, Some(session), body).await;
        (res.status(), body_json(res).await)
    }

    async fn get(&self, uri: &str, session: &str) -> Value {
        let (status, body) = self.call(Method::GET, uri, session, None).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
        body
    }

    async fn home(&self) -> Value {
        self.get("/api/home/studio", &self.lena).await
    }

    async fn overview(&self, p: ProjectId) -> Value {
        self.get(&format!("/api/projects/{p}/overview"), &self.lena)
            .await
    }

    /// The "needs you" rows of one kind.
    async fn needs(&self, kind: &str) -> Vec<Value> {
        of_kind(&self.home().await["needs_you"], kind)
    }

    async fn sql(&self, sql: &str, id: Uuid) {
        sqlx::query(sql)
            .bind(id)
            .execute(&self.h.db.admin)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    async fn milestone(&self, p: ProjectId, name: &str) -> MilestoneId {
        let id: Uuid =
            sqlx::query_scalar("select id from app.milestones where project_id = $1 and name = $2")
                .bind(p.as_uuid())
                .bind(name)
                .fetch_one(&self.h.db.admin)
                .await
                .unwrap();
        MilestoneId(id)
    }

    async fn item_of(&self, version: Uuid) -> Uuid {
        sqlx::query_scalar("select id from app.version_items where version_id = $1 limit 1")
            .bind(version)
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap()
    }

    /// An internal version of one file in `status`.
    async fn version(&self, p: ProjectId, m: MilestoneId, number: i32, kind: &str) -> Uuid {
        let s = &self.h.studio;
        let slot = s
            .slot(m, 10 + number, &format!("New {kind} {number}"), self.w.lena)
            .await
            .unwrap();
        let purpose = if kind == "final" { "final" } else { "review" };
        let file = s
            .file(NewFile::ready(p, purpose, "new.mp4", self.w.lena))
            .await
            .unwrap();
        s.version(NewVersion {
            kind,
            items: &[(slot, file)],
            ..NewVersion::internal(m, number, self.w.lena)
        })
        .await
        .unwrap()
    }
}

fn of_kind(list: &Value, kind: &str) -> Vec<Value> {
    list.as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == kind)
        .cloned()
        .collect()
}

fn kinds(list: &Value) -> Vec<(String, String)> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["kind"].as_str().unwrap().to_string(),
                i["project_name"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect()
}

fn pair(kind: &str, project: &str) -> (String, String) {
    (kind.into(), project.into())
}

// ---------------------------------------------------------------------------------------------
// The three groups
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn home_lists_things_not_turns(pool: PgPool) {
    let w = world(pool).await;
    let home = w.home().await;
    assert_eq!(home["today"], "2026-12-01");
    assert_eq!(
        kinds(&home["needs_you"]),
        // Beta's two agreed days passed; only the look review is still open. UX 10.5: client
        // reviews starting within a week with nobody on them are rows too, by their start.
        vec![
            pair("nobody_on_it", "Beta"),
            pair("late_work", "Beta"),
            pair("unassigned_feedback", "Beta"),
            pair("nobody_on_it", "Epsilon"),
            pair("nobody_on_it", "Alpha"),
            pair("nobody_on_it", "Gamma"),
        ]
    );
    for row in of_kind(&home["needs_you"], "nobody_on_it") {
        assert_eq!(row["actions"], json!(["assign_people"]), "{row}");
        assert!(row["milestone_name"].is_string(), "{row}");
    }
    // Due first; one project's rows of a day keep the client's own order.
    assert_eq!(
        kinds(&home["waiting"]),
        vec![
            pair("decide_date_change", "Alpha"),
            pair("confirm_plan", "Alpha"),
            pair("confirm_plan", "Gamma"),
            pair("review", "Alpha"),
            pair("review", "Epsilon"),
        ],
        "{home}"
    );
    let running: Vec<&str> = home["running"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(running.len(), 4, "Delta is archived: {running:?}");

    // The known fault: Alpha is "the client's turn", and feedback for another of its milestones
    // has just arrived. Both are said.
    let modelling = w.milestone(w.w.alpha, "Extra review").await;
    let v = w.version(w.w.alpha, modelling, 1, "review").await;
    w.sql(
        "update app.versions set visibility = 'shared', ever_shared = true, client_number = 1, \
         shared_at = now(), shared_by = created_by where id = $1",
        v,
    )
    .await;
    let round = w.h.studio.round(v, 1, w.w.riya, false, None).await.unwrap();
    let item = w.item_of(v).await;
    let mut sent = Vec::new();
    for n in 1..=2 {
        sent.push(
            w.h.studio
                .comment(NewComment::sent(item, w.w.riya, round, n))
                .await
                .unwrap(),
        );
    }
    let alpha = w
        .get(&format!("/api/projects/{}", w.w.alpha), &w.lena)
        .await;
    assert_eq!(alpha["turn"], "client");
    let home = w.home().await;
    let mine: Vec<Value> = of_kind(&home["needs_you"], "unassigned_feedback")
        .into_iter()
        .filter(|i| i["project_name"] == "Alpha")
        .collect();
    assert_eq!(mine.len(), 1, "one row per version: {home}");
    assert_eq!(mine[0]["comment_ids"], json!(sent));
    assert_eq!(mine[0]["actions"], json!(["assign_comments"]));
    assert_eq!(mine[0]["version_id"], json!(v));
    assert_eq!(mine[0]["milestone_name"], "Extra review");
    assert_eq!(mine[0]["client_company_name"], "Kestrel Films");
    assert_eq!(
        kinds(&home["waiting"])
            .iter()
            .filter(|(_, p)| p == "Alpha")
            .count(),
        3
    );

    // Assigned: the row goes, comment by comment.
    for (n, c) in sent.iter().enumerate() {
        let (status, body) = w
            .call(
                Method::PUT,
                &format!("/api/projects/{}/comments/{c}/assignee", w.w.alpha),
                &w.lena,
                Some(json!({ "user_id": w.w.lena })),
            )
            .await;
        assert!(status.is_success(), "{status} {body}");
        let left: usize = w
            .needs("unassigned_feedback")
            .await
            .iter()
            .filter(|i| i["project_name"] == "Alpha")
            .map(|i| i["comment_ids"].as_array().unwrap().len())
            .sum();
        assert_eq!(left, 1 - n);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_extra_round_waits_for_a_yes_before_its_comments_are_work(pool: PgPool) {
    let w = world(pool).await;
    let v = w.w.alpha_version.as_uuid();
    let s = &w.h.studio;
    let round = s.round(v, 1, w.w.riya, true, None).await.unwrap();
    s.comment(NewComment::sent(
        w.w.alpha_item.as_uuid(),
        w.w.riya,
        round,
        1,
    ))
    .await
    .unwrap();
    let request = s.extra_request(round, w.w.riya).await.unwrap();
    let extra = w.needs("extra_round").await;
    assert_eq!(extra.len(), 1);
    assert_eq!(extra[0]["request_id"], json!(request));
    assert_eq!(extra[0]["round_number"], 1);
    assert_eq!(extra[0]["actions"], json!(["decide_extra_round"]));
    let alpha_work = async || {
        w.needs("unassigned_feedback")
            .await
            .iter()
            .filter(|i| i["project_name"] == "Alpha")
            .count()
    };
    assert_eq!(alpha_work().await, 0, "not work yet");
    w.sql(
        "update app.approval_requests set status = 'approved', decided_by = requested_by, \
         decided_at = now() where id = $1",
        request,
    )
    .await;
    assert!(w.needs("extra_round").await.is_empty());
    assert_eq!(alpha_work().await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_version_is_ready_to_share_once_its_own_files_are(pool: PgPool) {
    let w = world(pool).await;
    let m = w.milestone(w.w.gamma, "Layout review").await;
    let v = w.version(w.w.gamma, m, 1, "review").await;
    let row = w.needs("version_ready_to_share").await;
    assert_eq!(row.len(), 1);
    assert_eq!(row[0]["version_id"], json!(v));
    assert_eq!(row[0]["version_number"], 1);
    assert_eq!(row[0]["actions"], json!(["share_version"]));
    assert_eq!(row[0]["due_on"], "2026-12-07");
    assert!(row[0].get("client_number").is_none());
    assert!(row[0].get("taken_back").is_none());

    // Still processing: not yet.
    w.sql(
        "update app.files f set status = 'processing' from app.version_items vi \
         where vi.file_id = f.id and vi.version_id = $1",
        v,
    )
    .await;
    assert!(w.needs("version_ready_to_share").await.is_empty());
    w.sql(
        "update app.files f set status = 'ready' from app.version_items vi \
         where vi.file_id = f.id and vi.version_id = $1",
        v,
    )
    .await;

    // A file is still on its way to it, from another browser: not offered (critique M2).
    let upload = format!("/api/projects/{}/uploads", w.w.gamma);
    let (status, begun) = w
        .call(
            Method::POST,
            &upload,
            &w.lena,
            Some(json!({ "purpose": "review", "filename": "b.mp4", "size": 10, "version_id": v, "slot_name": "Second" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{begun}");
    assert!(w.needs("version_ready_to_share").await.is_empty());
    let cancel = format!("/api/uploads/{}", begun["upload_id"].as_str().unwrap());
    w.call(Method::DELETE, &cancel, &w.lena, None).await;
    assert_eq!(w.needs("version_ready_to_share").await.len(), 1);

    // Shared: it waits on the client now.
    let share = format!("/api/projects/{}/versions/{v}/share", w.w.gamma);
    let (status, body) = w.h.share(&share, &w.lena).await;
    assert!(status.is_success(), "{status} {body}");
    assert!(w.needs("version_ready_to_share").await.is_empty());

    // "New version from V1" with nothing changed yet is not a version to share.
    let (status, made) = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions", w.w.gamma),
            &w.lena,
            Some(json!({ "milestone_id": m, "kind": "review", "copy_items_from": v })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert!(w.needs("version_ready_to_share").await.is_empty(), "{made}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn finals_are_offered_once_the_final_review_is_approved(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let delivery = w.milestone(w.w.epsilon, "Final delivery").await;
    let fin = w.version(w.w.epsilon, delivery, 1, "final").await;
    assert!(
        w.needs("version_ready_to_share").await.is_empty(),
        "the layout review is still with the client"
    );
    let item = w.item_of(w.w.epsilon_version.as_uuid()).await;
    s.approval(item, w.w.riya, None, None).await.unwrap();
    let layout = w.milestone(w.w.epsilon, "Layout review").await;
    s.finish_review_if_complete(layout).await.unwrap();
    let row = w.needs("version_ready_to_share").await;
    assert_eq!(row.len(), 1);
    assert_eq!(row[0]["version_id"], json!(fin));
    assert_eq!(row[0]["actions"], json!(["release_final"]));

    // Released: delivered, so the project is offered for archiving and nothing else.
    let (status, body) = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{fin}/release", w.w.epsilon),
            &w.lena,
            None,
        )
        .await;
    assert!(status.is_success(), "{status} {body}");
    let home = w.home().await;
    let eps: Vec<(String, String)> = kinds(&home["needs_you"])
        .into_iter()
        .filter(|(_, p)| p == "Epsilon")
        .collect();
    assert_eq!(eps, vec![pair("delivered_archive", "Epsilon")]);
    let last = home["running"].as_array().unwrap().last().unwrap();
    assert_eq!(
        (&last["name"], &last["stage"]),
        (&json!("Epsilon"), &json!("delivered"))
    );
    let (status, _) = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/archive", w.w.epsilon),
            &w.lena,
            None,
        )
        .await;
    assert!(status.is_success());
    assert!(w.needs("delivered_archive").await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_plan_not_sent_says_how_many_dates_are_missing(pool: PgPool) {
    let w = world(pool).await;
    assert!(w.needs("plan_not_sent").await.is_empty());
    let s = &w.h.studio;
    let company: Uuid =
        sqlx::query_scalar("select client_company_id from app.projects where id = $1")
            .bind(w.w.alpha.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    let p = s
        .project(domain::ids::ClientCompanyId(company), "CH-9", "Zeta")
        .await
        .unwrap();
    let m = s
        .milestone(p, 0, "Final delivery", MilestoneKind::Delivery, d(9), d(10))
        .await
        .unwrap();
    w.sql(
        "update app.milestones set dates_placeholder = true where id = $1",
        m.as_uuid(),
    )
    .await;
    let row = w.needs("plan_not_sent").await;
    assert_eq!(row.len(), 1);
    assert_eq!(row[0]["project_name"], "Zeta");
    assert_eq!(row[0]["dates_to_set"], 1);
    assert_eq!(row[0]["plan_update"], false);
    assert_eq!(row[0]["actions"], json!(["send_plan"]));
    assert!(row[0]["since_on"].is_string());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_question_about_the_plan_needs_the_lead_until_answered(pool: PgPool) {
    let w = world(pool).await;
    let base = format!("/api/projects/{}/plan", w.w.alpha);
    assert!(w.needs("plan_question").await.is_empty());
    let (status, body) = w
        .call(
            Method::POST,
            &format!("{base}/question"),
            &w.riya,
            Some(json!({"text": "We are away on the 4th"})),
        )
        .await;
    assert!(status.is_success(), "{status} {body}");
    let row = w.needs("plan_question").await;
    assert_eq!(row.len(), 1);
    assert_eq!(row[0]["project_name"], "Alpha");
    assert_eq!(row[0]["asked_by_name"], "Riya");
    assert_eq!(row[0]["question"], "We are away on the 4th");
    assert_eq!(row[0]["actions"], json!(["answer_plan_question"]));
    let id = row[0]["question_id"].as_str().unwrap();
    assert_eq!(
        of_kind(&w.overview(w.w.alpha).await["needs_you"], "plan_question").len(),
        1
    );
    let (status, _) = w
        .call(
            Method::POST,
            &format!("{base}/questions/{id}/answered"),
            &w.lena,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(w.needs("plan_question").await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_invited_client_who_alone_can_answer_is_named(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let invite = async |name: &str, role, project: ProjectId| -> (UserId, Uuid) {
        let email = format!("{}@kestrel.com", name.to_lowercase());
        let u = s
            .user(NewUser {
                side: Side::Client,
                display_name: name,
                email: Some(&email),
                phone: None,
                google_sub: None,
                status: UserStatus::Invited,
            })
            .await
            .unwrap();
        s.member(project, u, Some(role), MemberStatus::Invited)
            .await
            .unwrap();
        let i = s
            .invitation(NewInvitation {
                side: Side::Client,
                identifier: &email,
                user_id: u,
                role_id: role,
                project_id: Some(project),
                invited_by: w.w.lena,
                expires_at: w.h.clock.now() + Duration::days(7),
            })
            .await
            .unwrap();
        (u, i.as_uuid())
    };
    // Riya can answer on Alpha: a colleague who has not signed in holds nothing up.
    invite("Kim", w.w.roles.client_lead, w.w.alpha).await;
    // Gamma has only a plan to confirm, which a reviewer cannot.
    invite("Noor", w.w.roles.client_reviewer, w.w.gamma).await;
    assert!(w.needs("client_not_signed_in").await.is_empty());
    let (maya, inv) = invite("Maya", w.w.roles.client_lead, w.w.gamma).await;
    let row = w.needs("client_not_signed_in").await;
    assert_eq!(row.len(), 1);
    assert_eq!(row[0]["project_name"], "Gamma");
    let people = row[0]["invited"].as_array().unwrap();
    assert_eq!(people.len(), 1, "{people:?}");
    assert_eq!(people[0]["name"], "Maya");
    assert_eq!(people[0]["user_id"], json!(maya));
    assert_eq!(people[0]["invitation_id"], json!(inv));
    assert_eq!(people[0]["expired"], false);
    assert_eq!(
        row[0]["actions"],
        json!(["copy_message", "resend_invitation"])
    );
    assert!(!row[0].to_string().contains("@kestrel"), "no addresses");
    // Final review S7: the invitation went out again today (with the plan): that is the day, and
    // the plan waits for her, not for nobody.
    sqlx::query("update app.invitations set created_at = $1 where id = $2")
        .bind(w.h.clock.now() - Duration::days(2))
        .bind(inv)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let today = json!(today_ist(w.h.clock.now()));
    let row = w.needs("client_not_signed_in").await;
    assert_eq!(row[0]["since_on"], today);
    assert_eq!(row[0]["invited"][0]["invited_on"], today);
    let waiting = async || -> Value {
        let home = w.home().await;
        of_kind(&home["waiting"], "confirm_plan")
            .into_iter()
            .find(|i| i["project_name"] == "Gamma")
            .unwrap()
            .clone()
    };
    let plan = waiting().await;
    assert_eq!(plan["client_can_answer"], false);
    assert_eq!(plan["waiting_for"], json!(["Maya"]), "not Noor, who cannot");
    // She signed in.
    s.set_member_status(w.w.gamma, maya, MemberStatus::Active)
        .await
        .unwrap();
    s.set_user_status(maya, UserStatus::Active).await.unwrap();
    assert!(waiting().await["waiting_for"].is_null());
    assert!(w.needs("client_not_signed_in").await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_double_booking_names_the_person_and_the_work(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let arjun = s
        .staff("Arjun", "arjun@xperie.nz", w.h.roles.artist)
        .await
        .unwrap();
    for (p, name) in [(w.w.alpha, "Modelling"), (w.w.beta, "Final delivery")] {
        s.assign(p, arjun).await.unwrap();
        let m = w.milestone(p, name).await;
        s.task(m, 0, "Lighting pass", d(7), d(9), Some(arjun))
            .await
            .unwrap();
    }
    let row = w.needs("double_booking").await;
    assert_eq!(row.len(), 1);
    assert_eq!(row[0]["person_name"], "Arjun");
    assert_eq!(
        (&row[0]["from"], &row[0]["to"]),
        (&json!("2026-12-07"), &json!("2026-12-09"))
    );
    assert_eq!(row[0]["booked"].as_array().unwrap().len(), 2);
    assert!(row[0].get("project_id").is_none());
    // On the page of a project it touches, and on no other.
    let now = |o: Value| of_kind(&o["needs_you"], "double_booking").len();
    assert_eq!(now(w.overview(w.w.alpha).await), 1);
    assert_eq!(now(w.overview(w.w.gamma).await), 0);

    // An artist on both projects: nothing to act on, the projects they are on and no others.
    let arjun_s = w.h.session_for(arjun).await;
    let his = w.get("/api/home/studio", &arjun_s).await;
    assert_eq!(his["needs_you"], json!([]));
    let names: Vec<&str> = his["running"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"Alpha") && names.contains(&"Beta"));
    for i in his["waiting"].as_array().unwrap() {
        assert_eq!(i["project_name"], "Alpha");
        assert!(
            !i["actions"]
                .as_array()
                .unwrap()
                .contains(&json!("record_answer")),
            "{i}"
        );
    }
}

/// Critique S10 and owner answer 5: late work is in "Needs you", with whether the client has been
/// told why; the Lead's sentence is the studio note, and the client reads it with "Late".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn late_work_asks_for_the_sentence_the_client_reads(pool: PgPool) {
    let w = world(pool).await;
    let note = format!("/api/projects/{}/note", w.w.beta);
    let post = async |body: &str| {
        let (status, answer) = w
            .call(Method::PUT, &note, &w.lena, Some(json!({ "body": body })))
            .await;
        assert!(status.is_success(), "{status} {answer}");
    };
    let client =
        async || w.get(&format!("/api/projects/{}", w.w.beta), &w.riya).await["late"].clone();
    let row = w.needs("late_work").await;
    assert_eq!(row.len(), 1);
    assert_eq!(row[0]["milestone_name"], "Look review");
    assert_eq!(row[0]["due_on"], "2026-11-25");
    assert_eq!(row[0]["overdue_days"], 6);
    assert_eq!(row[0]["client_told"], false);
    assert_eq!(row[0]["client_number"], 1);
    assert_eq!(row[0]["actions"], json!(["write_reason", "ask_new_date"]));
    assert_eq!(client().await["reason"], Value::Null);

    post("The label artwork reached us late.").await;
    let row = w.needs("late_work").await;
    assert_eq!(row[0]["client_told"], true);
    assert_eq!(
        row[0]["client_reason"],
        "The label artwork reached us late."
    );
    assert_eq!(row[0]["actions"], json!(["ask_new_date"]));
    assert_eq!(
        client().await["reason"],
        "The label artwork reached us late."
    );

    // A note from before the date was missed is about something else.
    sqlx::query("update app.studio_notes set posted_at = '2026-11-20 09:00+00'")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(w.needs("late_work").await[0]["client_told"], false);
    assert_eq!(client().await["reason"], Value::Null);
}

/// Critique S12: one row per person and period, however many things overlap.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn forty_overlapping_milestones_are_one_row(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let arjun = s
        .staff("Arjun", "arjun@xperie.nz", w.h.roles.artist)
        .await
        .unwrap();
    s.assign(w.w.alpha, arjun).await.unwrap();
    for n in 0..40 {
        let m = s
            .milestone(
                w.w.alpha,
                100 + n,
                &format!("Work {n}"),
                MilestoneKind::Internal,
                d(7) + Duration::days(i64::from(n % 5)),
                d(18) + Duration::days(i64::from(n % 3)),
            )
            .await
            .unwrap();
        sqlx::query(
            "insert into app.milestone_assignees (studio_id, project_id, milestone_id, user_id) \
             values ($1, $2, $3, $4)",
        )
        .bind(s.id.as_uuid())
        .bind(w.w.alpha.as_uuid())
        .bind(m.as_uuid())
        .bind(arjun.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    }
    let started = std::time::Instant::now();
    let rows = w.needs("double_booking").await;
    let took = started.elapsed();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["booked_count"], 40);
    assert_eq!(rows[0]["booked"].as_array().unwrap().len(), 5);
    assert_eq!(
        (&rows[0]["from"], &rows[0]["to"]),
        (&json!("2026-12-07"), &json!("2026-12-19")),
        "one period"
    );
    assert!(
        rows[0].to_string().len() < 2_000,
        "{}",
        rows[0].to_string().len()
    );
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
}

// ---------------------------------------------------------------------------------------------
// Client delays
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_late_answer_stays_until_somebody_decides(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let delivery = w.milestone(w.w.beta, "Final delivery").await;
    let look = w.milestone(w.w.beta, "Look review").await;
    let flag = async |source: &str| -> Uuid {
        sqlx::query_scalar(
            "insert into app.client_delay_flags (studio_id, project_id, milestone_id, expected_on, \
             arrived_on, note, source, flagged_by, created_at) \
             values ($1, $2, $3, '2026-11-25', '2026-11-27', 'late', $4, \
                     case when $4 = 'manual' then $5 end, now()) returning id",
        )
        .bind(s.id.as_uuid())
        .bind(w.w.beta.as_uuid())
        .bind(look.as_uuid())
        .bind(source)
        .bind(w.w.lena.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
    };
    flag("manual").await;
    assert!(
        w.needs("client_late").await.is_empty(),
        "a flag a person wrote was their decision"
    );
    let first = flag("auto").await;
    let row = w.needs("client_late").await;
    assert_eq!(row.len(), 1);
    assert_eq!(row[0]["flag_id"], json!(first));
    assert_eq!(row[0]["due_on"], "2026-11-25");
    assert_eq!(row[0]["arrived_on"], "2026-11-27");
    assert_eq!(row[0]["overdue_days"], 2);
    assert_eq!(
        row[0]["actions"],
        json!(["ask_new_date", "settle_delay"]),
        "{row:?}"
    );
    // The next agreed date that is still ahead: the look review itself (25 Nov agreed), since it
    // is not done.
    assert_eq!(row[0]["new_date"]["milestone_name"], "Look review");
    assert_eq!(
        row[0]["new_date"]["suggested_date"], "2026-12-02",
        "25 Nov + 2 has passed"
    );
    // 0127: on a review version the project page suggests the move: the row leads there.
    let version: Uuid = sqlx::query_scalar(
        "select id from app.versions where milestone_id = $1 and deleted_at is null limit 1",
    )
    .bind(look.as_uuid())
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    let on_version = async |v: Option<Uuid>| {
        sqlx::query("update app.client_delay_flags set version_id = $2 where id = $1")
            .bind(first)
            .bind(v)
            .execute(&w.h.db.admin)
            .await
            .unwrap();
    };
    on_version(Some(version)).await;
    let row = w.needs("client_late").await;
    assert_eq!(
        row[0]["actions"],
        json!(["move_dates", "settle_delay"]),
        "{row:?}"
    );
    on_version(None).await;
    let uri = format!("/api/projects/{}/delay-flags", w.w.beta);

    // Who may not ask for a date may not settle either; a client never finds the route.
    let dev = s
        .staff("Arjun", "arjun@xperie.nz", w.h.roles.artist)
        .await
        .unwrap();
    s.assign(w.w.beta, dev).await.unwrap();
    let dev_s = w.h.session_for(dev).await;
    for who in [&dev_s, &w.riya] {
        let (status, _) = w
            .call(Method::POST, &format!("{uri}/{first}/settle"), who, None)
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, _) = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/delay-flags/{first}/settle", w.w.alpha),
            &w.lena,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another project's flag");

    for _ in 0..2 {
        let (status, _) = w
            .call(
                Method::POST,
                &format!("{uri}/{first}/settle"),
                &w.lena,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    assert!(w.needs("client_late").await.is_empty());
    let audited: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'delay_flag.settled'",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(audited, 1);
    // The evidence stays, and says so.
    let flags = w.get(&uri, &w.lena).await;
    assert_eq!(flags.as_array().unwrap().len(), 2);
    assert_eq!(
        flags
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f.get("settled_at").is_some())
            .count(),
        1
    );

    // Asking the client for another date settles the next one by itself.
    flag("auto").await;
    assert_eq!(w.needs("client_late").await.len(), 1);
    sqlx::query(
        "insert into app.date_change_requests (studio_id, project_id, milestone_id, from_date, \
         to_date, reason, requested_by, requested_at) \
         select $1, $2, $3, agreed_date, agreed_date + 2, 'late feedback', $4, now() \
         from app.milestones where id = $3",
    )
    .bind(s.id.as_uuid())
    .bind(w.w.beta.as_uuid())
    .bind(delivery.as_uuid())
    .bind(w.w.lena.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    assert!(w.needs("client_late").await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_silent_client_offers_the_record_and_a_new_date(pool: PgPool) {
    let w = world(pool).await;
    w.h.studio
        .set_feedback_due(w.w.epsilon_version.as_uuid(), d(1) - Duration::days(4))
        .await
        .unwrap();
    let home = w.home().await;
    let eps = of_kind(&home["waiting"], "review")
        .into_iter()
        .find(|i| i["project_name"] == "Epsilon")
        .unwrap();
    assert_eq!(eps["overdue_days"], 4);
    assert_eq!(
        eps["client_can_answer"], false,
        "a reviewer, client lead only"
    );
    let actions = eps["actions"].as_array().unwrap();
    assert_eq!(actions[0], "record_answer");
    assert!(actions.contains(&json!("copy_message")));
    assert_eq!(home["waiting"][0]["project_name"], "Epsilon", "due first");
    assert!(actions.contains(&json!("move_dates")), "{eps}");

    // 0127: somebody kept the dates for those days: nothing is left to move, a reminder is.
    sqlx::query(
        "insert into app.date_shifts (studio_id, project_id, cause, subject_kind, subject_id, \
             due_on, days, outcome, decided_by, decided_at) \
         values ($1, $2, 'client_late', 'version', $3, $4, 4, 'kept', $5, now())",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(w.w.epsilon.as_uuid())
    .bind(w.w.epsilon_version.as_uuid())
    .bind(d(1) - Duration::days(4))
    .bind(w.w.lena.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let home = w.home().await;
    let eps = of_kind(&home["waiting"], "review")
        .into_iter()
        .find(|i| i["project_name"] == "Epsilon")
        .unwrap();
    assert_eq!(eps["overdue_days"], 4);
    let actions = eps["actions"].as_array().unwrap();
    assert!(!actions.contains(&json!("move_dates")), "{eps}");
    assert!(actions.contains(&json!("copy_message")), "{eps}");
}

/// Round 3 (4.2, stu #6; audit D15): a waiting row counts the client late only once their due day
/// is over in their own time. At 09:20 IST on Tue 1 Dec a New York client is still on Mon 30 Nov,
/// their feedback day; from their midnight (10:30 IST) they are a day late.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_behind_ist_is_not_late_on_their_own_due_day(pool: PgPool) {
    let w = world(pool).await;
    let (eps, riya) = (w.w.epsilon.as_uuid(), w.w.riya.as_uuid());
    // Riya may answer on Epsilon, and works in New York.
    sqlx::query(
        "update app.project_members set role_id = $3 where project_id = $1 and user_id = $2",
    )
    .bind(eps)
    .bind(riya)
    .bind(w.h.roles.client_lead.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.notify_profiles (user_id, studio_id, time_zone, time_zone_source) \
         values ($1, $2, 'America/New_York', 'browser') on conflict (user_id) do update \
         set time_zone = excluded.time_zone",
    )
    .bind(riya)
    .bind(w.h.studio.id.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    w.h.studio
        .set_feedback_due(w.w.epsilon_version.as_uuid(), d(1) - Duration::days(1))
        .await
        .unwrap();
    let epsilon = async || {
        of_kind(&w.home().await["waiting"], "review")
            .into_iter()
            .find(|i| i["project_name"] == "Epsilon")
            .unwrap()
    };
    // Tue 1 Dec, 09:20 IST (03:50 UTC).
    let ist_0920 = chrono::Utc.with_ymd_and_hms(2026, 12, 1, 3, 50, 0).unwrap();
    w.h.clock.set(ist_0920);
    let row = epsilon().await;
    assert!(row["overdue_days"].is_null(), "{row}");
    assert_eq!(row["urgency"]["late"], 0, "{row}");
    assert_ne!(row["urgency"]["state"], "late", "{row}");
    // 10:31 IST: past their midnight.
    w.h.clock.set(ist_0920 + Duration::minutes(71));
    let row = epsilon().await;
    assert_eq!(row["overdue_days"], 1, "{row}");
    assert_eq!(row["urgency"]["state"], "late", "{row}");
}

// ---------------------------------------------------------------------------------------------
// Who sees it
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_only_and_a_preview_shows_the_persons_list(pool: PgPool) {
    let w = world(pool).await;
    let not_found = json!({"error": "not_found"});
    for uri in [
        "/api/home/studio".to_string(),
        format!("/api/projects/{}/overview", w.w.alpha),
    ] {
        assert_eq!(
            w.call(Method::GET, &uri, &w.riya, None).await,
            (StatusCode::NOT_FOUND, not_found.clone())
        );
        assert_eq!(w.h.get(&uri, None).await.status(), StatusCode::UNAUTHORIZED);
    }
    assert_eq!(
        w.call(
            Method::GET,
            &format!("/api/projects/{}/overview", ProjectId::new()),
            &w.lena,
            None
        )
        .await,
        (StatusCode::NOT_FOUND, not_found)
    );
    let own = w.home().await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.w.lena),
            Some(&w.asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let cookie = format!(
        "xp_session={}; xp_session_admin={}",
        cookie_value(&cookies, "xp_session").unwrap(),
        cookie_value(&cookies, "xp_session_admin").unwrap()
    );
    let seen = body_json(w.h.get("/api/home/studio", Some(&cookie)).await).await;
    assert_eq!(seen["needs_you"], own["needs_you"]);
    assert_eq!(seen["waiting"], own["waiting"]);
}

// ---------------------------------------------------------------------------------------------
// The project page
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn overview_is_the_home_for_one_project_and_its_milestones(pool: PgPool) {
    let w = world(pool).await;
    let home = w.home().await;
    for (p, name) in [
        (w.w.alpha, "Alpha"),
        (w.w.beta, "Beta"),
        (w.w.gamma, "Gamma"),
        (w.w.epsilon, "Epsilon"),
    ] {
        let o = w.overview(p).await;
        for group in ["needs_you", "waiting"] {
            let want: Vec<&Value> = home[group]
                .as_array()
                .unwrap()
                .iter()
                .filter(|i| i["project_name"] == name)
                .collect();
            assert_eq!(
                o[group].as_array().unwrap().iter().collect::<Vec<_>>(),
                want
            );
        }
        assert_eq!(
            o["project"],
            w.get(&format!("/api/projects/{p}"), &w.lena).await
        );
        let running = home["running"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap();
        assert_eq!(o["project"]["health"], running["health"]);
        assert_eq!(o["project"]["health_reason"], running["health_reason"]);
        assert_eq!(
            running["health"] == "on_track",
            running.get("health_reason").is_none()
        );
    }

    // Alpha: the pending move on the delivery; the review with the client; a person on Modelling.
    let s = &w.h.studio;
    let modelling = w.milestone(w.w.alpha, "Modelling").await;
    sqlx::query(
        "insert into app.milestone_assignees (studio_id, project_id, milestone_id, user_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(s.id.as_uuid())
    .bind(w.w.alpha.as_uuid())
    .bind(modelling.as_uuid())
    .bind(w.w.lena.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let o = w.overview(w.w.alpha).await;
    let m = |name: &str| {
        o["milestones"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .cloned()
            .unwrap()
    };
    assert_eq!(
        m("Modelling")["people"],
        json!([{ "user_id": w.w.lena, "name": "Lena", "whole": true }])
    );
    assert_eq!(m("Modelling")["overdue_days"], 3);
    assert!(m("Modelling").get("comments").is_none());
    let hero = m("Hero film");
    assert_eq!(hero["review"]["state"], "with_client");
    assert_eq!(
        hero["review"]["version_id"],
        json!(w.w.alpha_version.as_uuid())
    );
    assert_eq!(hero["latest_version"]["with_client"], true);
    assert_eq!(hero["latest_version"]["client_number"], 1);
    assert_eq!(
        hero["comments"],
        json!({ "open": 0, "unassigned": 0, "done": 0 }),
        "the client's two drafts are nobody's business yet"
    );
    let change = m("Final delivery")["pending_change"].clone();
    assert_eq!(change["request_id"], json!(w.w.alpha_change.as_uuid()));
    assert_eq!(change["kind"], "move");
    let beta = w.overview(w.w.beta).await;
    assert_eq!(
        beta["milestones"][0]["comments"],
        json!({ "open": 1, "unassigned": 1, "done": 0 })
    );
    // Archived: its data, and nothing to do.
    let delta = w.overview(w.w.delta).await;
    assert_eq!(delta["project"]["archived"], true);
    assert_eq!(delta["needs_you"], json!([]));
    assert_eq!(delta["waiting"], json!([]));
    assert_eq!(delta["milestones"].as_array().unwrap().len(), 2);
}

// ---------------------------------------------------------------------------------------------
// What a client reads
// ---------------------------------------------------------------------------------------------

/// Owner answer 5: a client reads "late" with the milestone and the agreed date, when an agreed
/// date was missed, and nothing else about the studio's trouble.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn at_risk_never_reaches_a_client(pool: PgPool) {
    let w = world(pool).await;
    // Alpha is at risk for the studio twice over: an internal overrun and a waiting date change.
    let studio = w
        .get(&format!("/api/projects/{}", w.w.alpha), &w.lena)
        .await;
    assert_eq!(studio["health"], "at_risk");
    assert_eq!(studio["health_reason"]["code"], "date_change_waiting");
    assert_eq!(studio["health_reason"]["milestone_name"], "Final delivery");
    // Beta's agreed look review date passed and the studio has the feedback: late for the
    // studio. UX review 11.2: the client is told only with the studio's reason, and the Lead
    // has not written one here, so the client is told nothing (and keeps the agreed dates).
    let late = Value::Null;

    // Every GET of the contract a client can call, with every id filled in from the world.
    let doc = w.get("/api/openapi.json", &w.riya).await;
    let mut read = 0;
    for (template, item) in doc["paths"].as_object().unwrap() {
        if item.get("get").is_none() || template == "/api/live" || template.contains("openapi") {
            continue;
        }
        for (p, v, m) in [
            (w.w.alpha, w.w.alpha_version, w.w.alpha_review),
            (w.w.beta, w.w.beta_with_studio, w.w.alpha_review),
        ] {
            let uri = template
                .replace("{id}", &p.to_string())
                .replace("{vid}", &v.to_string())
                .replace("{mid}", &m.to_string())
                .replace("{cid}", &Uuid::nil().to_string());
            if uri.contains('{') {
                continue;
            }
            let res = w.h.get(&uri, Some(&format!("xp_session={}", w.riya))).await;
            if res.status() != StatusCode::OK {
                continue;
            }
            let bytes = http_body_util::BodyExt::collect(res.into_body())
                .await
                .unwrap()
                .to_bytes();
            let text = String::from_utf8_lossy(&bytes).to_lowercase();
            for bad in [
                "at_risk",
                "at risk",
                "health_reason",
                "\"health\"",
                "overdue",
                "date_change_waiting",
            ] {
                assert!(!text.contains(bad), "{uri} says {bad}: {text}");
            }
            read += 1;
        }
    }
    assert!(read > 20, "only {read} responses read");

    let list = w.get("/api/projects", &w.riya).await;
    let of = |name: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .cloned()
            .unwrap()
    };
    assert!(of("Alpha").get("late").is_none(), "{list}");
    assert!(of("Beta").get("late").is_none(), "{list}");
    let one = w.get(&format!("/api/projects/{}", w.w.beta), &w.riya).await;
    assert_eq!(one["late"], late);

    // While the plan is being changed, a rename the client was not sent stays hidden.
    let look = w.milestone(w.w.beta, "Look review").await;
    w.sql(
        "update app.projects set plan_status = 'draft' where id = $1",
        w.w.beta.as_uuid(),
    )
    .await;
    w.sql(
        "update app.milestones set name = 'SECRET rename' where id = $1",
        look.as_uuid(),
    )
    .await;
    let one = w.get(&format!("/api/projects/{}", w.w.beta), &w.riya).await;
    assert_eq!(one["late"], late);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn progress_says_whose_turn_and_lists_every_step_once(pool: PgPool) {
    let w = world(pool).await;
    let progress =
        async |p: ProjectId, s: &str| w.get(&format!("/api/projects/{p}/progress"), s).await;
    let alpha = progress(w.w.alpha, &w.riya).await;
    assert_eq!(alpha["your_turn"], alpha["needs_you"][0]);
    assert_eq!(alpha["your_turn"]["kind"], "confirm_plan");
    assert!(alpha.get("files_ready").is_none());
    let row = |v: &Value, name: &str| {
        v["timeline"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .cloned()
            .unwrap()
    };
    assert_eq!(
        alpha["timeline"].as_array().unwrap().len(),
        alpha["steps"].as_array().unwrap().len()
    );
    let hero = row(&alpha, "Hero film");
    assert_eq!(hero["state"], "with_you");
    assert_eq!(
        hero["version"]["version_id"],
        json!(w.w.alpha_version.as_uuid())
    );
    assert!(row(&alpha, "Final delivery").get("version").is_none());
    assert!(
        row(&alpha, "Modelling").get("due_on").is_none(),
        "no dates of internal steps"
    );
    // A reviewer cannot confirm the plan: their turn is the review.
    let dev = w.h.session_for(w.w.dev).await;
    let devs = progress(w.w.alpha, &dev).await;
    assert_eq!(devs["needs_you"][0]["kind"], "confirm_plan");
    assert_eq!(devs["your_turn"]["kind"], "review");

    let beta = progress(w.w.beta, &w.riya).await;
    assert!(beta.get("your_turn").is_none());
    assert_eq!(row(&beta, "Look review")["state"], "with_studio");
    let approved = row(&beta, "Hero review");
    assert_eq!(approved["state"], "approved");
    assert_eq!(approved["version"]["on_behalf"]["via"], "call");
    assert!(beta.get("files_ready").is_none(), "taken back");

    // Released files: the item's name, never the file's.
    let delivery = w.milestone(w.w.beta, "Final delivery").await;
    let fin = w.version(w.w.beta, delivery, 2, "final").await;
    w.sql(
        "update app.versions set released_at = now(), released_by = created_by, client_number = 2 \
         where id = $1",
        fin,
    )
    .await;
    let beta = progress(w.w.beta, &w.riya).await;
    let files = beta["files_ready"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["name"], "New final 2");
    assert!(files[0]["file_id"].is_string());
    assert!(!beta.to_string().contains("new.mp4"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn waiting_rows_carry_the_bar_of_their_due_day(pool: PgPool) {
    let w = world(pool).await;
    let home = w.home().await;
    let rows = home["waiting"].as_array().unwrap();
    assert!(!rows.is_empty());
    for row in rows {
        let u = &row["urgency"];
        assert!(u["total"].as_u64().unwrap() >= 1, "{row}");
        assert!(
            u["day"].as_u64().unwrap() <= u["total"].as_u64().unwrap(),
            "{row}"
        );
        // Late for the client is the studio's number too: the same days as `overdue_days`
        // allow, never the other way round.
        assert_eq!(
            u["state"] == json!("late"),
            u["late"].as_u64().unwrap() > 0,
            "{row}"
        );
        if u["state"] == json!("late") {
            assert!(row["overdue_days"].as_i64().unwrap() >= 1, "{row}");
        }
    }
}
