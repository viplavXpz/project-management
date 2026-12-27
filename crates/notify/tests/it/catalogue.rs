//! S2: one test per catalogue row. Rows are written the way the business paths write them
//! (the audit and history shapes of Plans 2-5); the notifier fans them out as `xp_notifier`.

use std::collections::BTreeSet;

use crate::common::*;
use chrono::{DateTime, Duration, Utc};
use db::testing::{MemberStatus, Recorded};
use domain::capability::Cap;
use domain::ids::{ProjectId, UserId};
use domain::notify::wording::RECORDABLE_KINDS;
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

fn ids(all: &[NoticeRow], event: &str) -> BTreeSet<Uuid> {
    all.iter()
        .filter(|n| n.2 == event)
        .map(|n| n.1)
        .collect::<BTreeSet<_>>()
}

fn set(users: &[UserId]) -> BTreeSet<Uuid> {
    users.iter().map(|u| u.as_uuid()).collect()
}

fn of_event<'a>(all: &'a [NoticeRow], user: UserId, event: &str) -> Vec<&'a NoticeRow> {
    all.iter()
        .filter(|n| n.1 == user.as_uuid() && n.2 == event)
        .collect()
}

/// History rows are stamped by the database clock; pin them to the test clock.
async fn pin_history(w: &World, at: DateTime<Utc>) {
    sqlx::query("update app.notify_outbox set at = $1 where source = 'history'")
        .bind(at)
        .execute(&w.db.admin)
        .await
        .unwrap();
}

/// Deliver everything due at `now` (a pass takes at most 20 sends).
async fn deliver_all(w: &World, now: DateTime<Utc>) {
    for _ in 0..20 {
        if deliver(w, now).await.claimed == 0 {
            return;
        }
    }
}

async fn date_request(w: &World) -> Uuid {
    sqlx::query_scalar(
        "insert into app.date_change_requests (studio_id, project_id, milestone_id, from_date, to_date, reason, requested_by, requested_at) \
         values ($1, $2, $3, $4, $5, 'The pack shots arrived late', $6, $7) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.milestone.as_uuid())
    .bind(d(12, 10))
    .bind(d(12, 14))
    .bind(w.lead.as_uuid())
    .bind(t0())
    .fetch_one(&w.db.admin)
    .await
    .unwrap()
}

async fn note_row(w: &World, body: &str, at: DateTime<Utc>) -> Uuid {
    sqlx::query_scalar(
        "insert into app.studio_notes (studio_id, project_id, body, posted_by, posted_at) \
         values ($1, $2, $3, $4, $5) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(body)
    .bind(w.lead.as_uuid())
    .bind(at)
    .fetch_one(&w.db.admin)
    .await
    .unwrap()
}

// ---------------------------------------------------------------------------------------
// Client side
// ---------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn plan_sent_to_confirmers(pool: PgPool) {
    let w = world(pool).await;
    audit(
        &w,
        w.lead,
        "plan.sent",
        "project",
        w.project.as_uuid(),
        json!({"version": 1}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    // Plan confirmers only: the viewer cannot confirm; the studio hears nothing.
    assert_eq!(ids(&all, "plan_sent"), set(&[w.riya, w.lou]));
    let n = of_event(&all, w.riya, "plan_sent")[0];
    assert_eq!(n.3, "Kestrel film: the plan is ready for you to confirm");
    // QA-10: due two working days after sending (Tue 1 Dec -> Thu 3 Dec).
    // UX review 11.6: the portal's words, and what confirming means.
    assert_eq!(
        n.4,
        "Check the dates and confirm them by Thu 3 Dec.\nOnce you confirm, we keep to these dates and ask you before changing any."
    );
    // SPEC-9: the plan on the project page.
    assert_eq!(n.5, format!("/projects/{}#plan", w.project));
    assert_eq!(all.len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn updated_plan_wording(pool: PgPool) {
    let w = world(pool).await;
    audit(
        &w,
        w.lead,
        "plan.sent",
        "project",
        w.project.as_uuid(),
        json!({"version": 2}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert_eq!(
        of_event(&all, w.riya, "plan_sent")[0].3,
        "Kestrel film: an updated plan is ready for you to confirm"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn date_change_request_to_deciders_with_reason(pool: PgPool) {
    let w = world(pool).await;
    let request = date_request(&w).await;
    audit(
        &w,
        w.lead,
        "date_change.requested",
        "date_change_request",
        request,
        json!({"project": w.project, "milestone": w.milestone, "from": "2026-12-10", "to": "2026-12-14"}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert_eq!(ids(&all, "date_change_requested"), set(&[w.riya, w.lou]));
    let n = of_event(&all, w.riya, "date_change_requested")[0];
    assert_eq!(
        n.3,
        "Kestrel film: the studio asks to move Lighting to Mon 14 Dec"
    );
    assert_eq!(
        n.4,
        // UX review 11.6: the portal's Yes or No, and what a No means.
        "It is planned for Thu 10 Dec now. Reason: \"The pack shots arrived late\". Answer Yes or No by Thu 3 Dec.\nIf you say no, Lighting stays on Thu 10 Dec."
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn extra_round_decided_both_ways(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 4, w.riya, true, None).await.unwrap();
    let request = w.s.extra_request(round, w.riya).await.unwrap();
    for (decision, reason) in [("approved", None), ("declined", Some("Out of scope"))] {
        let mut facts = json!({
            "milestone_name": "Lighting", "version_client_number": 3, "round": 4,
            "decision": decision,
        });
        if let Some(r) = reason {
            facts["reason"] = json!(r);
        }
        w.s.history_row(
            w.project,
            "extra_round_decided",
            "studio",
            Some(w.lead),
            None,
            Uuid::now_v7(),
            d(12, 1),
            facts,
        )
        .await
        .unwrap();
    }
    let _ = request;
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert_eq!(ids(&all, "extra_round_decided"), set(&[w.riya, w.lou]));
    let mine = of_event(&all, w.riya, "extra_round_decided");
    assert_eq!(mine.len(), 2);
    let titles: BTreeSet<&str> = mine.iter().map(|n| n.3.as_str()).collect();
    assert!(titles.contains("Kestrel film: your extra round on Lighting is approved"));
    assert!(titles.contains("Kestrel film: the studio declined the extra round on Lighting"));
    let declined = mine.iter().find(|n| n.3.contains("declined")).unwrap();
    assert_eq!(declined.4, "Reason: \"Out of scope\".");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn round_not_counted_to_senders(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 2, w.riya, false, None).await.unwrap();
    audit(
        &w,
        w.lead,
        "round.not_counted",
        "round",
        round,
        json!({"project": w.project, "number": 2,
               "before": {"counted": true},
               "after": {"counted": false, "reason": "Studio mistake, our call"}}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert_eq!(ids(&all, "round_not_counted"), set(&[w.riya, w.lou]));
    let n = of_event(&all, w.riya, "round_not_counted")[0];
    assert_eq!(
        n.3,
        "Kestrel film: round 2 won't count toward your 3 rounds"
    );
    // The studio's own reason is not on the client's round history, so it is not said.
    assert!(!n.4.contains("Studio mistake"), "{}", n.4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn review_reopened_to_senders(pool: PgPool) {
    let w = world(pool).await;
    w.s.history_row(
        w.project,
        "review_reopened",
        "studio",
        Some(w.lead),
        None,
        w.milestone.as_uuid(),
        d(12, 1),
        json!({"milestone_name": "Lighting", "reason": "Wrong colour grade"}),
    )
    .await
    .unwrap();
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert_eq!(ids(&all, "review_reopened"), set(&[w.riya, w.lou]));
    assert_eq!(
        of_event(&all, w.riya, "review_reopened")[0].3,
        "Kestrel film: the studio reopened the review of Lighting"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn finals_released_to_downloaders(pool: PgPool) {
    let w = world(pool).await;
    w.s.history_row(
        w.project,
        "finals_released",
        "studio",
        Some(w.lead),
        None,
        Uuid::now_v7(),
        d(12, 1),
        json!({"client_number": 1, "label": "Final 1"}),
    )
    .await
    .unwrap();
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    // Final downloaders only: the viewer cannot download.
    assert_eq!(ids(&all, "finals_released"), set(&[w.riya, w.lou]));
    let n = of_event(&all, w.riya, "finals_released")[0];
    assert_eq!(n.3, "Kestrel film: your final files are ready to download");
    // UX review 11.6: where the files are, in the portal's words.
    assert_eq!(
        n.4,
        "Final 1.\nThey are under Files in your project: press Download beside each file."
    );
    assert_eq!(n.5, format!("/projects/{}/delivery", w.project));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn finals_withdrawn_says_took_back_with_reason(pool: PgPool) {
    let w = world(pool).await;
    w.s.history_row(
        w.project,
        "finals_withdrawn",
        "studio",
        Some(w.lead),
        None,
        Uuid::now_v7(),
        d(12, 1),
        json!({"client_number": 1, "label": "Final 1", "reason": "A frame was missing"}),
    )
    .await
    .unwrap();
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert_eq!(ids(&all, "finals_withdrawn"), set(&[w.riya, w.lou]));
    let n = of_event(&all, w.riya, "finals_withdrawn")[0];
    // UX review 11.5, 11.6: "replaced", as the portal says it, and what happens next.
    assert_eq!(n.3, "Kestrel film: Final 1 was replaced");
    assert_eq!(
        n.4,
        "We took Final 1 back to replace it: A frame was missing.\nThe Files tab in your project shows the files to use; we tell you when the new ones are ready."
    );
}

/// A final without a file label is still announced, as the client sees it: "Final {number}".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn finals_without_a_label_are_called_final_n(pool: PgPool) {
    let w = world(pool).await;
    w.s.history_row(
        w.project,
        "finals_released",
        "studio",
        Some(w.lead),
        None,
        Uuid::now_v7(),
        d(12, 1),
        json!({"client_number": 2, "label": null}),
    )
    .await
    .unwrap();
    w.s.history_row(
        w.project,
        "finals_withdrawn",
        "studio",
        Some(w.lead),
        None,
        Uuid::now_v7(),
        d(12, 1),
        json!({"client_number": 2, "label": null, "reason": "A frame was missing"}),
    )
    .await
    .unwrap();
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    let released = of_event(&all, w.riya, "finals_released")[0];
    // UX review 11.5: an unlabelled set is "Final files (set 2)", as the portal says it.
    assert_eq!(
        released.4,
        "Final files (set 2).\nThey are under Files in your project: press Download beside each file."
    );
    let withdrawn = of_event(&all, w.riya, "finals_withdrawn")[0];
    assert_eq!(
        withdrawn.3,
        "Kestrel film: Final files (set 2) was replaced"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_note_only_when_marked_for_client(pool: PgPool) {
    let w = world(pool).await;
    let quiet = note_row(&w, "Internal-ish line", t0()).await;
    audit(
        &w,
        w.lead,
        "studio_note.posted",
        "project",
        w.project.as_uuid(),
        json!({"cleared": false, "send_to_client": false, "note_id": quiet}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    assert!(notices(&w).await.is_empty());

    let shown = note_row(&w, "Lighting moves to Monday", t0() + Duration::minutes(5)).await;
    audit(
        &w,
        w.lead,
        "studio_note.posted",
        "project",
        w.project.as_uuid(),
        json!({"cleared": false, "send_to_client": true, "note_id": shown}),
        mins(5),
    )
    .await;
    // A cleared note is never sent, even when the box was ticked.
    audit(
        &w,
        w.lead,
        "studio_note.posted",
        "project",
        w.project.as_uuid(),
        json!({"cleared": true, "send_to_client": true, "note_id": shown}),
        mins(6),
    )
    .await;
    fanout(&w, mins(5)).await;
    let all = notices(&w).await;
    // Every active client member, the viewer included.
    assert_eq!(ids(&all, "studio_note"), set(&[w.riya, w.lou, w.viewer]));
    let n = of_event(&all, w.viewer, "studio_note")[0];
    assert_eq!(n.3, "Kestrel film: a note from the studio");
    assert_eq!(n.4, "\"Lighting moves to Monday\"");
    assert_eq!(all.len(), 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_note_replaced_cancels_the_queued_message(pool: PgPool) {
    let w = world(pool).await;
    let first = note_row(&w, "Lighting moves to Monday", t0()).await;
    audit(
        &w,
        w.lead,
        "studio_note.posted",
        "project",
        w.project.as_uuid(),
        json!({"cleared": false, "send_to_client": true, "note_id": first}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    // The Lead posts a newer note before the first message goes.
    note_row(&w, "Never mind, Tuesday", mins(1)).await;
    deliver(&w, mins(2)).await;
    let s = sends(&w).await;
    let note_sends: Vec<_> = s
        .iter()
        .filter(|x| x.event == "studio_note" && x.skip_reason.is_none())
        .collect();
    assert!(!note_sends.is_empty());
    for x in note_sends {
        assert_eq!(x.status, "cancelled", "{x:?}");
        assert_eq!(x.cancel_reason.as_deref(), Some("note_replaced"));
    }
    // QA-4: what is no longer true leaves the bell too.
    assert_eq!(ids(&notices(&w).await, "studio_note").len(), 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_done_is_never_announced(pool: PgPool) {
    let w = world(pool).await;
    let delivery =
        w.s.milestone(
            w.project,
            1,
            "Delivery",
            MilestoneKind::Delivery,
            d(12, 11),
            d(12, 12),
        )
        .await
        .unwrap();
    let internal =
        w.s.milestone(
            w.project,
            2,
            "Prep",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 2),
        )
        .await
        .unwrap();
    // Gate ruling (S2-R3): a milestone set to Done is never announced, whatever kind.
    for (m, data) in [
        (delivery, json!({"project": w.project, "status": "done"})),
        (internal, json!({"project": w.project, "status": "done"})),
        (
            delivery,
            json!({"project": w.project, "by": "release", "after": {"status": "done"}}),
        ),
    ] {
        audit(
            &w,
            w.lead,
            "milestone.status",
            "milestone",
            m.as_uuid(),
            data,
            t0(),
        )
        .await;
    }
    fanout(&w, t0()).await;
    assert!(notices(&w).await.is_empty());
    assert!(sends(&w).await.is_empty());
}

// ---------------------------------------------------------------------------------------
// Recorded decisions
// ---------------------------------------------------------------------------------------

struct Kind {
    kind: &'static str,
    record: &'static str,
    facts: Value,
    decision: &'static str,
}

fn kinds() -> Vec<Kind> {
    vec![
        Kind {
            kind: "plan_confirmed",
            record: "plan_confirmation",
            facts: json!({"version": 1}),
            decision: "confirmation of the plan for Kestrel film",
        },
        Kind {
            kind: "date_change_approved",
            record: "date_change_decision",
            facts: json!({"milestone_name": "Lighting", "from": "2026-12-10", "to": "2026-12-14", "reason": "r", "change_kind": "move"}),
            decision: "approval of moving Lighting in Kestrel film to Mon 14 Dec",
        },
        Kind {
            kind: "date_change_declined",
            record: "date_change_decision",
            facts: json!({"milestone_name": "Lighting", "from": "2026-12-10", "to": "2026-12-14", "reason": "r", "change_kind": "move"}),
            decision: "decline of moving Lighting in Kestrel film to Mon 14 Dec",
        },
        Kind {
            kind: "feedback_sent",
            record: "round",
            facts: json!({"milestone_name": "Lighting", "version_client_number": 3, "round": 2, "comments": 9, "items_approved": 0, "extra": false}),
            decision: "round 2 of feedback on Lighting V3 in Kestrel film (9 changes)",
        },
        Kind {
            kind: "items_approved",
            record: "round",
            facts: json!({"milestone_name": "Lighting", "version_client_number": 3, "round": 2, "items_approved": 4}),
            decision: "approval of 4 files of Lighting V3 in Kestrel film",
        },
        Kind {
            kind: "version_approved",
            record: "approval",
            facts: json!({"milestone_name": "Lighting", "version_client_number": 3, "items_approved": 4}),
            decision: "approval of Lighting V3 in Kestrel film",
        },
        Kind {
            kind: "extra_round_requested",
            record: "extra_round_request",
            facts: json!({"milestone_name": "Lighting", "version_client_number": 3, "round": 4}),
            decision: "a request for an extra round on Lighting in Kestrel film",
        },
        Kind {
            kind: "changes_checked",
            record: "approval",
            facts: json!({"milestone_name": "Lighting", "version_client_number": 3, "checked": 2}),
            decision: "your check of the changes in Lighting V3 of Kestrel film",
        },
    ]
}

/// A recorded history row of `kind` (record and row share a fresh subject).
async fn recorded_row(w: &World, project: ProjectId, k: &Kind, by: UserId) -> (Uuid, Uuid) {
    let subject = Uuid::now_v7();
    let record =
        w.s.on_behalf(
            project,
            k.record,
            subject,
            "call",
            d(11, 30),
            "Riya agreed on the Monday call",
            by,
        )
        .await
        .unwrap();
    let entry =
        w.s.history_row(
            project,
            k.kind,
            "studio",
            Some(by),
            Some(record),
            subject,
            d(11, 30),
            k.facts.clone(),
        )
        .await
        .unwrap();
    (record, entry)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_for_you_every_kind(pool: PgPool) {
    let w = world(pool).await;
    for k in kinds() {
        recorded_row(&w, w.project, &k, w.lead).await;
    }
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    // The client people who could have made each decision (never the viewer), never the
    // recorder.
    assert_eq!(ids(&all, "recorded_for_you"), set(&[w.riya, w.lou]));
    let mine = of_event(&all, w.riya, "recorded_for_you");
    assert_eq!(mine.len(), kinds().len());
    for k in kinds() {
        let want = format!(
            "Added by the studio: {}, agreed on a call, Mon 30 Nov. Note from the studio: \"Riya agreed on the Monday call\". If this isn't right, reply to the studio.",
            k.decision
        );
        assert!(
            mine.iter().any(|n| n.4 == want),
            "{}: no notice says {want:?}\n{:#?}",
            k.kind,
            mine.iter().map(|n| &n.4).collect::<Vec<_>>()
        );
    }
    for n in &mine {
        // The subject names the kind of decision.
        assert!(
            kinds().iter().any(|k| n.3
                == format!(
                    "Kestrel film: {} added by the studio",
                    domain::notify::wording::kind_label(k.kind)
                )),
            "{}",
            n.3
        );
        assert!(
            n.5.starts_with(&format!("/projects/{}/history#entry-", w.project)),
            "{}",
            n.5
        );
    }
    assert!(of_event(&all, w.lead, "recorded_for_you").is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_for_you_falls_back_to_every_member_and_never_without_a_login(pool: PgPool) {
    let w = world(pool).await;
    // A project whose only client member cannot make decisions: they all hear it.
    let viewer_role =
        w.s.role(Side::Client, "Viewer 2", None, &[Cap::ProjectView])
            .await
            .unwrap();
    let only_viewers = w.s.project(w.company, "VWO", "Viewers only").await.unwrap();
    w.s.member(
        only_viewers,
        w.viewer,
        Some(viewer_role),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    // A project with no client login at all.
    let no_login = w.s.project(w.company, "NOL", "No login").await.unwrap();
    let k = &kinds()[0];
    recorded_row(&w, only_viewers, k, w.lead).await;
    recorded_row(&w, no_login, k, w.lead).await;
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    let client: Vec<&NoticeRow> = all.iter().filter(|n| n.2 == "recorded_for_you").collect();
    assert_eq!(client.len(), 1, "{client:?}");
    assert_eq!(client[0].1, w.viewer.as_uuid());
    assert_eq!(
        client[0].3,
        "Viewers only: plan confirmation added by the studio"
    );
    // The studio still hears about both (the recorder aside).
    assert_eq!(
        all.iter()
            .filter(|n| n.2 == "recorded_by_colleague" && n.1 == w.admin.as_uuid())
            .count(),
        2
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_for_you_never_names_the_recorder(pool: PgPool) {
    let w = world(pool).await;
    for k in kinds() {
        recorded_row(&w, w.project, &k, w.lead).await;
    }
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    deliver_all(&w, t0()).await;
    let mut texts: Vec<String> = notices(&w)
        .await
        .iter()
        .filter(|n| n.2 == "recorded_for_you")
        .map(|n| format!("{} {}", n.3, n.4))
        .collect();
    texts.extend(
        w.email
            .sent()
            .iter()
            .filter(|m| m.to.ends_with("@kestrel.com"))
            .flat_map(|m| {
                [
                    m.subject.clone(),
                    m.text.clone(),
                    m.html.clone().unwrap_or_default(),
                ]
            }),
    );
    texts.extend(
        w.wa.messages()
            .iter()
            .filter(|m| {
                m.to_e164.starts_with("+9198000000") && m.to_e164.ends_with("10")
                    || m.to_e164 == "+13105550100"
            })
            .flat_map(|m| m.body.clone()),
    );
    assert!(texts.len() > 10, "{}", texts.len());
    for t in &texts {
        assert!(
            !t.contains("Lena") && !t.contains("Lead") && !t.contains("recorded by"),
            "the recorder leaks: {t}"
        );
    }
}

#[test]
fn every_recordable_kind_has_a_phrase() {
    // Exhaustive on purpose: a new history kind fails to compile here until it is placed.
    use db::history::HistoryKind as K;
    fn recordable(k: K) -> bool {
        match k {
            K::PlanConfirmed
            | K::DateChangeApproved
            | K::DateChangeDeclined
            | K::FeedbackSent
            | K::ItemsApproved
            | K::VersionApproved
            | K::ExtraRoundRequested
            | K::ChangesChecked => true,
            K::FinalsReleased
            | K::FinalsWithdrawn
            | K::ExtraRoundDecided
            | K::ReviewReopened
            | K::DatesShifted
            | K::ProjectPaused
            | K::ProjectResumed => false,
        }
    }
    let all = [
        K::PlanConfirmed,
        K::DateChangeApproved,
        K::DateChangeDeclined,
        K::FinalsReleased,
        K::FinalsWithdrawn,
        K::FeedbackSent,
        K::ItemsApproved,
        K::VersionApproved,
        K::ExtraRoundRequested,
        K::ExtraRoundDecided,
        K::ReviewReopened,
        K::ChangesChecked,
        K::DatesShifted,
        K::ProjectPaused,
        K::ProjectResumed,
    ];
    for k in all {
        assert_eq!(
            RECORDABLE_KINDS.contains(&k.as_str()),
            recordable(k),
            "{}",
            k.as_str()
        );
        if recordable(k) {
            assert!(
                domain::notify::wording::decision_phrase(k.as_str(), "P", &json!({}), true)
                    .is_some(),
                "{} has no phrase",
                k.as_str()
            );
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recordable_kinds_match_the_database_check(pool: PgPool) {
    let w = world(pool).await;
    let def: String = sqlx::query_scalar(
        "select pg_get_constraintdef(oid) from pg_constraint where conname = 'project_history_honest_check'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    // `CASE WHEN (kind = ANY (ARRAY['plan_confirmed'::text, ...])) THEN ...`: the kinds before
    // THEN are the ones that can carry a record.
    let before_then = def.split("THEN").next().unwrap();
    let in_check: BTreeSet<&str> = before_then
        .split('\'')
        .enumerate()
        .filter(|(i, _)| i % 2 == 1)
        .map(|(_, s)| s)
        .collect();
    let ours: BTreeSet<&str> = RECORDABLE_KINDS.iter().copied().collect();
    assert_eq!(in_check, ours, "{def}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_by_colleague_to_other_leads_only(pool: PgPool) {
    let w = world(pool).await;
    // A second Lead: another person who can record client decisions.
    let lead_role =
        w.s.role(
            Side::Studio,
            "Lead 2",
            Some(ProjectScope::All),
            &[Cap::ProjectView, Cap::ClientDecisionRecord],
        )
        .await
        .unwrap();
    let lead2 =
        w.s.staff("Lia Lead", "lia@xperie.nz", lead_role)
            .await
            .unwrap();
    recorded_row(&w, w.project, &kinds()[0], w.lead).await;
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert_eq!(
        ids(&all, "recorded_by_colleague"),
        set(&[w.admin, lead2]),
        "the recorder is not told"
    );
    let n = of_event(&all, w.admin, "recorded_by_colleague")[0];
    assert_eq!(
        n.3,
        "Kestrel film: Lena Lead recorded confirmation of the plan for Kestrel film"
    );
    assert_eq!(
        n.4,
        "Agreed on a call, Mon 30 Nov. Note: \"Riya agreed on the Monday call\""
    );
    // The artist cannot record decisions and is not told.
    assert!(of_event(&all, w.artist, "recorded_by_colleague").is_empty());
}

/// A recorded plan confirmation writes a history row and an audit row in one transaction.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_decision_tells_leads_once(pool: PgPool) {
    let w = world(pool).await;
    let k = &kinds()[0];
    let (record, _entry) = recorded_row(&w, w.project, k, w.lead).await;
    audit(
        &w,
        w.lead,
        "plan.confirmed",
        "project",
        w.project.as_uuid(),
        json!({"version": 1, "locked": 2,
               "on_behalf": {"id": record, "via": "call", "agreed_on": "2026-11-30", "note": "Riya agreed on the Monday call"}}),
        t0(),
    )
    .await;
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    // Admin can record decisions: exactly one notice about this decision, the colleague one.
    let mine: Vec<&str> = all
        .iter()
        .filter(|n| n.1 == w.admin.as_uuid())
        .map(|n| n.2.as_str())
        .collect();
    assert_eq!(mine, vec!["recorded_by_colleague"], "{mine:?}");
    // The recorder hears nothing.
    assert!(all.iter().all(|n| n.1 != w.lead.as_uuid()));
    // The sends follow: one email and one WhatsApp for the Admin, not two of each.
    let s = sends(&w).await;
    assert_eq!(of(&s, w.admin, "email").len(), 1);
}

// ---------------------------------------------------------------------------------------
// Studio side
// ---------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_approved_version_and_items(pool: PgPool) {
    let w = world(pool).await;
    audit(
        &w,
        w.riya,
        "version.approved",
        "version",
        w.version,
        json!({"project": w.project, "milestone": w.milestone, "items_approved": 1,
               "items": [w.item]}),
        t0(),
    )
    .await;
    audit(
        &w,
        w.riya,
        "items.approved",
        "version",
        w.version,
        json!({"project": w.project, "milestone": w.milestone, "round": null,
               "items": [w.item]}),
        mins(1),
    )
    .await;
    fanout(&w, mins(1)).await;
    let all = notices(&w).await;
    // Comment assigners and the milestone's artist.
    assert_eq!(
        ids(&all, "client_approved"),
        set(&[w.admin, w.lead, w.artist])
    );
    let mine = of_event(&all, w.lead, "client_approved");
    let titles: BTreeSet<&str> = mine.iter().map(|n| n.3.as_str()).collect();
    assert!(titles.contains("Kestrel film: the client approved Lighting V3"));
    assert!(titles.contains("Kestrel film: the client approved 1 of 1 files in Lighting V3"));
    assert_eq!(
        mine[0].5,
        format!("/projects/{}/versions/{}", w.project, w.version)
    );
    // WhatsApp only for the whole-version approval.
    let s = sends(&w).await;
    let wa = of(&s, w.lead, "whatsapp");
    assert_eq!(wa.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn extra_round_requested_to_deciders(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 4, w.riya, true, None).await.unwrap();
    let request = w.s.extra_request(round, w.riya).await.unwrap();
    audit(
        &w,
        w.riya,
        "extra_round.requested",
        "approval_request",
        request,
        json!({"project": w.project, "round": round, "number": 4}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    // Whoever can decide extra rounds (Admin and Lead); the artist cannot.
    assert_eq!(ids(&all, "extra_round_requested"), set(&[w.admin, w.lead]));
    let n = of_event(&all, w.lead, "extra_round_requested")[0];
    assert_eq!(
        n.3,
        "Kestrel film: the client asks for an extra round on Lighting"
    );
    assert_eq!(
        n.4,
        "Round 4 is over the limit of 3. Approve or decline it."
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn plan_confirmed_client_and_recorded_wording(pool: PgPool) {
    let w = world(pool).await;
    // A planner who cannot record decisions (so the recorded notice reaches them below).
    let role =
        w.s.role(
            Side::Studio,
            "Planner",
            Some(ProjectScope::All),
            &[Cap::ProjectView, Cap::PlanSend],
        )
        .await
        .unwrap();
    let planner =
        w.s.staff("Pia Planner", "pia@xperie.nz", role)
            .await
            .unwrap();
    audit(
        &w,
        w.riya,
        "plan.confirmed",
        "project",
        w.project.as_uuid(),
        json!({"version": 1, "locked": 2}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    // Round 6 (6.5): the artist on the plan's step hears it too.
    assert_eq!(
        ids(&all, "plan_confirmed"),
        set(&[w.admin, w.lead, planner, w.artist])
    );
    assert_eq!(
        of_event(&all, w.lead, "plan_confirmed")[0].3,
        "Kestrel film: Riya Rao confirmed the plan"
    );

    // Recorded: the record holders hear it as RecordedByColleague; the rest, as the plan
    // confirmed "recorded by {name}".
    let (record, _) = recorded_row(&w, w.project, &kinds()[0], w.lead).await;
    audit(
        &w,
        w.lead,
        "plan.confirmed",
        "project",
        w.project.as_uuid(),
        json!({"version": 1, "locked": 2,
               "on_behalf": {"id": record, "via": "call", "agreed_on": "2026-11-30", "note": "n"}}),
        mins(1),
    )
    .await;
    pin_history(&w, mins(1)).await;
    fanout(&w, mins(1)).await;
    let all = notices(&w).await;
    let p = of_event(&all, planner, "plan_confirmed");
    assert!(
        p.iter()
            .any(|n| n.3 == "Kestrel film: the client's confirmation was recorded by Lena Lead"),
        "{p:?}"
    );
    assert_eq!(
        of_event(&all, w.admin, "plan_confirmed").len(),
        1,
        "Admin only has the colleague notice for the recorded one"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn date_change_answered_skips_client_approval_source(pool: PgPool) {
    let w = world(pool).await;
    let request = date_request(&w).await;
    let data = |source: Option<&str>| {
        let mut v = json!({"project": w.project, "milestone": w.milestone,
            "milestone_name": "Lighting", "kind": "move", "from": "2026-12-10", "to": "2026-12-14"});
        if let Some(s) = source {
            v["source"] = json!(s);
        }
        v
    };
    audit(
        &w,
        w.lead,
        "date_change.approved",
        "date_change_request",
        request,
        data(Some("client_approval")),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    assert!(notices(&w).await.is_empty(), "client approval source");
    sqlx::query("update app.date_change_requests set status = 'approved' where id = $1")
        .bind(request)
        .execute(&w.db.admin)
        .await
        .unwrap();
    audit(
        &w,
        w.riya,
        "date_change.approved",
        "date_change_request",
        request,
        data(None),
        mins(1),
    )
    .await;
    fanout(&w, mins(1)).await;
    let all = notices(&w).await;
    // The requester (the Lead), everyone who can request date changes (Admin) and, round 6
    // (6.5), the artist on the step.
    assert_eq!(
        ids(&all, "date_change_answered"),
        set(&[w.admin, w.lead, w.artist])
    );
    assert_eq!(
        of_event(&all, w.lead, "date_change_answered")[0].3,
        "Kestrel film: the client approved moving Lighting to Mon 14 Dec"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assigned_to_you_comment_milestone_task(pool: PgPool) {
    let w = world(pool).await;
    let round = w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let c = sent_comment(&w, round, 4).await;
    audit(
        &w,
        w.lead,
        "comment.assigned",
        "comment",
        c,
        json!({"project": w.project, "before": {"assignee": null}, "after": {"assignee": w.artist}}),
        t0(),
    )
    .await;
    audit(
        &w,
        w.lead,
        "milestone.assigned",
        "milestone",
        w.milestone.as_uuid(),
        json!({"project": w.project, "source": "schedule", "from": null, "to": w.artist}),
        t0(),
    )
    .await;
    let task =
        w.s.task(w.milestone, 0, "Grade", d(12, 3), d(12, 5), Some(w.artist))
            .await
            .unwrap();
    audit(
        &w,
        w.lead,
        "task.updated",
        "task",
        task.as_uuid(),
        json!({"project": w.project, "source": "schedule",
               "before": {"start": "2026-12-03", "end": "2026-12-05", "assignee": null},
               "after": {"start": "2026-12-03", "end": "2026-12-05", "assignee": w.artist}}),
        t0(),
    )
    .await;
    // A milestone assigned to nobody, later than an Undo, is no assignment.
    audit(
        &w,
        w.lead,
        "milestone.assigned",
        "milestone",
        w.milestone.as_uuid(),
        json!({"project": w.project, "source": "schedule", "from": w.artist, "to": null}),
        mins(1),
    )
    .await;
    fanout(&w, settled(mins(1))).await;
    let all = notices(&w).await;
    let mine = of_event(&all, w.artist, "assigned_to_you");
    let titles: BTreeSet<&str> = mine.iter().map(|n| n.3.as_str()).collect();
    assert_eq!(mine.len(), 3, "{titles:?}");
    assert!(titles.contains("Kestrel film: change #4 on Lighting is yours"));
    assert!(titles.contains("Kestrel film: Lighting is yours (1–10 Dec)"));
    assert!(titles.contains("Kestrel film: Grade is yours (3–5 Dec)"));
    // SPEC-9: each lands on its own item of My work.
    assert!(
        mine.iter().all(|n| n.5.starts_with("/my-work#item-")),
        "{mine:?}"
    );
    // Batched per person and project: one email and one WhatsApp for the three items.
    let s = sends(&w).await;
    let email = of(&s, w.artist, "email");
    assert_eq!(email.len(), 1, "{email:?}");
    assert_eq!(email[0].batch_count, 3);
    assert_eq!(of(&s, w.artist, "whatsapp").len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dates_changed_batched_and_client_approval_wording(pool: PgPool) {
    let w = world(pool).await;
    let task =
        w.s.task(w.milestone, 0, "Grade", d(12, 3), d(12, 5), Some(w.artist))
            .await
            .unwrap();
    // The Lead moves the milestone (Planning page shape), then a task (schedule shape).
    audit(
        &w,
        w.lead,
        "milestone.updated",
        "milestone",
        w.milestone.as_uuid(),
        json!({"project": w.project, "source": "schedule",
               "before": {"name": "Lighting", "kind": "review", "planned_start": "2026-12-01", "planned_end": "2026-12-10", "agreed_date": null},
               "after": {"name": "Lighting", "kind": "review", "planned_start": "2026-12-02", "planned_end": "2026-12-11", "agreed_date": null}}),
        t0(),
    )
    .await;
    audit(
        &w,
        w.lead,
        "task.updated",
        "task",
        task.as_uuid(),
        json!({"project": w.project, "source": "schedule",
               "before": {"start": "2026-12-03", "end": "2026-12-05", "assignee": w.artist},
               "after": {"start": "2026-12-04", "end": "2026-12-08", "assignee": w.artist}}),
        mins(1),
    )
    .await;
    // A rename or an assignee-only edit changes no dates: nothing.
    audit(
        &w,
        w.lead,
        "task.updated",
        "task",
        task.as_uuid(),
        json!({"project": w.project,
               "before": {"start": "2026-12-04", "end": "2026-12-08", "assignee": w.artist},
               "after": {"start": "2026-12-04", "end": "2026-12-08", "assignee": w.artist}}),
        mins(2),
    )
    .await;
    fanout(&w, mins(2)).await;
    let all = notices(&w).await;
    let mine = of_event(&all, w.artist, "dates_changed");
    let titles: BTreeSet<&str> = mine.iter().map(|n| n.3.as_str()).collect();
    assert_eq!(mine.len(), 2, "{titles:?}");
    assert!(titles.contains("Kestrel film: Lighting now runs 2–11 Dec"));
    assert!(titles.contains("Kestrel film: Grade now runs 4–8 Dec"));
    // Email only, one batched message ("2 of your items have new dates").
    let s = sends(&w).await;
    assert_eq!(of(&s, w.artist, "whatsapp").len(), 0);
    let email = of(&s, w.artist, "email");
    assert_eq!(email.len(), 1);
    assert_eq!(email[0].batch_count, 2);

    // A client-approved date says so.
    audit(
        &w,
        w.lead,
        "task.updated",
        "task",
        task.as_uuid(),
        json!({"project": w.project, "source": "client_approval",
               "before": {"start": "2026-12-04", "end": "2026-12-08", "assignee": w.artist},
               "after": {"start": "2026-12-04", "end": "2026-12-12", "assignee": w.artist},
               "extended_by_approval": Uuid::now_v7()}),
        mins(30),
    )
    .await;
    fanout(&w, mins(30)).await;
    let all = notices(&w).await;
    assert!(
        of_event(&all, w.artist, "dates_changed").iter().any(
            |n| n.3 == "Kestrel film: Grade now runs 4–12 Dec (the client agreed the new date)"
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_late_to_requesters(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "insert into app.client_delay_flags (studio_id, project_id, milestone_id, expected_on, arrived_on, note, source, flagged_by, created_at) \
         values ($1, $2, $3, $4, $5, 'Client was travelling', 'manual', $6, $7)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.milestone.as_uuid())
    .bind(d(12, 4))
    .bind(d(12, 9))
    .bind(w.lead.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    audit(
        &w,
        w.lead,
        "delay_flag.created",
        "project",
        w.project.as_uuid(),
        json!({"expected_on": "2026-12-04", "arrived_on": "2026-12-09"}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    // Whoever can request date changes, minus the one who flagged it.
    assert_eq!(ids(&all, "client_late"), set(&[w.admin]));
    let n = of_event(&all, w.admin, "client_late")[0];
    assert_eq!(n.3, "Kestrel film: client feedback arrived 5 days late");
    assert_eq!(
        n.4,
        "Feedback was due Fri 4 Dec and arrived Wed 9 Dec, 5 days late. Note: \"Client was travelling\"\nMove dates? The project page shows what would move."
    );
}

// ---------------------------------------------------------------------------------------
// Safety
// ---------------------------------------------------------------------------------------

/// Everything a client can be told, once: no studio person's name, no internal label, no
/// logged comment.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_texts_carry_no_studio_data(pool: PgPool) {
    let w = world(pool).await;
    w.s.logged_comment(w.item, w.lead, "SECRET logged comment body")
        .await
        .unwrap();
    share(&w, t0()).await;
    audit(
        &w,
        w.lead,
        "plan.sent",
        "project",
        w.project.as_uuid(),
        json!({"version": 1}),
        t0(),
    )
    .await;
    let request = date_request(&w).await;
    audit(
        &w,
        w.lead,
        "date_change.requested",
        "date_change_request",
        request,
        json!({"project": w.project, "milestone": w.milestone}),
        t0(),
    )
    .await;
    let note = note_row(&w, "Lighting moves to Monday", t0()).await;
    audit(
        &w,
        w.lead,
        "studio_note.posted",
        "project",
        w.project.as_uuid(),
        json!({"cleared": false, "send_to_client": true, "note_id": note}),
        t0(),
    )
    .await;
    let round = w.s.round(w.version, 2, w.riya, false, None).await.unwrap();
    audit(
        &w,
        w.lead,
        "round.not_counted",
        "round",
        round,
        json!({"project": w.project, "number": 2, "after": {"reason": "Arjun Artist was away"}}),
        t0(),
    )
    .await;
    for (kind, facts) in [
        (
            "review_reopened",
            json!({"milestone_name": "Lighting", "reason": "Ada Admin asked"}),
        ),
        (
            "finals_released",
            json!({"label": "Final 1", "client_number": 1}),
        ),
        (
            "finals_withdrawn",
            json!({"label": "Final 1", "reason": "A frame was missing", "client_number": 1}),
        ),
    ] {
        w.s.history_row(
            w.project,
            kind,
            "studio",
            Some(w.admin),
            None,
            Uuid::now_v7(),
            d(12, 1),
            facts,
        )
        .await
        .unwrap();
    }
    for k in kinds() {
        recorded_row(&w, w.project, &k, w.lead).await;
    }
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    deliver_all(&w, t0()).await;

    let clients = [w.riya, w.lou, w.viewer];
    let mut texts: Vec<String> = vec![];
    for n in notices(&w).await {
        if clients.iter().any(|c| c.as_uuid() == n.1) {
            texts.push(format!("{} | {}", n.3, n.4));
        }
    }
    for m in w.email.sent() {
        if m.to.ends_with("@kestrel.com") {
            texts.extend([
                m.subject.clone(),
                m.text.clone(),
                m.html.clone().unwrap_or_default(),
            ]);
        }
    }
    for m in w.wa.messages() {
        if ["+919800000010", "+13105550100"].contains(&m.to_e164.as_str()) {
            texts.extend(m.body.clone());
        }
    }
    assert!(texts.len() > 30, "{}", texts.len());
    for t in &texts {
        // UX review 11.1, 11.6: a client email is signed by the studio person the client sees
        // (here "Ada Admin": no contact is named), so that one name is allowed; nothing else.
        let t = &t.replace("Ada Admin", "");
        // Links carry random tokens (unsubscribe, portal): "Ada" or "SECRET" can turn up in
        // one by chance, so only the words around them are checked.
        let t = &without_links(t);
        for bad in [
            "Ada",
            "Lena",
            "Arjun",
            "Admin",
            "SECRET",
            "logged comment",
            "Internal",
            "internal",
            "hero.mp4",
            // Owner answer 5: "At risk" is the studio's word.
            "At risk",
            "at risk",
            "at_risk",
        ] {
            assert!(!t.contains(bad), "client text names {bad}: {t}");
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_params_match_template_counts(pool: PgPool) {
    let w = world(pool).await;
    share(&w, t0()).await;
    audit(
        &w,
        w.lead,
        "plan.sent",
        "project",
        w.project.as_uuid(),
        json!({"version": 1}),
        t0(),
    )
    .await;
    let round = w.s.round(w.version, 4, w.riya, true, None).await.unwrap();
    let request = w.s.extra_request(round, w.riya).await.unwrap();
    audit(
        &w,
        w.riya,
        "extra_round.requested",
        "approval_request",
        request,
        json!({"project": w.project, "round": round, "number": 4}),
        t0(),
    )
    .await;
    audit(&w, w.riya, "version.approved", "version", w.version,
        json!({"project": w.project, "milestone": w.milestone, "items_approved": 1, "items": [w.item]}), t0()).await;
    audit(
        &w,
        w.riya,
        "plan.confirmed",
        "project",
        w.project.as_uuid(),
        json!({"version": 1}),
        t0(),
    )
    .await;
    let note = note_row(&w, "Lighting moves to Monday", t0()).await;
    audit(
        &w,
        w.lead,
        "studio_note.posted",
        "project",
        w.project.as_uuid(),
        json!({"cleared": false, "send_to_client": true, "note_id": note}),
        t0(),
    )
    .await;
    w.s.history_row(
        w.project,
        "finals_released",
        "studio",
        Some(w.lead),
        None,
        Uuid::now_v7(),
        d(12, 1),
        json!({"label": "Final 1", "client_number": 1}),
    )
    .await
    .unwrap();
    for k in kinds() {
        recorded_row(&w, w.project, &k, w.lead).await;
    }
    pin_history(&w, t0()).await;
    fanout(&w, t0()).await;
    deliver_all(&w, t0()).await;
    let msgs = w.wa.messages();
    assert!(msgs.len() > 10, "{}", msgs.len());
    let mut templates = BTreeSet::new();
    for m in msgs {
        let t =
            domain::notify::templates::get(&m.template).unwrap_or_else(|| panic!("{}", m.template));
        assert_eq!(m.body.len(), t.params, "{}", m.template);
        assert!(
            m.body.iter().all(|p| !p.is_empty() && !p.contains('\n')),
            "{:?}",
            m.body
        );
        templates.insert(m.template);
    }
    for want in [
        "xp_recorded_for_you",
        "xp_studio_note",
        "xp_finals_ready",
        "xp_extra_round_requested",
        "xp_client_approved",
        "xp_plan_confirmed",
    ] {
        assert!(templates.contains(want), "{want} never sent: {templates:?}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn html_escapes_facts(pool: PgPool) {
    let w = world(pool).await;
    let note = note_row(&w, "<script>alert(1)</script> & more", t0()).await;
    audit(
        &w,
        w.lead,
        "studio_note.posted",
        "project",
        w.project.as_uuid(),
        json!({"cleared": false, "send_to_client": true, "note_id": note}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    let mails = w.email.sent();
    let m = mails.iter().find(|m| m.to == "riya@kestrel.com").unwrap();
    let html = m.html.as_deref().unwrap();
    assert!(!html.contains("<script>"), "{html}");
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; more"));
    assert!(html.contains("#E26F26"));
    assert!(html.contains("You get this because you&#39;re on Kestrel film."));
    assert!(
        html.contains(
            "<a href=\"http://localhost:5173/settings/notifications\" style=\"color:#6b6560\">Change what you get</a>"
        )
    );
    assert!(html.contains("href=\"http://localhost:5173/api/notify/unsubscribe?"));
    assert!(html.contains(">Stop these emails</a>"));
    // Link words, not raw addresses.
    assert!(!html.contains(">http://localhost:5173/settings/notifications<"));
    assert!(html.contains("href=\"http://localhost:5173/n/"));
    // The plain-text part keeps the quote verbatim (text/plain needs no escaping).
    assert!(m.text.contains("<script>alert(1)</script> & more"));
}

/// Rows the engine cannot say anything about (the subject is gone) are still marked done.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn rows_without_a_subject_are_finished_not_stuck(pool: PgPool) {
    let w = world(pool).await;
    audit(
        &w,
        w.lead,
        "round.not_counted",
        "round",
        Uuid::now_v7(),
        json!({"project": w.project, "number": 2}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    assert!(notices(&w).await.is_empty());
    assert_eq!(
        outbox_status(&w).await,
        vec![("round.not_counted".into(), "done".into())]
    );
    let _ = Recorded::call(d(11, 30), w.lead);
}

/// The text with every link (from `http` to the next space, quote or angle bracket) taken out.
fn without_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("http") {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')'))
            .unwrap_or(tail.len());
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}
